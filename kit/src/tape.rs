//! Sound that is kept: heard from several places at once, put together, written into a file and read again.

use crate::sound::{default_id, join_audio, Frame, Listener, Speaker, RATE};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::core::Result;

#[cfg(windows)]
mod foundation;
#[cfg(windows)]
pub use foundation::*;

#[cfg(not(windows))]
pub use crate::linux::tape::*;

/// Places in a recording are counted in tenths of a microsecond.
pub const SECOND: i64 = 10_000_000;

/// A clock that stands still during pauses.
pub struct Clock {
    begin: Instant,
    away: Duration,
    since: Option<Instant>,
}

impl Clock {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self { begin: Instant::now(), away: Duration::ZERO, since: None }
    }

    pub fn at(&self, moment: Instant) -> Duration {
        self.since.map_or(moment, |since| since.min(moment)).saturating_duration_since(self.begin).saturating_sub(self.away)
    }

    pub fn is_paused(&self) -> bool {
        self.since.is_some()
    }

    pub fn pause(&mut self, on: bool) {
        match (on, self.since) {
            (true, None) => self.since = Some(Instant::now()),
            (false, Some(since)) => {
                self.away += since.elapsed();
                self.since = None;
            }
            _ => {}
        }
    }
}

/// Where sound comes from.
#[derive(Clone, PartialEq, Debug)]
pub enum Ear {
    /// All that other programs play.
    Computer,
    /// The one with this id, or the usual one.
    Microphone(Option<String>),
}

impl Ear {
    pub fn open(&self) -> Result<Listener> {
        match self {
            Self::Computer => Listener::others(),
            Self::Microphone(id) => {
                let wanted = id.as_deref().map(Listener::microphone);
                wanted.and_then(Result::ok).map_or_else(|| Listener::microphone(&default_id(true).unwrap_or_default()), Ok)
            }
        }
    }
}

/// Which source something was heard from, and when.
pub type Heard = (usize, Instant, Vec<Frame>);

/// Listens on a thread of its own until it is over, also once something was unplugged.
pub fn listen(source: usize, ear: Ear, is_over: impl Fn() -> bool + Send + 'static, send: Sender<Heard>) {
    std::thread::spawn(move || {
        join_audio();
        let mut listener = ear.open();
        while !is_over() {
            let heard = listener.as_ref().map(|listener| listener.hear(|frames| _ = send.send((source, Instant::now(), frames.to_vec()))));
            if !matches!(heard, Ok(Ok(()))) {
                std::thread::sleep(Duration::from_millis(500));
                listener = ear.open();
            }
        }
    });
}

