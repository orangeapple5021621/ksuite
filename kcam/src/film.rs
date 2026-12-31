//! Writes a film with what the camera sees and the microphone hears.

use kit::film::{attributes, film_size, pressed_kind};
use kit::sound::RATE;
use kit::tape::{add_sound, listen, write_sound, Clock, Ear, Heard, Mixer, SECOND};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{Result, HSTRING};
use windows::Win32::Media::MediaFoundation::*;

pub struct Film {
    writer: IMFSinkWriter,
    video: u32,
    sound: Option<Sound>,
    clock: Clock,
    long: i64,
    last: i64,
}

struct Sound {
    stream: u32,
    heard: Receiver<Heard>,
    mixer: Mixer,
    written: u64,
    is_over: Arc<AtomicBool>,
}

fn moments(at: Duration) -> u64 {
    (at.as_secs_f64() * RATE as f64) as u64
}

impl Film {
    /// `sent` is how the pictures come.
    pub fn begin(path: &Path, sent: &IMFMediaType, (w, h): (i32, i32), speed: u32, ear: Option<Ear>) -> Result<Self> {
        unsafe {
            let ways = attributes(1)?;
            ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &ways)?;
            let video = writer.AddStream(&pressed_kind(film_size(w as u32, h as u32), speed)?)?;
            writer.SetInputMediaType(video, sent, None)?;
            // Without a microphone the film is silent, which is better than none.
            let sound = ear.filter(|ear| ear.open().is_ok()).map(|ear| -> Result<Sound> {
                let ((send, heard), is_over) = (channel(), Arc::new(AtomicBool::new(false)));
                let own = is_over.clone();
                let stream = add_sound(&writer)?;
                listen(0, ear, move || own.load(Relaxed), send);
                Ok(Sound { stream, heard, mixer: Mixer::default(), written: 0, is_over })
            });
            let sound = sound.transpose()?;
            writer.BeginWriting()?;
            Ok(Self { writer, video, sound, clock: Clock::new(), long: SECOND / speed as i64, last: -1 })
        }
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
    pub fn add(&mut self, sample: &IMFSample) -> Result<()> {
        self.hear(false)?;
        if self.clock.is_paused() {
            return Ok(());
        }
        let at = (self.clock.at(Instant::now()).as_nanos() / 100) as i64;
        let at = if self.last < 0 { 0 } else { at.max(self.last + 1) };
        self.last = at;
        unsafe {
            sample.SetSampleTime(at)?;
            sample.SetSampleDuration(self.long)?;
            self.writer.WriteSample(self.video, sample)
        }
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
            write_sound(&self.writer, sound.stream, &sound.mixer.take(until), sound.written as i64 * SECOND / RATE as i64)?;
            sound.written = sound.written.max(until);
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.hear(true)?;
        unsafe { self.writer.Finalize() }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.sound.iter().for_each(|sound| sound.is_over.store(true, Relaxed));
    }
}
