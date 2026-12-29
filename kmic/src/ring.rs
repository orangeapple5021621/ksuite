//! Handing sound between threads and programs whose clocks never agree exactly.

use crate::sinc::Sinc;
use crate::{Frame, RATE};
use std::sync::atomic::{AtomicU64, Ordering::*};

const SIZE: u64 = 1 << 14;

/// The last third of a second of sound. One writer, any number of readers, no locks.
/// All zeroes is a valid empty ring, so fresh shared memory can be used as one.
#[repr(C)]
pub struct Ring {
    written: AtomicU64,
    frames: [AtomicU64; SIZE as usize],
}

impl Default for Ring {
    fn default() -> Self {
        Self { written: AtomicU64::new(0), frames: [const { AtomicU64::new(0) }; SIZE as usize] }
    }
}

impl Ring {
    pub fn written(&self) -> u64 {
        self.written.load(Acquire)
    }

    pub fn write(&self, frames: impl IntoIterator<Item = Frame>) {
        let mut at = self.written.load(Relaxed);
        for [left, right] in frames {
            let both = (left.to_bits() as u64) << 32 | right.to_bits() as u64;
            self.frames[(at % SIZE) as usize].store(both, Relaxed);
            at += 1;
        }
        self.written.store(at, Release);
    }

    fn frame(&self, at: u64) -> Frame {
        let both = self.frames[(at % SIZE) as usize].load(Relaxed);
        [f32::from_bits((both >> 32) as u32), f32::from_bits(both as u32)]
    }
}

/// Reads a ring at another clock's pace. It stays a fixed distance behind the writer by playing
/// a few thousandths of a percent faster or slower, which nobody can hear.
pub struct Follower {
    sinc: Sinc,
    step: f64,
    speed: f64,
    at: f64,
    /// Smoothed distance to the writer.
    lag: f64,
    /// Where the sound broke off; nothing before it is played again.
    floor: u64,
    playing: bool,
    fade: f32,
}

/// Spare sound kept for moments when either side runs late: 19 ms.
const SPARE: f64 = 900.0;
const FADE: f32 = 1.0 / 64.0;

impl Follower {
    /// For a reader that takes `rate` frames a second.
    pub fn new(rate: f64) -> Self {
        let step = RATE / if rate.is_finite() { rate.clamp(8000.0, 768_000.0) } else { RATE };
        Self { sinc: Sinc::new(step), step, speed: step, at: 0.0, lag: 0.0, floor: 0, playing: false, fade: 0.0 }
    }

    /// Skips everything written so far.
    pub fn skip(&mut self, ring: &Ring) {
        self.floor = ring.written();
        self.playing = false;
    }

    /// Gets ready to read `count` frames with `next`. False means there is no sound right now.
    pub fn begin(&mut self, ring: &Ring, count: usize) -> bool {
        let written = ring.written();
        let need = count as f64 * self.step * 1.01 + self.sinc.half() as f64 + 1.0;
        let target = need + SPARE;
        if target > (SIZE / 2) as f64 {
            return false;
        }
        let mut ahead = written as f64 - self.at;
        if self.playing && ahead < need {
            self.skip(ring);
        }
        if !self.playing {
            // A ring that starts over from zero belongs to a restarted writer.
            self.floor = self.floor.min(written);
            if ((written - self.floor) as f64) < target {
                return false;
            }
            // From the very first frame, so the start of a short sound is never cut off.
            (self.playing, self.fade, self.at) = (true, 0.0, self.floor as f64);
            ahead = (written - self.floor) as f64;
            self.lag = ahead;
        }
        if ahead > target + SPARE * 5.0 {
            (self.at, self.lag) = (written as f64 - target, target);
            ahead = target;
        }
        let seconds = count as f64 * self.step / RATE;
        self.lag += (ahead - self.lag) * (seconds * 2.0).min(1.0);
        self.speed = self.step * (1.0 + ((self.lag - target) * 5e-6).clamp(-0.002, 0.002));
        true
    }

