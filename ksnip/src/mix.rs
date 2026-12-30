//! Puts the sound of the computer and of the microphone together, at the moment each was heard.

use kit::sound::{Frame, RATE};
use std::collections::VecDeque;

#[derive(Default)]
pub struct Mixer {
    /// How many moments were handed out already.
    done: u64,
    ahead: VecDeque<Frame>,
    /// Where each source stopped.
    ends: [Option<u64>; 2],
}

impl Mixer {
    /// `frames` were heard up to `now`, counted in moments since the beginning.
    pub fn add(&mut self, source: usize, now: u64, frames: &[Frame]) {
        /// Sound arrives in uneven lumps, but follows on without a break.
        const SLACK: u64 = RATE as u64 / 15;
        let guess = now.saturating_sub(frames.len() as u64);
        let start = self.ends[source].filter(|end| end.abs_diff(guess) < SLACK).unwrap_or(guess);
        self.ends[source] = Some(start + frames.len() as u64);
        for (i, frame) in frames.iter().enumerate().filter_map(|(i, frame)| Some(((start + i as u64).checked_sub(self.done)? as usize, frame))) {
            if self.ahead.len() <= i {
                self.ahead.resize(i + 1, [0.0; 2]);
            }
            let sum = &mut self.ahead[i];
            *sum = [sum[0] + frame[0], sum[1] + frame[1]];
        }
    }

    /// All up to a moment, silent where nothing was heard.
    pub fn take(&mut self, until: u64) -> Vec<Frame> {
        let count = until.saturating_sub(self.done) as usize;
        self.done += count as u64;
        let heard = count.min(self.ahead.len());
        let mut frames: Vec<Frame> = self.ahead.drain(..heard).collect();
        frames.resize(count, [0.0; 2]);
        frames
    }
}

/// Sixteen bits for each side, as files have them. What is too loud bends instead of crackling.
pub fn small(frames: &[Frame]) -> Vec<u8> {
    let bend = |x: f32| if x.abs() <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((x.abs() - 0.8) / 0.2).tanh()) };
    frames.iter().flatten().flat_map(|x| ((bend(*x) * 32767.0) as i16).to_le_bytes()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_meet_at_the_right_moment() {
        let mut mixer = Mixer::default();
        mixer.add(0, 5000, &[[0.25; 2]; 1000]);
        // The next lump is a little late, and still follows on.
        mixer.add(0, 6700, &[[0.25; 2]; 1000]);
        mixer.add(1, 5500, &[[0.5; 2]; 500]);
        let all = mixer.take(20_000);
        assert_eq!((all.len(), all[3999], all[4000], all[4999], all[5000], all[5500], all[5999], all[6000]), (20_000, [0.0; 2], [0.25; 2], [0.25; 2], [0.75; 2], [0.25; 2], [0.25; 2], [0.0; 2]));
        // A long pause is one, and what comes too late is left out.
        mixer.add(0, 60_000, &[[0.1; 2]; 100]);
        mixer.add(1, 20_050, &[[0.3; 2]; 100]);
        let all = mixer.take(60_000);
        assert_eq!((all[0], all[49], all[50], all[39_899], all[39_900]), ([0.3; 2], [0.3; 2], [0.0; 2], [0.0; 2], [0.1; 2]));
        assert!(mixer.take(10).is_empty());
    }

    #[test]
    fn loud_sound_stays_within_bounds() {
        let bytes = small(&[[0.5, -0.5], [3.0, -3.0]]);
        let values: Vec<i16> = bytes.chunks(2).map(|two| i16::from_le_bytes([two[0], two[1]])).collect();
        assert_eq!((values[0], values[1]), (16383, -16383));
        assert!(values[2] > 32_000 && values[3] < -32_000);
    }
}
