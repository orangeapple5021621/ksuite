//! Sound files turned into stereo at the suite's own rate, a little at a time.

use kmic::sinc::Sinc;
use kmic::{Frame, RATE};
use std::ffi::OsStr;
use std::fs::File;
use std::path::Path;
use std::sync::LazyLock;
use symphonia::core::codecs::audio::well_known::CODEC_ID_MP3;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use windows::core::HSTRING;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Files worth adding when a whole folder is dropped.
const ENDINGS: &str = "mp3 wav ogg oga opus flac m4a m4b aac wma aif aiff caf mka webm mp2 mp4";

pub fn is_sound(path: &Path) -> bool {
    let ending = path.extension().and_then(OsStr::to_str).unwrap_or_default().to_lowercase();
    ENDINGS.split(' ').any(|known| known == ending)
}

static CODECS: LazyLock<CodecRegistry> = LazyLock::new(|| {
    let mut codecs = CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder::<symphonia_opus::OpusDecoder>();
    codecs
});

pub struct Reader {
    source: Source,
    rate: u32,
    sinc: Option<Sinc>,
    /// Sound at the file's own rate that is not played yet.
    ahead: Vec<Frame>,
    at: f64,
    ended: bool,
}

enum Source {
    Own { format: Box<dyn FormatReader>, decoder: Box<dyn AudioDecoder>, track: u32, frames: Option<u64> },
    /// Windows' decoders, for the few kinds the others cannot read.
    Windows(IMFSourceReader),
}

impl Reader {
    pub fn open(path: &Path) -> Option<Self> {
        let source = Source::own(path).or_else(|| Source::windows(path))?;
        let mut reader = Self { source, rate: 0, sinc: None, ahead: Vec::new(), at: 0.0, ended: false };
        reader.pull();
        (reader.rate > 0).then_some(reader)
    }

    /// The next piece of sound, or None at the end.
    pub fn next(&mut self) -> Option<Vec<Frame>> {
        while !self.ended && self.ahead.len() < 2048 {
            self.pull();
        }
        let Some(sinc) = &self.sinc else {
            return (!self.ahead.is_empty()).then(|| std::mem::take(&mut self.ahead));
        };
        let (step, half) = (self.rate as f64 / RATE, sinc.half());
        if self.ended {
            // Silence after the last frame lets the filter finish.
            self.ahead.resize(self.ahead.len() + half, [0.0; 2]);
        }
        let mut out = Vec::with_capacity((self.ahead.len() as f64 / step) as usize + 1);
        while (self.at as usize) + half * 2 <= self.ahead.len() {
            let from = &self.ahead[self.at as usize..];
            out.push(sinc.read(self.at.fract(), |i| from[i]));
            self.at += step;
        }
        let used = (self.at as usize).min(self.ahead.len());
        self.ahead.drain(..used);
        self.at -= used as f64;
        if self.ended {
            self.ahead.clear();
        }
        (!out.is_empty()).then_some(out)
    }

    fn pull(&mut self) {
        let Some((rate, frames)) = self.source.read() else {
            self.ended = true;
            return;
        };
        if rate != self.rate && rate > 0 {
            self.rate = rate;
            self.sinc = (rate as f64 != RATE).then(|| Sinc::new(rate as f64 / RATE));
            // The filter looks at frames before the one it makes, and the first frame has none.
            let before = self.sinc.as_ref().map_or(0, |sinc| sinc.half() - 1);
            (self.ahead, self.at) = (vec![[0.0; 2]; before], 0.0);
        }
        self.ahead.extend(frames);
    }
}

/// How many seconds a file plays, or None if it cannot be read.
pub fn seconds(path: &Path) -> Option<f32> {
    let mut reader = Reader::open(path)?;
    if let Source::Own { frames: Some(frames), .. } = reader.source {
        return Some(frames as f32 / reader.rate as f32);
    }
    let mut frames = 0;
    while let Some(piece) = reader.next() {
        frames += piece.len();
    }
    Some(frames as f32 / RATE as f32)
}

