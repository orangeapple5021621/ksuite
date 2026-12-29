//! Reading sound between its samples, for changing its rate.

use crate::Frame;
use std::f64::consts::PI;

/// Fractions of a sample the table holds; positions in between are blended.
const PHASES: usize = 256;

pub struct Sinc {
    half: usize,
    table: Vec<f32>,
}

impl Sinc {
    /// `step` is how many input frames one output frame moves. Above 1, tones too high for the
    /// slower rate are taken out so they cannot fold back as noise.
    pub fn new(step: f64) -> Self {
        let squeeze = step.clamp(1.0, 8.0);
        let half = (16.0 * squeeze).ceil() as usize;
        let cutoff = 0.95 / squeeze;
        let mut table = Vec::with_capacity((PHASES + 1) * half * 2);
        for phase in 0..=PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..half * 2)
                .map(|tap| {
                    let x = tap as f64 - (half - 1) as f64 - fraction;
                    let window = 0.42 + 0.5 * (PI * x / half as f64).cos() + 0.08 * (2.0 * PI * x / half as f64).cos();
                    let wave = if x.abs() < 1e-9 { cutoff } else { (PI * cutoff * x).sin() / (PI * x) };
                    wave * window.max(0.0)
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|tap| (tap / sum) as f32));
        }
        Self { half, table }
    }

    /// Frames needed on each side of a position.
    pub fn half(&self) -> usize {
        self.half
    }

    /// The sound `fraction` of the way from frame `half - 1` to frame `half` of what `frame` gives.
    pub fn read(&self, fraction: f64, frame: impl Fn(usize) -> Frame) -> Frame {
        let place = fraction.clamp(0.0, 1.0) * PHASES as f64;
        let phase = (place as usize).min(PHASES - 1);
        let blend = (place - phase as f64) as f32;
        let taps = self.half * 2;
        let rows = self.table.get(phase * taps..(phase + 2) * taps).unwrap_or_default();
        let (low, high) = rows.split_at(rows.len() / 2);
        let mut sum = [0.0; 2];
        for (i, (a, b)) in low.iter().zip(high).enumerate() {
            let weight = a + (b - a) * blend;
            let [left, right] = frame(i);
            sum[0] += left * weight;
            sum[1] += right * weight;
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far below the tone everything else is, in dB, after moving `from` Hz to `to` Hz.
    fn noise(tone: f64, from: f64, to: f64) -> f64 {
        let step = from / to;
        let sinc = Sinc::new(step);
        let wave = |i: f64| (2.0 * PI * tone * i / from).sin();
        let (mut wrong, mut right) = (0.0, 0.0);
        for n in 0..4000 {
            let at = 500.0 + n as f64 * step;
            let first = at as usize - (sinc.half() - 1);
            let [got, _] = sinc.read(at.fract(), |k| [wave((first + k) as f64) as f32; 2]);
            wrong += (got as f64 - wave(at)).powi(2);
            right += wave(at).powi(2);
        }
        10.0 * (wrong / right).log10()
    }

    #[test]
    fn changes_the_rate_without_audible_noise() {
        for (from, to) in [(44_100.0, 48_000.0), (48_000.0, 44_100.0), (48_000.0, 192_000.0), (96_000.0, 48_000.0), (22_050.0, 48_000.0)] {
            for tone in [60.0, 1000.0, 8000.0] {
                let noise = noise(tone, from, to);
                assert!(noise < -75.0, "{tone} Hz from {from} to {to}: {noise:.0} dB");
            }
        }
    }

    #[test]
    fn removes_what_the_slower_rate_cannot_hold() {
        let sinc = Sinc::new(2.0);
        let wave = |i: usize| [(2.0 * PI * 30_000.0 * i as f64 / 96_000.0).sin() as f32; 2];
        let loudest = (0..500).map(|n| sinc.read(0.0, |k| wave(n * 2 + k))[0].abs()).fold(0.0, f32::max);
        assert!(loudest < 0.001, "{loudest}");
    }
}
