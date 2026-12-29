//! Voices as numbers: making them small for the way, putting them together again, and knowing when somebody speaks.

use kit::sound::{Frame, RATE};
use std::collections::{BTreeMap, VecDeque};
use unsafe_libopus::*;

/// What one packet carries: 20 milliseconds.
pub const PART: usize = RATE as usize / 50;
/// The longest that a packet may be.
const LONGEST: usize = PART * 6;
/// Packets that wait before a voice is heard, so that late ones still fit in.
const AHEAD: usize = 3;
/// With more than this waiting, quiet moments are left out until it is less.
const LATE: usize = AHEAD + 3;
const TOO_LATE: usize = 25;
/// Lost packets that are made up before the voice falls silent.
const GUESSES: u32 = 5;

/// Makes sound small.
pub struct Pack(*mut OpusEncoder);

unsafe impl Send for Pack {}

impl Pack {
    /// `bits` per second.
    pub fn new(bits: u32) -> Option<Self> {
        unsafe {
            let mut problem = 0;
            let pack = opus_encoder_create(RATE as i32, 2, OPUS_APPLICATION_AUDIO, &mut problem);
            let pack = (!pack.is_null()).then_some(Self(pack))?;
            opus_encoder_ctl!(pack.0, OPUS_SET_BITRATE_REQUEST, bits.clamp(8_000, 384_000) as i32);
            // Each packet also carries a rough copy of the one before it, for when that one gets lost.
            opus_encoder_ctl!(pack.0, OPUS_SET_INBAND_FEC_REQUEST, 1i32);
            opus_encoder_ctl!(pack.0, OPUS_SET_PACKET_LOSS_PERC_REQUEST, 5i32);
            Some(pack)
        }
    }

    pub fn pack<'a>(&mut self, sound: &[Frame; PART], into: &'a mut [u8; 1500]) -> Option<&'a [u8]> {
        let long = unsafe { opus_encode_float(self.0, sound.as_ptr().cast(), PART as i32, into.as_mut_ptr(), into.len() as i32) };
        usize::try_from(long).ok().filter(|long| *long > 0).map(|long| &into[..long])
    }
}

impl Drop for Pack {
    fn drop(&mut self) {
        unsafe { opus_encoder_destroy(self.0) }
    }
}

/// Somebody else's voice on its way to the speakers.
pub struct Voice {
    decoder: *mut OpusDecoder,
    waiting: BTreeMap<u64, Vec<u8>>,
    /// The number of the packet to play next. Nothing while the voice is silent.
    next: Option<u64>,
    newest: Option<u64>,
    guessed: u32,
    sound: VecDeque<Frame>,
    pub volume: f32,
    /// How loud it is right now.
    pub level: f32,
}

unsafe impl Send for Voice {}

impl Voice {
    pub fn new(volume: f32) -> Option<Self> {
        let mut problem = 0;
        let decoder = unsafe { opus_decoder_create(RATE as i32, 2, &mut problem) };
        (!decoder.is_null()).then(|| Self { decoder, waiting: BTreeMap::new(), next: None, newest: None, guessed: 0, sound: VecDeque::new(), volume, level: 0.0 })
    }

    /// A packet came in. Its number starts over after 65535.
    pub fn take(&mut self, number: u16, packet: Vec<u8>) {
        let newest = *self.newest.get_or_insert(1 << 32 | number as u64);
        let place = newest.wrapping_add_signed(number.wrapping_sub(newest as u16) as i16 as i64);
        self.newest = Some(newest.max(place));
        if self.next.is_none_or(|next| place >= next) {
            self.waiting.insert(place, packet);
        }
        while self.waiting.len() > TOO_LATE {
            self.waiting.pop_first();
            self.next = self.waiting.first_key_value().map(|(place, _)| *place);
        }
    }

    /// Whether there is, or soon will be, something to hear.
    pub fn is_awake(&self) -> bool {
        self.next.is_some() || self.waiting.len() >= AHEAD
    }

    /// Adds this voice to `mix`.
    pub fn play(&mut self, mix: &mut [Frame]) {
        while self.sound.len() < mix.len() && self.more() {}
        let (volume, long) = (self.volume, mix.len().min(self.sound.len()));
        let mut loud = 0.0f32;
        for (to, from) in mix.iter_mut().zip(self.sound.drain(..long)) {
            loud = loud.max(from[0].abs()).max(from[1].abs());
            (to[0], to[1]) = (to[0] + from[0] * volume, to[1] + from[1] * volume);
        }
        self.level = loud.max(self.level * 0.8);
    }