impl Source {
    fn own(path: &Path) -> Option<Self> {
        let stream = MediaSourceStream::new(Box::new(File::open(path).ok()?), Default::default());
        let mut hint = Hint::new();
        if let Some(ending) = path.extension().and_then(OsStr::to_str) {
            hint.with_extension(ending);
        }
        let format = symphonia::default::get_probe().probe(&hint, stream, Default::default(), Default::default()).ok()?;
        let track = format.default_track(TrackType::Audio)?;
        let codec = track.codec_params.as_ref()?.audio()?;
        // Without these notes from the encoder an MP3's length is a guess, and cutting there loses the end of the song.
        let exact = codec.codec != CODEC_ID_MP3 || track.delay.is_some();
        let decoder = CODECS.make_audio_decoder(codec, &AudioDecoderOptions::default().gapless(exact)).ok()?;
        let frames = track.num_frames.filter(|frames| exact && *frames > 0);
        Some(Self::Own { track: track.id, frames, format, decoder })
    }

    fn windows(path: &Path) -> Option<Self> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            MFStartup(MF_VERSION, MFSTARTUP_LITE).ok()?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).ok()?;
            let kind = MFCreateMediaType().ok()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).ok()?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float).ok()?;
            let sound = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
            reader.SetStreamSelection(sound, true).ok()?;
            reader.SetCurrentMediaType(sound, None, &kind).ok()?;
            Some(Self::Windows(reader))
        }
    }

    /// Decodes the next packet. None means the file is over.
    fn read(&mut self) -> Option<(u32, Vec<Frame>)> {
        match self {
            Self::Own { format, decoder, track, .. } => loop {
                let packet = format.next_packet().ok()??;
                if packet.track_id != *track {
                    continue;
                }
                match decoder.decode(&packet) {
                    Ok(sound) => {
                        let mut samples: Vec<f32> = Vec::new();
                        sound.copy_to_vec_interleaved(&mut samples);
                        return Some((sound.spec().rate(), to_stereo(&samples, sound.num_planes())));
                    }
                    // One damaged packet is a click, not the end of the song.
                    Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
                    Err(_) => return None,
                }
            },
            Self::Windows(reader) => unsafe {
                let sound = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
                loop {
                    let (mut flags, mut sample) = (0, None);
                    reader.ReadSample(sound, 0, None, Some(&mut flags), None, Some(&mut sample)).ok()?;
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        return None;
                    }
                    let Some(sample) = sample else { continue };
                    let kind = reader.GetCurrentMediaType(sound).ok()?;
                    let rate = kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok()?;
                    let channels = kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok()?;
                    let buffer = sample.ConvertToContiguousBuffer().ok()?;
                    let (mut data, mut size) = (std::ptr::null_mut(), 0);
                    buffer.Lock(&mut data, None, Some(&mut size)).ok()?;
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), size as usize / 4);
                    let frames = to_stereo(samples, channels as usize);
                    let _ = buffer.Unlock();
                    return Some((rate, frames));
                }
            },
        }
    }
}

