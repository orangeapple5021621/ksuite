//! The equaliser, the bass and the boost.

use kmic::{peak, Frame, CEILING, RATE};
use std::collections::VecDeque;
use std::f64::consts::{SQRT_2, TAU};

/// The middle of each equaliser band in Hz. The first and last also shape all that lies beyond.
pub const BANDS: [f32; 7] = [60.0, 150.0, 400.0, 1000.0, 2500.0, 6300.0, 14_000.0];

/// The most a band can be raised or lowered, in dB.
pub const REACH: f32 = 12.0;
pub const MOST_BASS: f32 = 18.0;
pub const MOST_BOOST: f32 = 24.0;

const BASS_BELOW: f32 = 110.0;

/// What the sound is shaped to, everything in dB.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Tone {
    pub bands: [f32; 7],
    pub bass: f32,
    pub boost: f32,
}

impl Tone {
    fn filters(&self) -> Vec<Filter> {
        let last = BANDS.len() - 1;
        let band = |(i, (hertz, db)): (usize, (&f32, &f32))| match i {
            0 => Filter::shelf(*hertz * 1.4, *db, false),
            i if i == last => Filter::shelf(*hertz * 0.7, *db, true),
            _ => Filter::peak(*hertz, *db),
        };
        let bands = BANDS.iter().zip(&self.bands).enumerate().filter(|(_, (_, db))| db.abs() > 0.05).map(band);
        bands.chain((self.bass > 0.05).then(|| Filter::shelf(BASS_BELOW, self.bass, false))).collect()
    }

    /// How much each of `hertz` is raised in dB, without the boost.
    pub fn curve(&self, hertz: impl Iterator<Item = f32>) -> Vec<f32> {
        let filters = self.filters();
        hertz.map(|hertz| filters.iter().map(|filter| filter.gain(hertz)).sum()).collect()
    }
}

/// One second-order filter, after the Audio EQ Cookbook.
#[derive(Clone, Copy, PartialEq)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
}

impl Filter {
    fn peak(hertz: f32, db: f32) -> Self {
        let (a, turn) = (10f64.powf(db as f64 / 40.0), TAU * hertz as f64 / RATE);
        let (alpha, cos) = (turn.sin() / 2.0, turn.cos());
        Self::scaled([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a])
    }

    fn shelf(hertz: f32, db: f32, high: bool) -> Self {
        let (a, turn) = (10f64.powf(db as f64 / 40.0), TAU * hertz as f64 / RATE);
        let root = 2.0 * a.sqrt() * turn.sin() / SQRT_2;
        // The high shelf is the low one seen from the other end of the spectrum.
        let side = if high { -1.0 } else { 1.0 };
        let cos = turn.cos() * side;
        let b = [a * (a + 1.0 - (a - 1.0) * cos + root), 2.0 * a * (a - 1.0 - (a + 1.0) * cos) * side, a * (a + 1.0 - (a - 1.0) * cos - root)];
        let a = [a + 1.0 + (a - 1.0) * cos + root, -2.0 * (a - 1.0 + (a + 1.0) * cos) * side, a + 1.0 + (a - 1.0) * cos - root];
        Self::scaled(b, a)
    }

    fn scaled(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]] }
    }

    fn gain(&self, hertz: f32) -> f32 {
        let turn = TAU * hertz as f64 / RATE;
        let size = |c: [f64; 3]| {
            let real = c[0] + c[1] * turn.cos() + c[2] * (2.0 * turn).cos();
            let other = c[1] * turn.sin() + c[2] * (2.0 * turn).sin();
            real * real + other * other
        };
        (10.0 * (size(self.b) / size([1.0, self.a[0], self.a[1]])).log10()) as f32
    }
}

/// Puts a `Tone` on running sound. Whatever comes in, nothing louder than the ceiling comes out.
#[derive(Default)]
pub struct Shaper {
    tone: Tone,
    filters: Vec<Filter>,
    memory: [[[f64; 2]; 2]; BANDS.len() + 1],
    gain: f32,
    limiter: Limiter,
}

impl Shaper {
    pub fn set(&mut self, tone: Tone) {
        if tone == self.tone {
            return;
        }
        let filters = tone.filters();
        if filters.len() != self.filters.len() {
            self.memory = Default::default();
        }
        (self.tone, self.filters) = (tone, filters);
    }

    /// `volume` comes on top of the boost, before the ceiling.
    pub fn run(&mut self, sound: &mut [Frame], volume: f32) {
        let goal = volume * 10f32.powf(self.tone.boost / 20.0);
        for frame in sound {
            self.gain += (goal - self.gain) * 0.003;
            for (side, sample) in frame.iter_mut().enumerate() {
                let mut x = if sample.is_finite() { *sample as f64 } else { 0.0 };
                for (filter, memory) in self.filters.iter().zip(&mut self.memory) {
                    let z = &mut memory[side];
                    let y = filter.b[0] * x + z[0];
                    // The tiny offset keeps silence from turning into very slow numbers.
                    z[0] = filter.b[1] * x - filter.a[0] * y + z[1] + 1e-20;
                    z[1] = filter.b[2] * x - filter.a[1] * y;
                    x = y;
                }
                *sample = x as f32 * self.gain;
            }
            *frame = self.limiter.step(*frame);
        }
    }
}

/// Turns loud moments down just before they happen, so a boost makes sound louder, not broken.
struct Limiter {
    waiting: VecDeque<Frame>,
    /// Lowest gains of the last `AHEAD` frames, each with the frame it belongs to.
    lowest: VecDeque<(u64, f32)>,
    recent: VecDeque<f32>,
    sum: f64,
    held: f32,
    now: u64,
}

