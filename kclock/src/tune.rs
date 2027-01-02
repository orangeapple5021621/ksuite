//! What alarms sound like: short tunes, made of tones while they play.

use kit::sound::{self, Frame, Speaker, RATE};
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// A tone starts at a beat and has a pitch in half steps from A above middle C.
type Tone = (f32, i32);

struct Tune {
    beat: f32,
    /// How many beats until it starts over.
    beats: f32,
    /// How long a tone is heard, in seconds.
    rings: f32,
    /// How loud each multiple of the pitch is.
    colour: &'static [(f32, f32)],
    tones: &'static [Tone],
}

pub const NAMES: [&str; 6] = ["Bells", "Marimba", "Morning", "Harp", "Digital", "Urgent"];

const BELL: &[(f32, f32)] = &[(1.0, 0.6), (2.0, 0.22), (2.76, 0.2), (5.4, 0.08)];
const WOOD: &[(f32, f32)] = &[(1.0, 0.8), (3.9, 0.16), (9.2, 0.04)];
const SOFT: &[(f32, f32)] = &[(1.0, 0.75), (2.0, 0.18), (3.0, 0.07)];
const HARD: &[(f32, f32)] = &[(1.0, 0.55), (3.0, 0.2), (5.0, 0.1)];

const TUNES: [Tune; 6] = [
    Tune { beat: 0.42, beats: 8.0, rings: 1.6, colour: BELL, tones: &[(0.0, 7), (1.0, 3), (2.0, 5), (3.0, -2), (4.0, -2), (5.0, 5), (6.0, 7), (7.0, 3)] },
    Tune { beat: 0.17, beats: 16.0, rings: 0.4, colour: WOOD, tones: &[(0.0, 3), (1.0, 7), (2.0, 10), (3.0, 15), (5.0, 10), (6.0, 15), (8.0, 1), (9.0, 5), (10.0, 8), (11.0, 13), (13.0, 8), (14.0, 13)] },
    Tune { beat: 0.6, beats: 8.0, rings: 2.6, colour: SOFT, tones: &[(0.0, -9), (0.0, -2), (1.0, 3), (2.0, 7), (4.0, -11), (4.0, -4), (5.0, 1), (6.0, 5)] },
    Tune { beat: 0.14, beats: 20.0, rings: 1.2, colour: SOFT, tones: &[(0.0, -9), (1.0, -5), (2.0, -2), (3.0, 3), (4.0, 7), (5.0, 10), (6.0, 15), (10.0, 10), (11.0, 7), (12.0, 3)] },
    Tune { beat: 0.11, beats: 12.0, rings: 0.09, colour: HARD, tones: &[(0.0, 14), (1.0, 14), (2.0, 14), (3.0, 14)] },
    Tune { beat: 0.16, beats: 8.0, rings: 0.18, colour: HARD, tones: &[(0.0, 10), (1.0, 15), (2.0, 10), (3.0, 15), (4.0, 10), (5.0, 15)] },
];

/// One round of the tune. What still rings at its end goes on at its start, so rounds join without a break.
fn round(tune: &Tune) -> Vec<f32> {
    let rate = RATE as f32;
    let mut all = vec![0.0; (tune.beats * tune.beat * rate) as usize];
    for (beat, step) in tune.tones {
        let (from, pitch) = ((beat * tune.beat * rate) as usize, 440.0 * 2f32.powf(*step as f32 / 12.0));
        for i in 0..(tune.rings * rate) as usize {
            let at = i as f32 / rate;
            // Neither end may click.
            let shape = (at / 0.004).min(1.0) * (-4.0 * at / tune.rings).exp() * ((tune.rings - at) / 0.01).min(1.0);
            let tone: f32 = tune.colour.iter().map(|(times, loud)| (TAU * pitch * times * at).sin() * loud * (-at * (times - 1.0)).exp()).sum();
            let len = all.len();
            all[(from + i) % len] += tone * shape;
        }
    }
    let peak = all.iter().fold(0f32, |peak, value| peak.max(value.abs()));
    all.iter_mut().for_each(|value| *value *= 0.8 / peak);
    all
}

/// Plays until it is dropped.
pub struct Playing(Arc<AtomicBool>);

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// Over and over, from quiet to loud. With `once` it is a taste of it, at its full loudness.
pub fn play(which: usize, once: bool) -> Playing {
    let ends = Arc::new(AtomicBool::new(false));
    let is_over = ends.clone();
    std::thread::spawn(move || {
        sound::join_audio();
        let tune = round(&TUNES[which % TUNES.len()]);
        let mut at = 0;
        while !is_over.load(Relaxed) && !(once && at >= tune.len()) {
            // Without any speakers, or when they were unplugged, others may come.
            let speaker = sound::default_id(false).and_then(|id| Speaker::open(&id).ok());
            let Some(speaker) = speaker else {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            };
            while !is_over.load(Relaxed) && speaker.play(|room| fill(room, &tune, &mut at, once)).is_ok() && !(once && at >= tune.len()) {}
        }
    });
    Playing(ends)
}

fn fill(room: &mut [Frame], tune: &[f32], at: &mut usize, once: bool) {
    const SECONDS_TO_FULL: f32 = 20.0;
    for frame in room {
        let loud = if once { 0.7 } else { (0.2 + *at as f32 / RATE as f32 / SECONDS_TO_FULL).min(1.0) };
        let value = if once && *at >= tune.len() { 0.0 } else { tune[*at % tune.len()] };
        *frame = [value * loud; 2];
        *at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunes_join_and_are_heard() {
        assert_eq!(NAMES.len(), TUNES.len());
        for (tune, name) in TUNES.iter().zip(NAMES) {
            let round = round(tune);
            let loud = (round.iter().map(|value| value * value).sum::<f32>() / round.len() as f32).sqrt();
            assert!(loud > 0.03 && round.iter().all(|value| value.abs() <= 0.801), "{name} {loud}");
            // The step from the end to the start is no larger than those within.
            let steps = round.windows(2).map(|two| (two[1] - two[0]).abs()).fold(0f32, f32::max);
            assert!((round[0] - round[round.len() - 1]).abs() <= steps, "{name}");
        }
    }

    #[test]
    fn it_gets_louder() {
        let (tune, mut at) = (vec![1.0; 100], 0);
        let mut room = vec![[0.0; 2]; RATE as usize * 25];
        fill(&mut room, &tune, &mut at, false);
        assert!(room[0][0] < 0.25 && room[RATE as usize * 24][1] == 1.0);
    }

    /// Listens to what this program really plays. Only where nobody else is bothered by it.
    #[test]
    #[ignore]
    fn it_is_heard() {
        sound::join_audio();
        let playing = play(0, false);
        std::thread::sleep(Duration::from_millis(400));
        let listener = sound::Listener::open(std::process::id()).unwrap();
        let mut loudest = 0f32;
        for _ in 0..40 {
            listener.hear(|frames| loudest = frames.iter().fold(loudest, |loudest, frame| loudest.max(frame[0].abs()))).unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
        drop(playing);
        assert!(loudest > 0.05, "{loudest}");
    }
}