    pub fn next(&mut self, ring: &Ring) -> Frame {
        let whole = self.at as u64;
        let first = whole.wrapping_sub(self.sinc.half() as u64 - 1);
        let [left, right] = self.sinc.read(self.at - whole as f64, |k| ring.frame(first.wrapping_add(k as u64)));
        self.at += self.speed;
        self.fade = (self.fade + FADE).min(1.0);
        [left * self.fade, right * self.fade]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    /// A minute of a tone passed between clocks that differ, with writes that come late.
    fn run(reader_rate: f64, block: usize, writer_drift: f64) -> (u32, f32) {
        let (ring, mut follower) = (Ring::default(), Follower::new(reader_rate));
        let (mut made, mut breaks, mut roughest) = (0u64, 0, 0.0f32);
        let mut last = [0.0f32; 2];
        let mut running = false;
        let mut seed = 1u32;
        for call in 0..(60.0 * reader_rate / block as f64) as u64 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let late = (seed >> 24) as f64 / 255.0 * 0.006;
            let now = call as f64 * block as f64 / reader_rate - late;
            let due = ((now.max(0.0) / 0.01).floor() * 0.01 * RATE * (1.0 + writer_drift)) as u64;
            ring.write((made..due.max(made)).map(|i| [(TAU * 440.0 * i as f64 / RATE).sin() as f32 * 0.5; 2]));
            made = made.max(due);
            if !follower.begin(&ring, block) {
                breaks += running as u32;
                continue;
            }
            let settled = running;
            running = true;
            for _ in 0..block {
                let [now, _] = follower.next(&ring);
                if settled {
                    // For a smooth 440 Hz tone the bend between samples stays tiny.
                    roughest = roughest.max((now - 2.0 * last[0] + last[1]).abs());
                }
                last = [now, last[0]];
            }
        }
        assert!(running);
        (breaks, roughest)
    }

    fn stays_smooth(rate: f64, block: usize) {
        for drift in [0.0, 300e-6, -300e-6] {
            let (breaks, roughest) = run(rate, block, drift);
            let bend = 0.5 * (TAU * 440.0 / rate).powi(2) as f32;
            assert_eq!(breaks, 0, "{rate} Hz, blocks of {block}, drift {drift}");
            assert!(roughest < bend * 1.1 + 2e-4, "{rate} Hz, blocks of {block}, drift {drift}: {roughest} against {bend}");
        }
    }

    // One test for each kind of microphone, so they run side by side.
    #[test]
    fn stays_smooth_at_48_khz() {
        stays_smooth(48_000.0, 480);
    }

    #[test]
    fn stays_smooth_at_44_khz() {
        stays_smooth(44_100.0, 441);
    }

    #[test]
    fn stays_smooth_in_small_blocks() {
        stays_smooth(48_000.0, 128);
    }

    #[test]
    fn stays_smooth_in_large_blocks() {
        stays_smooth(48_000.0, 1056);
    }

    #[test]
    fn stays_smooth_at_96_khz() {
        stays_smooth(96_000.0, 960);
    }

    #[test]
    fn stays_smooth_at_192_khz() {
        stays_smooth(192_000.0, 1920);
    }

    #[test]
    fn a_pause_never_repeats_old_sound() {
        let (ring, mut follower) = (Ring::default(), Follower::new(RATE));
        let mut heard = Vec::new();
        let mut step = |value: Option<f32>| {
            if let Some(value) = value {
                ring.write([[value; 2]; 480]);
            }
            if follower.begin(&ring, 480) {
                (0..480).for_each(|_| heard.push(follower.next(&ring)[0]));
            }
        };
        (0..20).for_each(|_| step(Some(0.25)));
        (0..20).for_each(|_| step(None));
        (0..20).for_each(|_| step(Some(-0.25)));
        let turn = heard.iter().position(|v| *v < -0.01).unwrap();
        assert!(heard[turn..].iter().all(|v| *v < 0.01), "sound from before the pause came back");
    }

    #[test]
    fn a_late_reader_still_gets_the_start() {
        let (ring, mut follower) = (Ring::default(), Follower::new(RATE));
        ring.write((0..3000).map(|i| [i as f32; 2]));
        assert!(follower.begin(&ring, 480));
        let heard: Vec<f32> = (0..480).map(|_| follower.next(&ring)[0]).collect();
        assert!((heard[100] - 100.0).abs() < 1.0 && (heard[400] - 400.0).abs() < 2.0, "{} {}", heard[100], heard[400]);
    }

    #[test]
    fn a_restarted_writer_is_picked_up() {
        let old = Ring::default();
        (0..100).for_each(|_| old.write([[0.1; 2]; 480]));
        let mut follower = Follower::new(RATE);
        follower.skip(&old);
        let new = Ring::default();
        let started = (0..10).any(|_| {
            new.write([[0.5; 2]; 480]);
            follower.begin(&new, 480)
        });
        assert!(started);
    }
}