/// 5 ms, long enough to turn down without a click.
const AHEAD: usize = 240;

impl Default for Limiter {
    fn default() -> Self {
        Self {
            waiting: VecDeque::from(vec![[0.0; 2]; AHEAD - 1]),
            lowest: VecDeque::with_capacity(AHEAD + 1),
            recent: VecDeque::from(vec![1.0; AHEAD]),
            sum: AHEAD as f64,
            held: 1.0,
            now: 0,
        }
    }
}

impl Limiter {
    fn step(&mut self, frame: Frame) -> Frame {
        let gain = (CEILING / peak(frame).max(CEILING)).min(1.0);
        while self.lowest.back().is_some_and(|(_, other)| *other >= gain) {
            self.lowest.pop_back();
        }
        self.lowest.push_back((self.now, gain));
        self.now += 1;
        if self.lowest.front().is_some_and(|(at, _)| at + (AHEAD as u64) < self.now) {
            self.lowest.pop_front();
        }
        let lowest = self.lowest.front().map_or(1.0, |(_, gain)| *gain);
        // Down at once, back up over about a fifth of a second.
        self.held = lowest.min(self.held + (1.0 - self.held) * 0.0003 + 1e-6);
        self.sum += self.held as f64 - self.recent.pop_front().unwrap_or(1.0) as f64;
        self.recent.push_back(self.held);
        self.waiting.push_back(frame);
        let gain = (self.sum / AHEAD as f64) as f32;
        self.waiting.pop_front().unwrap_or_default().map(|sample| (sample * gain).clamp(-CEILING, CEILING))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, size: f32, count: usize) -> Vec<Frame> {
        (0..count).map(|i| [(TAU as f32 * hertz * i as f32 / RATE as f32).sin() * size; 2]).collect()
    }

    fn loudness(sound: &[Frame]) -> f32 {
        let half = &sound[sound.len() / 2..];
        10.0 * (half.iter().map(|[left, _]| left * left).sum::<f32>() / half.len() as f32 * 2.0).log10()
    }

    fn shaped(tone_: Tone, hertz: f32, size: f32) -> Vec<Frame> {
        let mut sound = tone(hertz, size, 48_000);
        let mut shaper = Shaper::default();
        shaper.set(tone_);
        shaper.run(&mut sound, 1.0);
        sound
    }

    #[test]
    fn the_drawn_curve_is_what_the_sound_gets() {
        let mix = Tone { bands: [6.0, -4.0, 0.0, 8.0, -10.0, 3.0, 12.0], bass: 9.0, boost: 0.0 };
        for hertz in [40.0, 100.0, 400.0, 1000.0, 3000.0, 9000.0, 16_000.0] {
            let drawn = mix.curve([hertz].into_iter())[0];
            let real = loudness(&shaped(mix, hertz, 0.01)) + 40.0;
            assert!((drawn - real).abs() < 0.3, "{hertz} Hz: drawn {drawn}, real {real}");
        }
    }

    #[test]
    fn bass_raises_only_the_low_end() {
        let curve = Tone { bass: 12.0, ..Default::default() }.curve([40.0, 2000.0, 10_000.0].into_iter());
        assert!(curve[0] > 11.0 && curve[1].abs() < 0.2 && curve[2].abs() < 0.1, "{curve:?}");
    }

    #[test]
    fn flat_changes_nothing_but_the_delay() {
        let sound = tone(1000.0, 0.5, 48_000);
        let out = shaped(Tone::default(), 1000.0, 0.5);
        let same = |i: usize| (out[i][0] - sound[i + 1 - AHEAD][0]).abs() < 1e-4;
        assert!((20_000..40_000).all(same));
    }

    #[test]
    fn boost_makes_it_louder_without_breaking_it() {
        let quiet = shaped(Tone::default(), 200.0, 0.1);
        let loud = shaped(Tone { boost: 24.0, ..Default::default() }, 200.0, 0.1);
        assert!(loud.iter().flatten().all(|v| v.abs() <= CEILING));
        assert!(loudness(&loud) - loudness(&quiet) > 19.0);
        // A held tone keeps its shape: what is left after removing the tone itself is tiny.
        let part = &loud[24_000..48_000];
        let (mut sin, mut cos) = (0.0, 0.0);
        for (i, [v, _]) in part.iter().enumerate() {
            let turn = TAU as f32 * 200.0 * i as f32 / RATE as f32;
            (sin, cos) = (sin + v * turn.sin(), cos + v * turn.cos());
        }
        let clean = (sin * sin + cos * cos) * 2.0 / part.len() as f32;
        let all: f32 = part.iter().map(|[v, _]| v * v).sum();
        assert!(1.0 - clean / all < 0.002, "{} of the sound is distortion", 1.0 - clean / all);
    }

    #[test]
    fn broken_samples_do_not_stick() {
        let mut shaper = Shaper::default();
        shaper.set(Tone { bands: [12.0; 7], bass: 18.0, boost: 24.0 });
        let mut sound = vec![[f32::NAN, f32::INFINITY], [1e30, -1e30]];
        sound.extend(tone(100.0, 1.0, 96_000));
        shaper.run(&mut sound, 4.0);
        assert!(sound.iter().flatten().all(|v| v.abs() <= CEILING));
        assert!(loudness(&sound) > -6.0);
    }
}
