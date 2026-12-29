//! The sounds of the telephone, made from a few soft notes.

use kit::sound::{default_id, join_audio, Speaker, RATE};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;

/// When a note begins, in seconds, and how high it is.
type Note = (f32, f32);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tune {
    /// Somebody calls. Goes on until it is stopped.
    Ring,
    Come,
    Go,
}

impl Tune {
    fn notes(self) -> &'static [Note] {
        match self {
            Self::Ring => &[(0.0, 659.3), (0.16, 784.0), (0.32, 987.8), (0.64, 784.0), (0.8, 987.8)],
            Self::Come => &[(0.0, 587.3), (0.09, 880.0)],
            Self::Go => &[(0.0, 880.0), (0.09, 587.3)],
        }
    }

    fn seconds(self) -> f32 {
        if self == Self::Ring { 2.6 } else { 0.7 }
    }

    /// How the tune sounds `at` some second, from -1 to 1.
    fn at(self, at: f32) -> f32 {
        const LOUD: f32 = 0.11;
        let note = |(from, high): &Note| {
            let at = at - from;
            if at < 0.0 {
                return 0.0;
            }
            let turn = at * high * std::f32::consts::TAU;
            // Begins without a click, and fades like something that was struck.
            (at / 0.006).min(1.0) * (-at * 7.5).exp() * (turn.sin() + 0.22 * (turn * 2.0).sin())
        };
        LOUD * self.notes().iter().map(note).sum::<f32>()
    }
}

/// Rings as long as it exists.
pub struct Bell(Arc<AtomicBool>);

impl Bell {
    pub fn ring(speaker: String) -> Self {
        let is_over = Arc::new(AtomicBool::new(false));
        play(Tune::Ring, speaker, is_over.clone());
        Self(is_over)
    }
}

impl Drop for Bell {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

pub fn once(tune: Tune, speaker: String) {
    play(tune, speaker, Default::default());
}

/// Rehearsals are silent.
fn play(tune: Tune, speaker: String, is_over: Arc<AtomicBool>) {
    const LONGEST: f32 = 60.0;
    if crate::home::is_rehearsal() {
        return;
    }
    let work = move || {
        join_audio();
        let Some(speaker) = Speaker::open(&speaker).ok().or_else(|| Speaker::open(&default_id(false)?).ok()) else { return };
        let (mut count, end) = (0u32, if tune == Tune::Ring { LONGEST } else { tune.seconds() });
        while !is_over.load(Relaxed) && (count as f32) < end * RATE as f32 {
            let played = speaker.play(|mix| {
                for frame in mix {
                    *frame = [tune.at(count as f32 / RATE as f32 % tune.seconds()); 2];
                    count += 1;
                }
            });
            if played.is_err() {
                return;
            }
        }
    };
    let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(work);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunes_are_soft_and_end_without_a_click() {
        for tune in [Tune::Ring, Tune::Come, Tune::Go] {
            let sound: Vec<f32> = (0..(tune.seconds() * RATE as f32) as u32).map(|i| tune.at(i as f32 / RATE as f32)).collect();
            let loud = sound.iter().fold(0.0f32, |most, x| most.max(x.abs()));
            assert!((0.05..0.35).contains(&loud), "{tune:?} {loud}");
            assert!(sound[0].abs() < 0.001 && sound.last().unwrap().abs() < 0.005, "{tune:?} ends at {}", sound.last().unwrap());
            assert!(sound.windows(2).all(|two| (two[1] - two[0]).abs() < 0.06), "{tune:?} clicks");
        }
    }
}