    /// Makes the next bit of sound. False while there is nothing to hear.
    fn more(&mut self) -> bool {
        let Some(next) = self.next else {
            if self.waiting.len() < AHEAD {
                return false;
            }
            self.next = self.waiting.first_key_value().map(|(place, _)| *place);
            self.guessed = 0;
            return true;
        };
        let packet = self.waiting.remove(&next);
        let copy = self.waiting.get(&(next + 1)).cloned();
        if packet.is_none() && self.waiting.is_empty() && self.guessed >= GUESSES {
            self.next = None;
            return false;
        }
        self.guessed = if packet.is_some() { 0 } else { self.guessed + 1 };
        self.next = Some(next + 1);
        let mut sound = [[0.0f32; 2]; LONGEST];
        let (from, is_copy) = match (&packet, &copy) {
            (Some(packet), _) => (Some(packet), 0),
            (None, copy) => (copy.as_ref(), 1),
        };
        let (data, long) = from.map_or((std::ptr::null(), 0), |packet| (packet.as_ptr(), packet.len() as i32));
        // What is made up has to be as long as what is missing.
        let room = if packet.is_some() { LONGEST } else { PART };
        let made = unsafe { opus_decode_float(self.decoder, data, long, sound.as_mut_ptr().cast(), room as i32, is_copy) };
        let sound = &sound[..usize::try_from(made).unwrap_or(0).min(LONGEST)];
        let is_quiet = sound.iter().flatten().all(|x| x.abs() < 0.003);
        if !(is_quiet && self.waiting.len() > LATE) {
            self.sound.extend(sound);
        }
        true
    }
}

impl Drop for Voice {
    fn drop(&mut self) {
        unsafe { opus_decoder_destroy(self.decoder) }
    }
}

/// Keeps the sum of many voices within what speakers can do, without the crackle of cutting it off.
pub fn soften(mix: &mut [Frame]) {
    const FROM: f32 = 0.8;
    for x in mix.iter_mut().flatten() {
        let over = x.abs() - FROM;
        if over > 0.0 {
            *x = x.signum() * (FROM + (1.0 - FROM) * (over / (1.0 - FROM)).tanh());
        }
    }
}

/// Opens while somebody speaks into the microphone. It learns how loud the room is.
pub struct Gate {
    room: f32,
    open: u32,
    /// From this loudness on it opens in any case. Below, it depends on the room.
    pub sure: f32,
}

/// In decibels, below the loudest there is.
pub fn loudness(sound: &[Frame]) -> f32 {
    let sum: f32 = sound.iter().map(|[left, right]| (left * left + right * right) / 2.0).sum();
    10.0 * (sum / sound.len().max(1) as f32).max(1e-10).log10()
}

impl Gate {
    /// How long it stays open after the last loud moment, in packets.
    const STAYS: u32 = 18;
    /// How much louder than the room a voice is.
    const ABOVE: f32 = 9.0;
    const SOFTEST: f32 = -62.0;

    pub fn new(sure: f32) -> Self {
        Self { room: sure - Self::ABOVE, open: 0, sure }
    }

    pub fn hear(&mut self, sound: &[Frame]) -> bool {
        let loud = loudness(sound);
        self.room = if loud < self.room { loud } else { (self.room + 0.03).min(loud) }.clamp(-90.0, self.sure - Self::ABOVE);
        if loud > (self.room + Self::ABOVE).max(Self::SOFTEST) {
            self.open = Self::STAYS;
            return true;
        }
        self.open = self.open.saturating_sub(1);
        self.open > 0
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn tone(from: usize, high: f32, loud: f32) -> [Frame; PART] {
        std::array::from_fn(|i| [((from + i) as f32 * high * std::f32::consts::TAU / RATE as f32).sin() * loud; 2])
    }

    /// How much of `high` is in `sound`, from 0 to its loudness.
    pub fn share(sound: &[Frame], high: f32) -> f32 {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, frame) in sound.iter().enumerate() {
            let turn = i as f32 * high * std::f32::consts::TAU / RATE as f32;
            (a, b) = (a + frame[0] * turn.sin(), b + frame[0] * turn.cos());
        }
        (a * a + b * b).sqrt() * 2.0 / sound.len() as f32
    }