/// Folds any number of channels into left and right.
fn to_stereo(samples: &[f32], channels: usize) -> Vec<Frame> {
    match channels {
        0 => Vec::new(),
        1 => samples.iter().map(|v| [*v; 2]).collect(),
        2 => samples.chunks_exact(2).map(|v| [v[0], v[1]]).collect(),
        // Front left, front right, centre, bass, then pairs from the sides and the back.
        _ => samples
            .chunks_exact(channels)
            .map(|v| {
                let mut sides = [v[0], v[1]];
                for (i, sample) in v.iter().enumerate().skip(2).filter(|(i, _)| channels < 6 || *i != 3) {
                    if i == 2 {
                        sides.iter_mut().for_each(|side| *side += sample * 0.7);
                    } else {
                        sides[i % 2] += sample * 0.7;
                    }
                }
                sides.map(|side| side * 0.6)
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    /// A second and a half of 1 kHz, left louder than right, made by ffmpeg.
    fn sample(name: &str, extra: &[&str]) -> PathBuf {
        let path = std::env::temp_dir().join(format!("ksound-test-{name}"));
        let source = "aevalsrc=0.4*sin(2*PI*1000*t)|0.1*sin(2*PI*1000*t):s=44100:d=1.5";
        let made = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "lavfi", "-i", source]).args(extra).arg(&path).status();
        assert!(made.is_ok_and(|status| status.success()), "ffmpeg could not make {name}");
        path
    }

    fn all(reader: &mut Reader) -> Vec<Frame> {
        std::iter::from_fn(|| reader.next()).flatten().collect()
    }

    fn check(name: &str, extra: &[&str]) {
        let path = sample(name, extra);
        assert!(is_sound(&path));
        let mut reader = Reader::open(&path).unwrap_or_else(|| panic!("cannot read {name}"));
        let mut first = 0;
        for pass in 0..2 {
            let sound = all(&mut reader);
            let long = sound.len() as f32 / RATE as f32;
            assert!((long - 1.5).abs() < 0.08, "{name} pass {pass}: {long} seconds");
            let loud = |side: usize| sound[20_000..50_000].iter().map(|f| f[side].abs()).fold(0.0, f32::max);
            assert!((loud(0) - 0.4).abs() < 0.03 && (loud(1) - 0.1).abs() < 0.03, "{name}: {} and {}", loud(0), loud(1));
            // The tone must still be 1 kHz once the rate has changed.
            let turns = sound[20_000..68_000.min(sound.len())].windows(2).filter(|w| w[0][0] < 0.0 && w[1][0] >= 0.0).count();
            let expected = (68_000.min(sound.len()) - 20_000) / 48;
            assert!(turns.abs_diff(expected) <= 2, "{name}: {turns} turns, not {expected}");
            assert!(pass == 0 || sound.len().abs_diff(first) < 4000, "{name} plays differently the second time");
            first = sound.len();
            reader = Reader::open(&path).unwrap();
        }
        let long = seconds(&path).unwrap();
        assert!((long - 1.5).abs() < 0.08, "{name} says {long} seconds");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn plays_mp3() {
        check("a.mp3", &["-b:a", "192k"]);
        check("b.mp3", &["-q:a", "4", "-write_xing", "0"]);
    }

    #[test]
    fn plays_wav_and_flac() {
        check("a.wav", &[]);
        check("b.wav", &["-c:a", "pcm_s24le", "-ar", "96000"]);
        check("a.flac", &[]);
        check("a.aiff", &[]);
    }

    #[test]
    fn plays_aac() {
        check("a.m4a", &["-c:a", "aac", "-b:a", "192k"]);
        check("a.aac", &["-c:a", "aac", "-b:a", "192k"]);
    }

    #[test]
    fn plays_ogg() {
        check("a.ogg", &["-c:a", "libvorbis", "-q:a", "6"]);
    }

    #[test]
    fn plays_opus() {
        check("b.ogg", &["-c:a", "libopus", "-b:a", "160k", "-ar", "48000"]);
        check("a.opus", &["-c:a", "libopus", "-b:a", "160k", "-ar", "48000"]);
    }

    #[test]
    fn plays_wma() {
        check("a.wma", &["-c:a", "wmav2", "-b:a", "192k"]);
    }

    /// Downloads can be damaged. That may sound wrong but must never take the app down.
    #[test]
    fn survives_damaged_files() {
        let kinds: [(&str, &[&str]); 6] = [
            ("d.mp3", &[]),
            ("d.ogg", &["-c:a", "libvorbis"]),
            ("d.opus", &["-c:a", "libopus", "-ar", "48000"]),
            ("d.m4a", &["-c:a", "aac"]),
            ("d.flac", &[]),
            ("d.wav", &[]),
        ];
        std::thread::scope(|scope| {
            for (name, extra) in kinds {
                scope.spawn(move || {
                    let path = sample(name, extra);
                    let whole = std::fs::read(&path).unwrap();
                    let mut seed = 99u64;
                    for round in 0..60 {
                        let mut bytes = whole.clone();
                        for _ in 0..1 + round % 20 {
                            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                            let at = (seed >> 20) as usize % bytes.len();
                            bytes[at] = (seed >> 50) as u8;
                        }
                        if round % 5 == 0 {
                            bytes.truncate((seed >> 24) as usize % whole.len());
                        }
                        std::fs::write(&path, bytes).unwrap();
                        if let Some(mut reader) = Reader::open(&path) {
                            let frames: usize = std::iter::from_fn(|| reader.next()).take(2000).map(|piece| piece.len()).sum();
                            assert!(frames < 48_000 * 600, "{name} never ends");
                        }
                    }
                    let _ = std::fs::remove_file(path);
                });
            }
        });
    }

    #[test]
    fn refuses_what_is_no_sound() {
        let path = std::env::temp_dir().join("ksound-test-no.mp3");
        std::fs::write(&path, "this is only text ".repeat(500)).unwrap();
        assert!(Reader::open(&path).is_none() && seconds(&path).is_none());
        assert!(Reader::open(Path::new("Z:\\missing.mp3")).is_none());
        let _ = std::fs::remove_file(path);
    }
}
