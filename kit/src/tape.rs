//! Sound that is kept: heard from several places at once, put together, written into a file and read again.

use crate::sound::{default_id, join_audio, Frame, Listener, Speaker, RATE};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// Media Foundation counts in tenths of a microsecond.
pub const SECOND: i64 = 10_000_000;
const SOUND: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// Runs `job` while this thread may read and write films and sound.
pub fn with_media<T>(job: impl FnOnce() -> Result<T>) -> Result<T> {
    unsafe {
        let is_ready = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let result = MFStartup(MF_VERSION, MFSTARTUP_LITE).and_then(|()| {
            let result = job();
            let _ = MFShutdown();
            result
        });
        if is_ready {
            CoUninitialize();
        }
        result
    }
}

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

/// Sound as an encoder takes it, or as it lies in an M4A or MP4.
pub fn sound_kind(kind: &GUID, bytes: u32) -> Result<IMFMediaType> {
    unsafe {
        let about = MFCreateMediaType()?;
        about.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        about.SetGUID(&MF_MT_SUBTYPE, kind)?;
        about.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        about.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
        about.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
        about.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
        if *kind == MFAudioFormat_PCM {
            about.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
        }
        Ok(about)
    }
}

/// Adds a stream of sound to a file. The number is what it is written to with.
pub fn add_sound(writer: &IMFSinkWriter) -> Result<u32> {
    /// The best that Windows' encoder makes: 86 MB an hour.
    const BYTES: u32 = 24_000;
    unsafe {
        let stream = writer.AddStream(&sound_kind(&MFAudioFormat_AAC, BYTES)?)?;
        writer.SetInputMediaType(stream, &sound_kind(&MFAudioFormat_PCM, RATE * 4)?, None)?;
        Ok(stream)
    }
}

/// Writes what is heard from a moment on.
pub fn write_sound(writer: &IMFSinkWriter, stream: u32, frames: &[Frame], at: i64) -> Result<()> {
    if frames.is_empty() {
        return Ok(());
    }
    unsafe {
        let sample = packed(&small(frames))?;
        sample.SetSampleTime(at)?;
        sample.SetSampleDuration(frames.len() as i64 * SECOND / RATE as i64)?;
        writer.WriteSample(stream, &sample)
    }
}

pub fn packed(bytes: &[u8]) -> Result<IMFSample> {
    unsafe {
        let buffer = MFCreateMemoryBuffer(bytes.len() as u32)?;
        let mut to = std::ptr::null_mut();
        buffer.Lock(&mut to, None, None)?;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        buffer.Unlock()?;
        buffer.SetCurrentLength(bytes.len() as u32)?;
        let sample = MFCreateSample()?;
        sample.AddBuffer(&buffer)?;
        Ok(sample)
    }
}

/// A file of sound that is being written, an M4A by its name.
pub struct Tape {
    writer: IMFSinkWriter,
    stream: u32,
    frames: u64,
}

impl Tape {
    pub fn create(path: &Path) -> Result<Self> {
        unsafe {
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, None)?;
            let stream = add_sound(&writer)?;
            writer.BeginWriting()?;
            Ok(Self { writer, stream, frames: 0 })
        }
    }

    pub fn add(&mut self, frames: &[Frame]) -> Result<()> {
        write_sound(&self.writer, self.stream, frames, self.frames as i64 * SECOND / RATE as i64)?;
        self.frames += frames.len() as u64;
        Ok(())
    }

    /// How many moments are on it.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}

/// The sound of a file, ready for a speaker.
pub struct Played(IMFSourceReader);

impl Played {
    pub fn open(path: &Path) -> Result<Self> {
        unsafe {
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(SOUND, true)?;
            let wanted = MFCreateMediaType()?;
            wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            wanted.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
            reader.SetCurrentMediaType(SOUND, None, &wanted)?;
            Ok(Self(reader))
        }
    }

    pub fn long(&self) -> i64 {
        let long = unsafe { self.0.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) };
        long.ok().and_then(|long| u64::try_from(&long).ok()).unwrap_or(0) as i64
    }

    /// Goes to a moment and hands over what is heard around it.
    pub fn go(&self, to: i64) -> Result<Option<(i64, Vec<Frame>)>> {
        unsafe { self.0.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(to))? };
        self.next()
    }

    /// What is heard next, and when.
    pub fn next(&self) -> Result<Option<(i64, Vec<Frame>)>> {
        loop {
            let (mut flags, mut at, mut sample) = (0, 0, None);
            unsafe {
                self.0.ReadSample(SOUND, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))?;
                let Some(sample) = sample else {
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        return Ok(None);
                    }
                    continue;
                };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let (mut first, mut long) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut first, None, Some(&mut long))?;
                let frames = std::slice::from_raw_parts(first.cast::<Frame>(), long as usize / size_of::<Frame>()).to_vec();
                buffer.Unlock()?;
                return Ok(Some((at, frames)));
            }
        }
    }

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
        let path = std::env::temp_dir().join(format!("kit tape {}.m4a", std::process::id()));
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