    fn packets(count: usize) -> Vec<Vec<u8>> {
        let (mut pack, mut room) = (Pack::new(64_000).unwrap(), [0; 1500]);
        (0..count).map(|i| pack.pack(&tone(i * PART, 440.0, 0.5), &mut room).unwrap().to_vec()).collect()
    }

    fn heard(voice: &mut Voice, parts: usize) -> Vec<Frame> {
        // Speakers never ask for whole packets.
        let mut all = vec![[0.0; 2]; parts * PART];
        all.chunks_mut(441).for_each(|part| voice.play(part));
        all
    }

    #[test]
    fn a_voice_arrives_as_it_was() {
        let packets = packets(50);
        assert!(packets.iter().skip(5).all(|packet| (60..300).contains(&packet.len())), "{:?}", packets.iter().map(Vec::len).collect::<Vec<_>>());
        let mut voice = Voice::new(1.0).unwrap();
        packets.iter().take(20).enumerate().for_each(|(i, packet)| voice.take(65_530u16.wrapping_add(i as u16), packet.clone()));
        let sound = heard(&mut voice, 20);
        let loud = share(&sound[4 * PART..18 * PART], 440.0);
        assert!((0.45..0.55).contains(&loud), "{loud}");
        assert!(share(&sound[4 * PART..18 * PART], 700.0) < 0.02);
    }

    #[test]
    fn lost_and_late_packets_leave_no_hole() {
        let mut voice = Voice::new(1.0).unwrap();
        for (i, packet) in packets(40).into_iter().enumerate() {
            match i {
                10 | 21 => {}
                15 => voice.take(16, packet),
                16 => voice.take(15, packet),
                _ => voice.take(i as u16, packet),
            }
            if i > 3 {
                let sound = heard(&mut voice, 1);
                assert!(i < 8 || loudness(&sound) > -16.0, "a hole at {i}: {}", loudness(&sound));
            }
        }
    }

    #[test]
    fn a_voice_falls_silent_and_comes_back() {
        let (packets, mut voice) = (packets(12), Voice::new(1.0).unwrap());
        packets.iter().take(6).enumerate().for_each(|(i, packet)| voice.take(i as u16, packet.clone()));
        heard(&mut voice, 14);
        assert!(voice.next.is_none() && loudness(&heard(&mut voice, 2)) < -80.0);
        packets.iter().skip(6).enumerate().for_each(|(i, packet)| voice.take(300 + i as u16, packet.clone()));
        assert!(loudness(&heard(&mut voice, 4)[2 * PART..]) > -16.0);
        assert!(voice.level > 0.3);
    }

    #[test]
    fn nothing_piles_up() {
        let (packets, mut voice) = (packets(60), Voice::new(0.0).unwrap());
        packets.into_iter().enumerate().for_each(|(i, packet)| voice.take(i as u16, packet));
        assert!(voice.waiting.len() <= TOO_LATE);
        assert!(loudness(&heard(&mut voice, 10)) < -80.0, "its volume is zero");
        voice.take(200, vec![0xFF; 3]);
        voice.take(201, Vec::new());
        voice.take(202, vec![1; 1400]);
        heard(&mut voice, 40);
    }

    #[test]
    fn the_gate_tells_a_voice_from_the_room() {
        let mut gate = Gate::new(-30.0);
        let room = tone(0, 100.0, 0.004);
        (0..200).for_each(|_| _ = gate.hear(&room));
        assert!(!gate.hear(&room), "the room is no voice");
        assert!(gate.hear(&tone(0, 200.0, 0.05)));
        assert!((0..Gate::STAYS - 1).all(|_| gate.hear(&room)), "ends of words are quiet");
        assert!(!gate.hear(&room));
        // Music that goes on for minutes stays.
        assert!((0..6000).all(|i| gate.hear(&tone(i * PART, 300.0, 0.3))));
    }

    #[test]
    fn many_voices_stay_within_bounds() {
        let mut mix = [[0.5, -0.5], [0.9, 3.0], [-9.0, 0.0]];
        soften(&mut mix);
        assert_eq!(mix[0], [0.5, -0.5]);
        assert!(mix.iter().flatten().all(|x| x.abs() <= 1.0) && mix[1][0] < 0.9);
    }
}
