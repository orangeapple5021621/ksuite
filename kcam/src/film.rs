//! Writes a film with what the camera sees and the microphone hears.

use crate::native::{Lens, Reel, Shot};
use kit::sound::RATE;
use kit::tape::{listen, Clock, Ear, Heard, Mixer, SECOND};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::core::Result;

pub struct Film {
    reel: Reel,
    sound: Option<Sound>,
    clock: Clock,
    last: i64,
}

struct Sound {
    heard: Receiver<Heard>,
    mixer: Mixer,
    written: u64,
    is_over: Arc<AtomicBool>,
}

fn moments(at: Duration) -> u64 {
    (at.as_secs_f64() * RATE as f64) as u64
}

impl Film {
    pub fn begin(path: &Path, lens: &Lens, ear: Option<Ear>) -> Result<Self> {
        // Without a microphone the film is silent, which is better than none.
        let ear = ear.filter(|ear| ear.open().is_ok());
        let reel = Reel::begin(path, lens, ear.is_some())?;
        let sound = ear.map(|ear| {
            let ((send, heard), is_over) = (channel(), Arc::new(AtomicBool::new(false)));
            let own = is_over.clone();
            listen(0, ear, move || own.load(Relaxed), send);
            Sound { heard, mixer: Mixer::default(), written: 0, is_over }
        });
        Ok(Self { reel, sound, clock: Clock::new(), last: -1 })
    }

    pub fn has_sound(&self) -> bool {
        self.sound.is_some()
    }

    pub fn seconds(&self) -> u64 {
        self.clock.at(Instant::now()).as_secs()
    }

    pub fn pause(&mut self, on: bool) {
        self.hear(false).ok();
        self.clock.pause(on);
    }

    /// Adds what is seen now.
    pub fn add(&mut self, lens: &mut Lens, shot: &Shot) -> Result<()> {
        self.hear(false)?;
        if self.clock.is_paused() {
            return Ok(());
        }
        let at = (self.clock.at(Instant::now()).as_nanos() / 100) as i64;
        let at = if self.last < 0 { 0 } else { at.max(self.last + 1) };
        self.last = at;
        self.reel.picture(lens, shot, at)
    }

    fn hear(&mut self, is_end: bool) -> Result<()> {
        /// Sound is written this much later, so that all of it has arrived.
        const LATE: u64 = RATE as u64 / 5;
        let Some(sound) = &mut self.sound else { return Ok(()) };
        let is_paused = self.clock.is_paused();
        for (source, then, frames) in sound.heard.try_iter().filter(|_| !is_paused) {
            sound.mixer.add(source, moments(self.clock.at(then)), &frames);
        }
        let now = moments(self.clock.at(Instant::now()));
        let until = if is_end || is_paused { now } else { now.saturating_sub(LATE) };
        if until >= sound.written + RATE as u64 / 20 || is_end {
            self.reel.sound(&sound.mixer.take(until), sound.written as i64 * SECOND / RATE as i64)?;
            sound.written = sound.written.max(until);
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.hear(true)?;
        self.reel.finish()
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.is_over.store(true, Relaxed);
    }
}
