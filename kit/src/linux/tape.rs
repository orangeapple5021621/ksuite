//! Recordings as files: FLAC to write, and every kind of song to read.

use super::ffmpeg;
use super::flac::Flac;
use super::songs::{Piped, Song, Source};
use crate::sound::{Frame, RATE};
use crate::tape::{bent, SECOND};
use std::cell::RefCell;
use std::path::Path;
use std::time::Duration;
use windows::core::Result;

/// What can be read. The first is what a tape is written as.
pub const ENDINGS: [&str; 10] = ["flac", "m4a", "mp3", "wav", "ogg", "oga", "opus", "wma", "aac", "3gp"];

/// Nothing has to be got ready here.
pub fn with_media<T>(job: impl FnOnce() -> Result<T>) -> Result<T> {
    job()
}

/// A file of sound that is being written.
pub struct Tape {
    flac: Flac,
    frames: u64,
}

impl Tape {
    pub fn create(path: &Path) -> Result<Self> {
        Ok(Self { flac: Flac::create(path)?, frames: 0 })
    }

    pub fn add(&mut self, frames: &[Frame]) -> Result<()> {
        self.flac.add(frames.iter().map(|frame| frame.map(bent)))?;
        self.frames += frames.len() as u64;
        Ok(())
    }

    /// How many moments are on it.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn finish(self) -> Result<()> {
        Ok(self.flac.finish()?)
    }
}

/// The sound of a file, ready for a speaker.
pub struct Played {
    long: Duration,
    hand: RefCell<Hand>,
}

struct Hand {
    source: Box<dyn Source>,
    fitted: Option<Fitted>,
    /// How many moments were handed out, counted from the beginning of the file.
    at: u64,
    is_done: bool,
}

/// Asks `ffprobe` how long something is that only `ffmpeg` can read.
fn length(path: &Path) -> Option<Duration> {
    let mut command = ffmpeg::command("ffprobe")?;
    command.args(["-select_streams", "a:0", "-show_entries", "stream=codec_type:format=duration", "-of", "csv=p=0"]).arg(path);
    let said = String::from_utf8(ffmpeg::said(command, Duration::from_secs(10))?).ok()?;
    let mut lines = said.lines();
    lines.next().filter(|kind| kind.trim() == "audio")?;
    Duration::try_from_secs_f64(lines.next()?.trim().parse().ok()?).ok()
}

impl Played {
    pub fn open(path: &Path) -> Result<Self> {
        let (source, long): (Box<dyn Source>, _) = match Song::open(path) {
            Some(song) => {
                let long = song.length;
                (Box::new(song), long)
            }
            None => {
                let long = length(path).ok_or("nothing here can read that")?;
                (Box::new(Piped::new(path, 0, Box::new(|_| {}))), long)
            }
        };
        let fitted = (source.rate() != RATE).then(|| Fitted::new(source.rate()));
        Ok(Self { long, hand: RefCell::new(Hand { source, fitted, at: 0, is_done: false }) })
    }

    pub fn long(&self) -> i64 {
        (self.long.as_nanos() / 100) as i64
    }

    /// Goes to a moment and hands over what is heard from there on.
    pub fn go(&self, to: i64) -> Result<Option<(i64, Vec<Frame>)>> {
        let to = to.max(0) as u64;
        let mut hand = self.hand.borrow_mut();
        hand.source.go(Duration::from_nanos(to * 100));
        hand.fitted.iter_mut().for_each(Fitted::forget);
        (hand.at, hand.is_done) = (to * RATE as u64 / SECOND as u64, false);
        drop(hand);
        self.next()
    }

    /// What is heard next, and when.
    pub fn next(&self) -> Result<Option<(i64, Vec<Frame>)>> {
        let hand = &mut *self.hand.borrow_mut();
        let mut frames = Vec::new();
        while frames.is_empty() && !hand.is_done {
            let mut piece = Vec::new();
            hand.is_done = !hand.source.more(&mut piece);
            match &mut hand.fitted {
                Some(fitted) => fitted.add(&piece, hand.is_done, &mut frames),
                None => frames = piece,
            }
        }
        let at = hand.at as i64 * SECOND / RATE as i64;
        hand.at += frames.len() as u64;
        Ok((!frames.is_empty()).then_some((at, frames)))
    }
}

