//! Plays sound faster or slower at the same pitch: short pieces follow each other more or less closely, each of them
//! laid where it fits best to the end of the one before.

use kit::songs::Source;
use kit::sound::Frame;
use std::time::Duration;

pub struct Stretch {
    rate: u32,
    /// What was unpacked and is still needed, and where it goes on in there.
    heard: Vec<Frame>,
    at: f64,
    /// Where the last piece would have gone on in there.
    joint: Option<usize>,
    /// Where it was sent to last, and how much was thrown away since.
    start: Duration,
    gone: u64,
}

impl Stretch {
    pub fn new(rate: u32) -> Self {
        Self { rate, heard: Vec::new(), at: 0.0, joint: None, start: Duration::ZERO, gone: 0 }
    }

    pub fn go(&mut self, to: Duration) {
        *self = Self { start: to, ..Self::new(self.rate) };
    }

    /// Where the sound is that comes next.
    pub fn place(&self) -> Duration {
        self.start + Duration::from_secs_f64((self.gone as f64 + self.at) / self.rate as f64)
    }

    /// Adds the next piece. False if there is none.
    pub fn more(&mut self, speed: f32, source: &mut dyn Source, out: &mut Vec<Frame>) -> bool {
        let (step, reach) = (self.rate as usize * 15 / 1000, self.rate as usize * 8 / 1000);
        let is_plain = speed == 1.0 && self.joint.is_none();
        let at = self.at as usize;
        let needed = if is_plain { at + 1 } else { at + reach + step * 2 };
        while self.heard.len() < needed && source.more(&mut self.heard) {}
        if is_plain || self.heard.len() < needed {
            out.extend(self.heard.get(self.joint.take().unwrap_or(at)..).unwrap_or_default());
            self.gone += self.heard.len() as u64;
            (self.at, self.heard) = (0.0, Vec::new());
            return !out.is_empty();
        }
        let from = self.joint.map_or(at, |joint| self.best(&self.heard[joint..joint + step], at, reach));
        let joint = self.joint.unwrap_or(from);
        out.extend((0..step).map(|i| {
            let (last, next, part) = (self.heard[joint + i], self.heard[from + i], (i as f32 + 0.5) / step as f32);
            [0, 1].map(|ear| last[ear] + (next[ear] - last[ear]) * part)
        }));
        if speed == 1.0 {
            (self.joint, self.at) = (None, (from + step) as f64);
        } else {
            self.joint = Some(from + step);
            self.at += step as f64 * speed as f64;
        }
        let used = (self.at as usize).saturating_sub(reach).min(self.joint.unwrap_or(usize::MAX));
        if used > self.rate as usize / 2 {
            self.heard.drain(..used);
            self.gone += used as u64;
            self.at -= used as f64;
            self.joint = self.joint.map(|joint| joint - used);
        }
        true
    }

    /// The place near `at` that sounds most like what should come.
    fn best(&self, tail: &[Frame], at: usize, reach: usize) -> usize {
        /// Only low tones matter for that.
        const EACH: usize = 4;
        let both = |frame: &Frame| frame[0] + frame[1];
        let wanted: Vec<f32> = tail.iter().step_by(EACH).map(both).collect();
        let alike = |from: usize| {
            let (mut product, mut size) = (0.0f32, 1e-6f32);
            for (wanted, here) in wanted.iter().zip(self.heard[from..].iter().step_by(EACH)) {
                let here = both(here);
                product += wanted * here;
                size += here * here;
            }
            product / size.sqrt()
        };
        (at.saturating_sub(reach)..=at + reach).max_by(|a, b| alike(*a).total_cmp(&alike(*b))).unwrap_or(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A tone of 440 Hz.
    struct Tone(usize, usize);

    impl Source for Tone {
        fn rate(&self) -> u32 {
            RATE
        }

        fn go(&mut self, _: Duration) {}

        fn more(&mut self, out: &mut Vec<Frame>) -> bool {
            let count = self.1.min(1000);
            out.extend((self.0..self.0 + count).map(|i| [(i as f32 * std::f32::consts::TAU * 440.0 / RATE as f32).sin(); 2]));
            (self.0, self.1) = (self.0 + count, self.1 - count);
            count > 0
        }
    }

    fn played(speed: impl Fn(usize) -> f32) -> (Vec<Frame>, Duration) {
        let (mut stretch, mut tone, mut all) = (Stretch::new(RATE), Tone(0, RATE as usize * 2), Vec::new());
        loop {
            let mut part = Vec::new();
            if !stretch.more(speed(all.len()), &mut tone, &mut part) {
                return (all, stretch.place());
            }
            all.extend(part);
        }
    }

    fn pitch(sound: &[Frame]) -> f32 {
        let turns = sound.windows(2).filter(|pair| pair[0][0] < 0.0 && pair[1][0] >= 0.0).count();
        turns as f32 * RATE as f32 / sound.len() as f32
    }

    #[test]
    fn faster_sound_is_shorter_and_no_higher() {
        for speed in [0.5, 1.0, 1.5, 2.0] {
            let (sound, place) = played(|_| speed);
            let seconds = sound.len() as f32 / RATE as f32;
            assert!((seconds - 2.0 / speed).abs() < 0.06, "{seconds} at {speed}");
            assert!((pitch(&sound) - 440.0).abs() < 4.0, "{} at {speed}", pitch(&sound));
            assert!((place.as_secs_f32() - 2.0).abs() < 0.001, "{place:?}");
        }
    }

    #[test]
    fn another_speed_makes_no_click() {
        let (sound, _) = played(|count| if count / 20_000 % 2 == 0 { 1.0 } else { 1.5 });
        let steepest = sound.windows(2).map(|pair| (pair[1][0] - pair[0][0]).abs()).fold(0.0, f32::max);
        assert!(steepest < 0.08, "{steepest}");
    }
}
