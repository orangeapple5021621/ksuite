//! The plugin side, in the VST 2 form that Equalizer APO loads.

use crate::link::{Mapped, NAME};
use crate::ring::Follower;
use crate::{peak, Frame, CEILING};
use std::ffi::{c_char, c_void};

/// The structure every VST 2 host reads; its order and sizes are fixed.
#[repr(C)]
pub struct Effect {
    magic: i32,
    dispatcher: extern "C" fn(*mut Effect, i32, i32, isize, *mut c_void, f32) -> isize,
    process: extern "C" fn(*mut Effect, *const *const f32, *const *mut f32, i32),
    set_parameter: extern "C" fn(*mut Effect, i32, f32),
    get_parameter: extern "C" fn(*mut Effect, i32) -> f32,
    programs: i32,
    parameters: i32,
    inputs: i32,
    outputs: i32,
    flags: i32,
    reserved: [isize; 2],
    delay: i32,
    qualities: [i32; 2],
    ratio: f32,
    mic: *mut Mic,
    user: *mut c_void,
    id: i32,
    version: i32,
    process_replacing: extern "C" fn(*mut Effect, *const *const f32, *const *mut f32, i32),
    process_double: Option<extern "C" fn(*mut Effect, *const *const f64, *const *mut f64, i32)>,
    future: [u8; 56],
}

const CAN_REPLACE: i32 = 1 << 4;

const CLOSE: i32 = 1;
const SET_RATE: i32 = 10;
const GET_CATEGORY: i32 = 35;
const GET_NAME: i32 = 45;
const GET_VENDOR: i32 = 47;
const GET_PRODUCT: i32 = 48;
const GET_VERSION: i32 = 58;

pub struct Mic {
    link: Option<Mapped>,
    music: Follower,
    /// The voice's volume on its way to where it was set, so changes do not click.
    voice: f32,
    /// Turned down while voice and music together would be too loud.
    guard: f32,
    recover: f32,
    /// The app's last sign of life and how many frames ago it came.
    check_in: u32,
    since: usize,
    patience: usize,
}

impl Mic {
    pub fn new(link: Option<Mapped>) -> Self {
        let mut mic = Self { link, music: Follower::new(crate::RATE), voice: 1.0, guard: 1.0, recover: 0.0, check_in: 0, since: 0, patience: 0 };
        mic.set_rate(crate::RATE as f32);
        mic
    }

    pub fn set_rate(&mut self, rate: f32) {
        self.music = Follower::new(rate as f64);
        if let Some(link) = &self.link {
            self.music.skip(&link.ring);
        }
        self.recover = 8.0 / rate.max(8000.0);
        self.patience = (rate.max(8000.0) * 5.0) as usize;
    }

    /// Passes `count` frames from `read` to `write`, with the music added while the app is live.
    pub fn run(&mut self, count: usize, read: impl Fn(usize) -> Frame, mut write: impl FnMut(usize, Frame)) {
        let Some(link) = &self.link else {
            return (0..count).for_each(|i| write(i, read(i)));
        };
        let check_in = link.check_in();
        self.since = if check_in == self.check_in { self.since.saturating_add(count) } else { 0 };
        self.check_in = check_in;
        // An app that crashed must not leave the voice turned down.
        let wanted = link.voice().filter(|_| self.since < self.patience);
        let music = self.music.begin(&link.ring, count) && wanted.is_some();
        let goal = wanted.unwrap_or(1.0).clamp(0.0, 8.0);
        let mut loudest = 0.0f32;
        for i in 0..count {
            let mic = read(i);
            loudest = loudest.max(peak(mic));
            if !music && goal == 1.0 && self.voice == 1.0 && self.guard == 1.0 {
                write(i, mic);
                continue;
            }
            self.voice += (goal - self.voice) * 0.002;
            if (goal - self.voice).abs() < 0.0005 {
                self.voice = goal;
            }
            let added = if music { self.music.next(&link.ring).map(|v| if v.is_finite() { v } else { 0.0 }) } else { [0.0; 2] };
            let mixed = [mic[0] * self.voice + added[0], mic[1] * self.voice + added[1]];
            self.guard = (self.guard + self.recover).min(1.0);
            let loud = peak(mixed);
            if loud * self.guard > CEILING {
                self.guard = CEILING / loud;
            }
            write(i, mixed.map(|sample| sample * self.guard));
        }
        link.beat(loudest);
    }
}