/// Makes sound with another number of moments in a second into ours.
struct Fitted {
    /// How far one of our moments is from the next, in so many parts of one of theirs.
    step: usize,
    parts: usize,
    /// How many of their moments count on each side.
    reach: usize,
    /// How much each counts, for every part that ours may lie at.
    weights: Vec<f32>,
    kept: Vec<Frame>,
    at: usize,
}

impl Fitted {
    fn new(rate: u32) -> Self {
        const REACH: f64 = 16.0;
        let shared = (1..=rate.min(RATE)).rev().find(|by| rate % by == 0 && RATE % by == 0).unwrap_or(1);
        let (step, parts) = ((rate / shared) as usize, (RATE / shared) as usize);
        // What is too high for ours has to go first.
        let wide = (rate as f64 / RATE as f64).max(1.0);
        let reach = (REACH * wide).ceil() as usize;
        let weight = |away: f64| {
            let (turn, edge) = (away * std::f64::consts::PI, (away / REACH).abs());
            let wave = if away == 0.0 { 1.0 } else { turn.sin() / turn };
            if edge < 1.0 { wave * (0.5 + 0.5 * (edge * std::f64::consts::PI).cos()) } else { 0.0 }
        };
        let weights = (0..parts).flat_map(|part| {
            let here = reach as f64 - 1.0 + part as f64 / parts as f64;
            let own: Vec<f64> = (0..2 * reach).map(|i| weight((i as f64 - here) / wide)).collect();
            let all: f64 = own.iter().sum();
            own.into_iter().map(move |weight| (weight / all) as f32)
        }).collect();
        let mut fitted = Self { step, parts, reach, weights, kept: Vec::new(), at: 0 };
        fitted.forget();
        fitted
    }

    fn forget(&mut self) {
        self.kept = vec![[0.0; 2]; self.reach - 1];
        self.at = 0;
    }

    fn add(&mut self, piece: &[Frame], is_last: bool, out: &mut Vec<Frame>) {
        self.kept.extend(piece);
        if is_last {
            self.kept.extend(vec![[0.0; 2]; self.reach]);
        }
        let wide = 2 * self.reach;
        while self.at / self.parts + wide <= self.kept.len() {
            let (first, part) = (self.at / self.parts, self.at % self.parts);
            let sum = self.kept[first..first + wide].iter().zip(&self.weights[part * wide..]).fold([0.0; 2], |sum, (frame, weight)| [sum[0] + frame[0] * weight, sum[1] + frame[1] * weight]);
            out.push(sum);
            self.at += self.step;
        }
        let passed = (self.at / self.parts).min(self.kept.len());
        self.kept.drain(..passed);
        self.at -= passed * self.parts;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_rates_keep_their_tones() {
        for rate in [8_000, 22_050, 44_100, 96_000] {
            let tone = |at: f64| (at * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.5;
            let sound: Vec<Frame> = (0..rate).map(|i| [tone(i as f64 / rate as f64); 2]).collect();
            let (mut fitted, mut out) = (Fitted::new(rate), Vec::new());
            sound.chunks(777).for_each(|piece| fitted.add(piece, false, &mut out));
            fitted.add(&[], true, &mut out);
            assert!(out.len().abs_diff(RATE as usize) <= 1, "{rate}: {}", out.len());
            let worst = (2000..RATE as usize - 2000).map(|i| (out[i][0] - tone(i as f64 / RATE as f64)).abs()).fold(0.0, f32::max);
            assert!(worst < 0.004, "{rate}: {worst}");
        }
    }

    #[test]
    fn what_is_too_high_does_not_come_back_lower() {
        let sound: Vec<Frame> = (0..96_000).map(|i| [(i as f32 * 36_000.0 / 96_000.0 * std::f32::consts::TAU).sin(); 2]).collect();
        let (mut fitted, mut out) = (Fitted::new(96_000), Vec::new());
        fitted.add(&sound, true, &mut out);
        assert!(out[1000..47_000].iter().all(|frame| frame[0].abs() < 0.01));
    }
}
