//! Gets the music onto the microphones in use: through Equalizer APO on those that it looks after, and otherwise
//! through our own effect, which Windows loads by itself once the installer has made it known.

mod equalizer;
mod own;

use crate::device;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    NoMicrophone,
    /// Windows does not know our effect yet. Telling it takes an administrator, once.
    NotSetUp,
    /// Our effect still has to be put on the microphone, which takes a moment.
    NotOnYet,
    /// The user has switched off all effects of the microphone.
    EffectsOff,
    NoAccess,
    /// Windows knows the effect but does not use it yet.
    NotAtWork,
}

impl Problem {
    pub fn words(self) -> &'static str {
        match self {
            Self::NoMicrophone => "There is no microphone",
            Self::NotSetUp if installer().is_some() => "Click here to let your mic hear the Soundboard",
            Self::NotSetUp => "K Suite's installer connects this to your mic",
            Self::NotOnYet => "Your mic does not hear this yet",
            Self::EffectsOff => "Audio effects are off for this mic. Click here to turn them on",
            Self::NoAccess => "Your mic's settings could not be changed",
            Self::NotAtWork => "Restart your PC once, then your mic can hear this",
        }
    }

    /// What is said while it is being solved.
    pub fn words_meanwhile(self) -> &'static str {
        if self == Self::NotSetUp { "Windows asks for your permission" } else { "Connecting to your mic" }
    }

    pub fn has_remedy(self) -> bool {
        match self {
            Self::NotSetUp => installer().is_some(),
            Self::NotOnYet | Self::EffectsOff => true,
            Self::NoMicrophone | Self::NoAccess | Self::NotAtWork => false,
        }
    }

    /// Takes a while, and as long as the user needs if Windows asks for permission. Returns what is still in the way.
    pub fn solve(self) -> Result<(), Self> {
        device::join_audio();
        match self {
            Self::NotSetUp => _ = installer().map(|program| std::process::Command::new(program).args(["--sound", "on"]).status()),
            Self::EffectsOff => device::microphones_in_use().iter().for_each(|id| _ = own::allow_effects(id)),
            Self::NotOnYet | Self::NoMicrophone | Self::NoAccess | Self::NotAtWork => {}
        }
        match attach() {
            Err(Self::NotOnYet) => put_on(),
            other => other,
        }
    }
}

fn installer() -> Option<String> {
    kit::sibling("ksetup.exe")
}

/// The last part of what Windows calls a device, which is how it is listed.
fn listed(id: &str) -> &str {
    id.rsplit('.').next().unwrap_or(id)
}

/// Makes sure that the microphones in use carry the music, as far as that takes no time.
pub fn attach() -> Result<(), Problem> {
    let microphones = device::microphones_in_use();
    let mut done = microphones.iter().map(|id| attach_to(id));
    let first = done.next().ok_or(Problem::NoMicrophone)?;
    done.for_each(drop);
    first
}

fn attach_to(id: &str) -> Result<(), Problem> {
    let guid = listed(id);
    if equalizer::is_on(guid) {
        // Both would play the music twice.
        if own::is_on(guid) {
            own::take_off_all();
        }
        return equalizer::attach().map_err(|_| Problem::NoAccess);
    }
    match () {
        _ if !own::is_known() => Err(Problem::NotSetUp),
        _ if own::are_effects_off(guid) => Err(Problem::EffectsOff),
        _ if own::is_on(guid) => Ok(()),
        _ => Err(Problem::NotOnYet),
    }
}

fn put_on() -> Result<(), Problem> {
    let mut last = Ok(());
    for id in device::microphones_in_use().iter().rev().filter(|id| attach_to(id) == Err(Problem::NotOnYet)) {
        let guid = listed(id);
        last = own::put_on(id, guid).map_err(|_| Problem::NoAccess);
        if last.is_ok() && !own::is_at_work(id) {
            own::take_off(&[guid.into()]);
            last = Err(Problem::NotAtWork);
        }
    }
    last
}