extern "C" fn dispatch(effect: *mut Effect, code: i32, _: i32, _: isize, data: *mut c_void, value: f32) -> isize {
    unsafe {
        match code {
            CLOSE => {
                drop(Box::from_raw((*effect).mic));
                drop(Box::from_raw(effect));
            }
            SET_RATE => (*(*effect).mic).set_rate(value),
            GET_CATEGORY => {}
            GET_NAME | GET_VENDOR | GET_PRODUCT if !data.is_null() => {
                let text: &[u8] = if code == GET_VENDOR { b"ksuite\0" } else { b"Soundboard\0" };
                std::ptr::copy_nonoverlapping(text.as_ptr().cast::<c_char>(), data.cast(), text.len());
                return 1;
            }
            GET_VERSION => return 2400,
            _ => return 0,
        }
        1
    }
}

extern "C" fn process(effect: *mut Effect, inputs: *const *const f32, outputs: *const *mut f32, count: i32) {
    if effect.is_null() || inputs.is_null() || outputs.is_null() || count <= 0 {
        return;
    }
    unsafe {
        let (from, to) = ([*inputs, *inputs.add(1)], [*outputs, *outputs.add(1)]);
        if from.iter().any(|channel| channel.is_null()) || to.iter().any(|channel| channel.is_null()) {
            return;
        }
        (*(*effect).mic).run(
            count as usize,
            |i| [*from[0].add(i), *from[1].add(i)],
            |i, [left, right]| {
                *to[0].add(i) = left;
                *to[1].add(i) = right;
            },
        );
    }
}

extern "C" fn set_parameter(_: *mut Effect, _: i32, _: f32) {}

extern "C" fn get_parameter(_: *mut Effect, _: i32) -> f32 {
    0.0
}

fn effect(link: Option<Mapped>) -> *mut Effect {
    Box::into_raw(Box::new(Effect {
        magic: i32::from_be_bytes(*b"VstP"),
        dispatcher: dispatch,
        process,
        set_parameter,
        get_parameter,
        programs: 0,
        parameters: 0,
        inputs: 2,
        outputs: 2,
        flags: CAN_REPLACE,
        reserved: [0; 2],
        delay: 0,
        qualities: [0; 2],
        ratio: 1.0,
        mic: Box::into_raw(Box::new(Mic::new(link))),
        user: std::ptr::null_mut(),
        id: i32::from_be_bytes(*b"kMic"),
        version: 1,
        process_replacing: process,
        process_double: None,
        future: [0; 56],
    }))
}

