//! Records on a thread of its own until it is told to stop.

use kit::sound::RATE;
use kit::tape::{listen, with_media, Clock, Ear, Mixer, Tape};
use kit::Win;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{Error, Result};
use windows::Win32::Foundation::HWND;

/// How many bars of a wave there are in a second.
pub const BARS: usize = 20;
pub const BAR: usize = RATE as usize / BARS;

/// Why there is no recording.
#[derive(Clone, PartialEq, Debug)]
pub struct Trouble {
    /// Programs may not use the microphone.
    pub is_locked: bool,
    pub words: String,
}

impl From<Error> for Trouble {
    #[cfg(windows)]
    fn from(error: Error) -> Self {
        Self { is_locked: error.code() == windows::Win32::Foundation::E_ACCESSDENIED, words: error.message() }
    }

    #[cfg(not(windows))]
    fn from(error: Error) -> Self {
        Self { is_locked: false, words: error.to_string() }
    }
}

#[derive(Default)]
struct Orders {
    stop: AtomicBool,
    pause: AtomicBool,
    /// Milliseconds that are on the tape.
    long: AtomicU64,
    /// How loud every bar is.
    wave: Mutex<Vec<f32>>,
    failed: Mutex<Option<Trouble>>,
    is_done: AtomicBool,
}

pub struct Recording {
    pub path: PathBuf,
    orders: Arc<Orders>,
}

impl Recording {
    /// `done` is posted to the window once the file is written, or once that has failed.
    pub fn start(win: Win, done: u32, path: PathBuf, ears: Vec<Ear>) -> Self {
        let (orders, window) = (Arc::new(Orders::default()), win.hwnd.0 as isize);
        let (own, to) = (orders.clone(), path.clone());
        std::thread::spawn(move || {
            if let Err(error) = with_media(|| run(&to, &ears, &own)) {
                *own.failed.lock().unwrap() = Some(error.into());
            }
            own.is_done.store(true, Relaxed);
            Win { hwnd: HWND(window as *mut _) }.post(done, 0, 0);
        });
        Self { path, orders }
    }

    pub fn stop(&self) {
        self.orders.stop.store(true, Relaxed);
    }

    pub fn is_ending(&self) -> bool {
        self.orders.stop.load(Relaxed)
    }

    /// Waits until the file is written, but not forever.
    pub fn wait(&self) {
        let begin = Instant::now();
        while !self.orders.is_done.load(Relaxed) && begin.elapsed() < Duration::from_secs(4) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn pause(&self, on: bool) {
        self.orders.pause.store(on, Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.orders.pause.load(Relaxed)
    }

    pub fn seconds(&self) -> u64 {
        self.orders.long.load(Relaxed) / 1000
    }

    /// The last bars, the newest at the end.
    pub fn wave(&self, count: usize) -> Vec<f32> {
        let wave = self.orders.wave.lock().unwrap();
        wave[wave.len().saturating_sub(count)..].to_vec()
    }

    pub fn failed(&self) -> Option<Trouble> {
        self.orders.failed.lock().unwrap().clone()
    }
}

fn run(path: &Path, ears: &[Ear], orders: &Arc<Orders>) -> Result<()> {
    /// Sound is written this much later, so that all of it has arrived.
    const LATE: u64 = RATE as u64 / 5;
    kit::sound::join_audio();
    // Whatever cannot be heard at all is said now, not after an hour.
    ears.iter().try_for_each(|ear| ear.open().map(drop))?;
    std::fs::create_dir_all(path.parent().unwrap_or(path))?;
    let mut tape = Tape::create(path)?;
    let (send, heard) = channel();
    for (source, ear) in ears.iter().cloned().enumerate() {
        let orders = orders.clone();
        listen(source, ear, move || orders.stop.load(Relaxed), send.clone());
    }
    let (mut clock, mut mixer, mut meter) = (Clock::new(), Mixer::default(), Meter::default());
    loop {
        std::thread::sleep(Duration::from_millis(1000 / BARS as u64));
        let (is_over, was_paused) = (orders.stop.load(Relaxed), clock.is_paused());
        let moments = |at: Duration| (at.as_secs_f64() * RATE as f64) as u64;
        for (source, then, frames) in heard.try_iter().filter(|_| !was_paused) {
            mixer.add(source, moments(clock.at(then)), &frames);
        }
        clock.pause(orders.pause.load(Relaxed) && !is_over);
        let now = clock.at(Instant::now());
        orders.long.store(now.as_millis() as u64, Relaxed);
        let until = if is_over || clock.is_paused() { moments(now) } else { moments(now).saturating_sub(LATE) };
        let frames = mixer.take(until);
        tape.add(&frames)?;
        meter.add(&frames);
        orders.wave.lock().unwrap().append(&mut meter.bars);
        if is_over {
            return tape.finish();
        }
    }
}

/// Finds out how loud each bar is.
#[derive(Default)]
pub struct Meter {
    count: usize,
    loudest: f32,
    pub bars: Vec<f32>,
}

impl Meter {
    pub fn add(&mut self, frames: &[[f32; 2]]) {
        for frame in frames {
            self.loudest = self.loudest.max(frame[0].abs()).max(frame[1].abs());
            self.count += 1;
            if self.count == BAR {
                self.bars.push(self.loudest.min(1.0));
                (self.count, self.loudest) = (0, 0.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_as_loud_as_their_loudest_moment() {
        let mut meter = Meter::default();
        let mut frames = vec![[0.1, 0.0]; BAR * 2];
        frames[BAR + 7] = [0.0, -0.8];
        frames.chunks(100).for_each(|part| meter.add(part));
        assert_eq!(meter.bars, [0.1, 0.8]);
    }

    /// Records what the computer plays, with a pause in the middle.
    #[test]
    #[ignore = "plays a tone and needs a sound card"]
    fn what_is_heard_is_kept() {
        let path = std::env::temp_dir().join(format!("krec {}.{}", std::process::id(), kit::tape::ENDINGS[0]));
        let win = Win { hwnd: HWND::default() };
        let recording = Recording::start(win, 0, path.clone(), vec![Ear::Computer]);
        std::thread::sleep(Duration::from_millis(1500));
        recording.pause(true);
        std::thread::sleep(Duration::from_millis(1000));
        recording.pause(false);
        std::thread::sleep(Duration::from_millis(1000));
        recording.stop();
        recording.wait();
        assert!(recording.failed().is_none(), "{:?}", recording.failed());
        let long = with_media(|| Ok(kit::tape::Played::open(&path)?.long())).unwrap() as f32 / kit::tape::SECOND as f32;
        std::fs::remove_file(path).unwrap();
        assert!((long - 2.5).abs() < 0.3, "{long} seconds");
    }
}