/// Leaves every microphone as it was before the Soundboard.
pub fn detach() {
    let _ = equalizer::detach();
    own::take_off_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const TONE: f32 = 500.0;

    /// How much of the tone two seconds of the microphone hold, after half a second to settle.
    fn listen(engine: &mut crate::engine::Engine, voice: Option<f32>, is_call: bool) -> f32 {
        let microphone = device::Listener::microphone_for(&device::default_id(true).unwrap(), is_call).unwrap();
        let (mut sound, start) = (Vec::new(), Instant::now());
        while start.elapsed().as_secs_f32() < 2.5 {
            engine.check(voice);
            let at = Instant::now();
            while at.elapsed().as_millis() < 500 {
                let settled = start.elapsed().as_secs_f32() > 0.5;
                microphone.hear(|part| sound.extend(part.iter().filter(|_| settled).map(|frame| frame[0]))).unwrap();
            }
        }
        // Short pieces, because the two clocks drift apart by whole waves over seconds.
        let turn = |i: usize| i as f32 * TONE / device::RATE as f32 * std::f32::consts::TAU;
        let strength = |piece: &[f32]| {
            let sum = |wave: fn(f32) -> f32| piece.iter().enumerate().map(|(i, v)| v * wave(turn(i % 96))).sum::<f32>();
            2.0 * sum(f32::sin).hypot(sum(f32::cos)) / piece.len() as f32
        };
        let mut pieces: Vec<f32> = sound.chunks_exact(960).map(strength).collect();
        pieces.sort_by(f32::total_cmp);
        let tone = pieces.get(pieces.len() / 2).copied().unwrap_or(0.0);
        println!("call {is_call}: {} frames, in use {}, tone {tone:.5}, voice level {:.4}", sound.len(), engine.mic_in_use(), engine.levels()[2]);
        tone
    }

    fn write_tone(to: &Path) {
        let samples: Vec<u8> = (0..20 * device::RATE).flat_map(|i| (((i as f32 * TONE / device::RATE as f32 * std::f32::consts::TAU).sin() * 4096.0) as i16).to_le_bytes()).collect();
        let mut file = b"RIFF".to_vec();
        file.extend((36 + samples.len() as u32).to_le_bytes());
        file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        file.extend(device::RATE.to_le_bytes());
        file.extend((device::RATE * 2).to_le_bytes());
        file.extend(b"\x02\0\x10\0data");
        file.extend((samples.len() as u32).to_le_bytes());
        std::fs::write(to, [file, samples].concat()).unwrap();
    }

    /// Plays a quiet tone into the microphone in use and listens for it there. Gives up if any other app has the
    /// microphone open. `cargo test -p ksound real_microphone -- --ignored --nocapture`
    #[test]
    #[ignore = "changes this PC's microphone and opens it"]
    fn real_microphone() {
        device::join_audio();
        let song = std::env::temp_dir().join("ksound-test-tone.wav");
        write_tone(&song);
        let mut engine = crate::engine::Engine::start(std::env::temp_dir().join("ksound-test-note-3.txt"));
        for _ in 0..3 {
            engine.check(None);
            std::thread::sleep(Duration::from_millis(400));
        }
        assert!(!engine.mic_in_use(), "another app is listening");
        assert_eq!(attach().or_else(Problem::solve), Ok(()));
        for is_call in [false, true] {
            let before = listen(&mut engine, None, is_call);
            engine.set(Default::default(), 0.0, 1.0, 0.0, Some(1.0));
            engine.play(1, song.clone(), 0.4, false);
            let during = listen(&mut engine, Some(1.0), is_call);
            engine.stop(None);
            engine.set(Default::default(), 0.0, 1.0, 0.0, None);
            let after = listen(&mut engine, None, is_call);
            assert!((0.045..0.055).contains(&during) && before < 0.003 && after < 0.003, "{before} {during} {after}");
        }
        let _ = std::fs::remove_file(song);
    }

    /// `cargo test -p ksound this_pc -- --ignored --nocapture`
    #[test]
    #[ignore = "describes this PC"]
    fn this_pc() {
        device::join_audio();
        println!("our effect is known: {}", own::is_known());
        for id in device::microphones_in_use() {
            println!("{id}: Equalizer APO {}, ours {}, effects off {}", equalizer::is_on(listed(&id)), own::is_on(listed(&id)), own::are_effects_off(listed(&id)));
        }
        device::speakers().iter().for_each(|(id, name)| println!("{name}  {id}"));
    }
}