#[no_mangle]
pub extern "C" fn VSTPluginMain(_host: *const c_void) -> *mut Effect {
    effect(Mapped::create(NAME).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::null_mut;

    struct Host(*mut Effect);

    impl Host {
        fn new(name: &str, rate: f32) -> (Self, Mapped) {
            let host = Self(effect(Mapped::create(name).ok()));
            host.tell(SET_RATE, rate);
            (host, Mapped::open(name).unwrap())
        }

        fn tell(&self, code: i32, value: f32) -> isize {
            unsafe { ((*self.0).dispatcher)(self.0, code, 0, 0, null_mut(), value) }
        }

        fn run(&self, left: &[f32], right: &[f32]) -> [Vec<f32>; 2] {
            let mut out = [vec![9.0; left.len()], vec![9.0; left.len()]];
            let [a, b] = &mut out;
            let (inputs, outputs) = ([left.as_ptr(), right.as_ptr()], [a.as_mut_ptr(), b.as_mut_ptr()]);
            unsafe { ((*self.0).process_replacing)(self.0, inputs.as_ptr(), outputs.as_ptr(), left.len() as i32) };
            out
        }
    }

    impl Drop for Host {
        fn drop(&mut self) {
            self.tell(CLOSE, 0.0);
        }
    }

    fn voice(count: usize) -> Vec<f32> {
        (0..count).map(|i| (i as f32 * 0.05).sin() * 0.3).collect()
    }

    #[test]
    fn looks_the_way_a_host_expects() {
        assert_eq!(std::mem::offset_of!(Effect, inputs), 48);
        assert_eq!(std::mem::offset_of!(Effect, mic), 96);
        assert_eq!(std::mem::offset_of!(Effect, process_replacing), 120);
        assert_eq!(size_of::<Effect>(), 192);
        let (host, _link) = Host::new("ksuite-test-shape", 48_000.0);
        assert_eq!(host.tell(GET_VERSION, 0.0), 2400);
        assert_eq!(host.tell(12345, 0.0), 0);
    }

    #[test]
    fn leaves_the_microphone_untouched_when_not_live() {
        let (host, link) = Host::new("ksuite-test-quiet", 48_000.0);
        let mic = voice(480);
        for _ in 0..20 {
            link.ring.write([[0.5; 2]; 480]);
            assert_eq!(host.run(&mic, &mic), [mic.clone(), mic.clone()]);
        }
        link.set_voice(Some(1.0));
        std::thread::sleep(std::time::Duration::from_millis(1));
        (0..200).for_each(|_| _ = host.run(&mic, &mic));
        assert_eq!(host.run(&mic, &mic), [mic.clone(), mic.clone()], "live but silent must not change a bit either");
        assert!(link.beats() > 200 && (link.level() - 0.3).abs() < 0.01);
    }

    #[test]
    fn adds_the_music_and_never_clips() {
        let (host, link) = Host::new("ksuite-test-mix", 44_100.0);
        link.set_voice(Some(1.0));
        let mic = vec![0.1; 441];
        let mut last = Default::default();
        for _ in 0..60 {
            link.ring.write([[0.25, -0.5]; 480]);
            last = host.run(&mic, &mic);
        }
        let [left, right] = &last;
        assert!(left.iter().all(|v| (v - 0.35).abs() < 0.001) && right.iter().all(|v| (v + 0.4).abs() < 0.001));

        link.set_voice(Some(4.0));
        let shout = vec![0.9; 441];
        for _ in 0..100 {
            link.ring.write([[0.97; 2]; 480]);
            let [left, right] = host.run(&shout, &shout);
            assert!(left.iter().chain(&right).all(|v| v.abs() <= CEILING + 1e-4));
        }
    }

    #[test]
    fn an_app_that_vanished_gives_the_voice_back() {
        let (host, link) = Host::new("ksuite-test-crash", 48_000.0);
        let mic = voice(480);
        for _ in 0..12 {
            link.set_voice(Some(0.0));
            (0..100).for_each(|_| _ = host.run(&mic, &mic));
        }
        assert!(host.run(&mic, &mic)[0].iter().all(|v| *v == 0.0), "muted for as long as the app checks in");
        (0..600).for_each(|_| _ = host.run(&mic, &mic));
        assert_eq!(host.run(&mic, &mic), [mic.clone(), mic.clone()]);
        link.set_voice(Some(0.0));
        (0..100).for_each(|_| _ = host.run(&mic, &mic));
        assert!(host.run(&mic, &mic)[0].iter().all(|v| *v == 0.0), "and again once it is back");
    }

    #[test]
    fn two_apps_on_one_microphone_both_get_the_music() {
        let (one, link) = Host::new("ksuite-test-pair", 48_000.0);
        let (two, _) = Host::new("ksuite-test-pair", 48_000.0);
        link.set_voice(Some(1.0));
        let mic = vec![0.0; 480];
        let mut heard = (0.0, 0.0);
        for _ in 0..30 {
            link.ring.write([[0.5; 2]; 480]);
            heard = (one.run(&mic, &mic)[0][479], two.run(&mic, &mic)[0][479]);
        }
        assert!((heard.0 - 0.5).abs() < 0.001 && (heard.1 - 0.5).abs() < 0.001);
    }

    /// A panic in here would silence the whole PC, so throw everything at it.
    #[test]
    fn survives_whatever_it_is_given() {
        let mut seed = 7u64;
        let mut random = move |below: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % below
        };
        let odd = [f32::NAN, f32::INFINITY, -f32::INFINITY, 1e30, -0.0, 1e-42];
        let (host, link) = Host::new("ksuite-test-storm", 48_000.0);
        for _ in 0..4000 {
            match random(8) {
                0 => _ = host.tell(SET_RATE, [0.0, -5.0, 8000.0, 16_000.0, 44_100.0, 96_000.0, 192_000.0, f32::NAN, 1e12][random(9) as usize]),
                1 => link.set_voice([None, Some(0.0), Some(1.0), Some(4.0), Some(f32::NAN), Some(f32::INFINITY)][random(6) as usize]),
                2 => link.ring.write((0..random(40_000)).map(|i| [odd[i as usize % odd.len()]; 2])),
                _ => link.ring.write((0..random(2000)).map(|_| [0.3; 2])),
            }
            let count = [0, 1, 2, 31, 480, 1056, 5000, 20_000][random(8) as usize];
            let broken = random(2) == 0;
            let mic: Vec<f32> = (0..count).map(|i| if broken && random(500) == 0 { odd[i % odd.len()] } else { 0.1 }).collect();
            let out = host.run(&mic, &mic);
            assert!(broken || out.iter().flatten().all(|v| v.is_finite()), "bad music must not reach a good microphone");
        }
        unsafe {
            process(host.0, std::ptr::null(), std::ptr::null(), 10);
            process(host.0, [std::ptr::null(); 2].as_ptr(), [null_mut(); 2].as_ptr(), 10);
            ((*host.0).process)(null_mut(), std::ptr::null(), std::ptr::null(), 1);
        }
    }
}