/// Puts the sound of the computer and of the microphone together, at the moment each was heard.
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
        /// Sound arrives in uneven lumps, but follows on without a break. Only Windows leaves out what is silent.
        const SLACK: u64 = RATE as u64 / if cfg!(windows) { 15 } else { 5 };
        let guess = now.saturating_sub(frames.len() as u64);
        let end = self.ends[source];
        let start = end.filter(|end| end.abs_diff(guess) < SLACK).unwrap_or(guess);
        // A device that counts too fast is never heard twice at once.
        let heard = end.map_or(0, |end| end.saturating_sub(start)) as usize;
        self.ends[source] = end.max(Some(start + frames.len() as u64));
        for (i, frame) in frames.iter().enumerate().skip(heard).filter_map(|(i, frame)| Some(((start + i as u64).checked_sub(self.done)? as usize, frame))) {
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

/// Sixteen bits, as files have them. What is too loud bends instead of crackling.
pub fn bent(x: f32) -> i16 {
    let bent = if x.abs() <= 0.8 { x } else { x.signum() * (0.8 + 0.2 * ((x.abs() - 0.8) / 0.2).tanh()) };
    (bent * 32767.0) as i16
}

pub fn small(frames: &[Frame]) -> Vec<u8> {
    frames.iter().flatten().flat_map(|x| bent(*x).to_le_bytes()).collect()
}

impl Played {
    /// Hands everything between two moments to `take`, until that returns false.
    pub fn between(&self, from: i64, to: i64, mut take: impl FnMut(&[Frame]) -> Result<bool>) -> Result<()> {
        /// Right after a jump the decoder lacks what came before, and is too loud for a moment.
        const EARLIER: i64 = SECOND / 10;
        let moments = |long: i64| (long.max(0) * RATE as i64 / SECOND) as usize;
        let mut left = moments(to - from);
        let mut part = self.go((from - EARLIER).max(0))?;
        while let Some((at, frames)) = part.take().filter(|_| left > 0) {
            let frames = &frames[moments(from - at).min(frames.len())..];
            let frames = &frames[..frames.len().min(left)];
            left -= frames.len();
            if !frames.is_empty() && !take(frames)? {
                break;
            }
            part = self.next()?;
        }
        Ok(())
    }
}

/// Plays what lies between two moments, until `on` is taken back. `heard` is told how far it is.
pub fn play(path: &Path, from: i64, to: i64, on: &AtomicBool, mut heard: impl FnMut(i64)) -> Result<()> {
    with_media(|| {
        let played = Played::open(path)?;
        let speaker = Speaker::open(&default_id(false).unwrap_or_default())?;
        let (mut ready, mut at) = (VecDeque::new(), from);
        let mut fill = |frames: &[Frame]| {
            ready.extend(frames);
            while on.load(Relaxed) && ready.len() >= RATE as usize / 10 {
                speaker.play(|room| {
                    let count = room.len().min(ready.len());
                    room.fill([0.0; 2]);
                    room.iter_mut().zip(ready.drain(..count)).for_each(|(room, frame)| *room = frame);
                    at += count as i64 * SECOND / RATE as i64;
                })?;
                heard(at.min(to));
            }
            Ok(on.load(Relaxed))
        };
        played.between(from, to, &mut fill)?;
        // The last tenth, and silence behind it, so that all of it leaves the speaker.
        for _ in 0..4 {
            fill(&[[0.0; 2]; RATE as usize / 10])?;
        }
        Ok(())
    })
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
        // One that is far ahead of the clock has to wait for it.
        let mut mixer = Mixer::default();
        mixer.add(0, 20_000, &[[0.5; 2]; 20_000]);
        mixer.add(0, 10_000, &[[0.5; 2]; 1000]);
        mixer.add(0, 20_500, &[[0.5; 2]; 1000]);
        let all = mixer.take(21_000);
        assert!(all[..20_500].iter().all(|frame| *frame == [0.5; 2]));
    }

    #[test]
    fn loud_sound_stays_within_bounds() {
        let bytes = small(&[[0.5, -0.5], [3.0, -3.0]]);
        let values: Vec<i16> = bytes.chunks(2).map(|two| i16::from_le_bytes([two[0], two[1]])).collect();
        assert_eq!((values[0], values[1]), (16383, -16383));
        assert!(values[2] > 32_000 && values[3] < -32_000);
    }

    #[test]
    fn pauses_are_not_on_the_film() {
        let begin = Instant::now() - Duration::from_secs(10);
        let mut clock = Clock { begin, away: Duration::from_secs(2), since: Some(begin + Duration::from_secs(6)) };
        assert_eq!(clock.at(begin + Duration::from_secs(8)), Duration::from_secs(4));
        assert_eq!(clock.at(begin + Duration::from_secs(5)), Duration::from_secs(3));
        clock.pause(false);
        let now = clock.at(Instant::now()).as_secs_f32();
        assert!((now - 4.0).abs() < 0.1, "{now}");
    }

    #[test]
    fn what_is_written_is_read_again() {
        let path = std::env::temp_dir().join(format!("kit tape {}.{}", std::process::id(), ENDINGS[0]));
        with_media(|| {
            let mut tape = Tape::create(&path)?;
            let tone = |loud: f32| (0..RATE as usize / 10).map(|i| [loud * (i as f32 * 440.0 * std::f32::consts::TAU / RATE as f32).sin(); 2]).collect::<Vec<Frame>>();
            for i in 0..30 {
                tape.add(&tone(if i < 20 { 0.1 } else { 0.6 }))?;
            }
            assert_eq!(tape.frames(), RATE as u64 * 3);
            tape.finish()?;
            let played = Played::open(&path)?;
            assert!((played.long() - 3 * SECOND).abs() < SECOND / 10, "{}", played.long());
            for (from, to, wanted) in [(SECOND / 2, SECOND, 0.1), (2 * SECOND + SECOND / 5, 2 * SECOND + SECOND / 2, 0.6)] {
                let (mut count, mut loudest) = (0, 0f32);
                played.between(from, to, |frames| {
                    count += frames.len();
                    loudest = frames.iter().fold(loudest, |loudest, frame| loudest.max(frame[0].abs()));
                    Ok(true)
                })?;
                assert_eq!(count as i64, (to - from) * RATE as i64 / SECOND);
                assert!((loudest - wanted).abs() < 0.05, "{loudest}, not {wanted}");
            }
            Ok(())
        })
        .unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
