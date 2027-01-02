//! Songs of every usual kind, unpacked here or by `ffmpeg`.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use super::ffmpeg::{self, Tool, Watch};
use super::sound::{Frame, RATE};
use symphonia::core::audio::{Channels, GenericAudioBufferRef, Position};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Time;

/// Something that is unpacked piece by piece.
pub trait Source: Send {
    fn rate(&self) -> u32;
    fn go(&mut self, to: Duration);
    /// Adds the next piece. False at the end.
    fn more(&mut self, out: &mut Vec<Frame>) -> bool;
    fn is_silent(&self) -> bool {
        false
    }
}

pub struct Song {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    rate: u32,
    pub length: Duration,
    /// What is still to be left out, as one can only go to places that lie some way apart.
    skip: usize,
}

pub fn opened(path: &Path) -> Option<Box<dyn FormatReader>> {
    let mut hint = Hint::new();
    path.extension().and_then(|kind| kind.to_str()).iter().for_each(|kind| _ = hint.with_extension(kind));
    let stream = MediaSourceStream::new(Box::new(File::open(path).ok()?), MediaSourceStreamOptions::default());
    symphonia::default::get_probe().probe(&hint, stream, FormatOptions::default(), MetadataOptions::default()).ok()
}

pub fn length_of(track: &Track) -> Option<Duration> {
    let long = track.time_base?.calc_duration(track.duration?)?;
    Some(Duration::from_secs_f64(long.as_secs_f64().max(0.0)))
}

impl Song {
    pub fn open(path: &Path) -> Option<Self> {
        let format = opened(path)?;
        let track = format.default_track(TrackType::Audio)?;
        let about = track.codec_params.as_ref()?.audio()?;
        let decoder = symphonia::default::get_codecs().make_audio_decoder(about, &AudioDecoderOptions::default()).ok()?;
        let (track, rate, length) = (track.id, about.sample_rate?, length_of(track).unwrap_or_default());
        Some(Self { format, decoder, track, rate, length, skip: 0 })
    }
}

/// How loud each speaker is for the left and the right ear.
fn shares(channels: &Channels) -> Vec<Frame> {
    const PART: f32 = std::f32::consts::FRAC_1_SQRT_2;
    let Channels::Positioned(places) = channels else {
        return match channels.count() {
            1 => vec![[1.0; 2]],
            count => (0..count).map(|at| if at % 2 == 0 { [1.0, 0.0] } else { [0.0, 1.0] }).collect(),
        };
    };
    let share = |place: Position| match place {
        _ if places.iter().count() == 1 => [1.0; 2],
        Position::FRONT_LEFT => [1.0, 0.0],
        Position::FRONT_RIGHT => [0.0, 1.0],
        Position::LFE1 | Position::LFE2 => [0.0; 2],
        Position::REAR_LEFT | Position::SIDE_LEFT | Position::FRONT_LEFT_CENTER | Position::FRONT_LEFT_WIDE => [PART, 0.0],
        Position::REAR_RIGHT | Position::SIDE_RIGHT | Position::FRONT_RIGHT_CENTER | Position::FRONT_RIGHT_WIDE => [0.0, PART],
        Position::FRONT_CENTER => [PART; 2],
        _ => [0.5; 2],
    };
    let all: Vec<Frame> = places.iter().map(share).collect();
    let most = [0, 1].map(|ear| all.iter().map(|share| share[ear]).sum::<f32>()).into_iter().fold(1.0, f32::max);
    all.into_iter().map(|share| share.map(|part| part / most)).collect()
}

/// For two ears, whatever it was made for.
fn mixed(sound: &GenericAudioBufferRef, out: &mut Vec<Frame>) {
    let shares = shares(sound.spec().channels());
    let mut all: Vec<f32> = Vec::new();
    sound.copy_to_vec_interleaved(&mut all);
    out.extend(all.chunks_exact(shares.len().max(1)).map(|moment| [0, 1].map(|ear| moment.iter().zip(&shares).map(|(sound, share)| sound * share[ear]).sum())));
}

impl Source for Song {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn go(&mut self, to: Duration) {
        let Some(time) = Time::try_from_nanos_u128(to.as_nanos()) else { return };
        let found = self.format.seek(SeekMode::Accurate, SeekTo::Time { time, track_id: Some(self.track) });
        self.decoder.reset();
        let base = self.format.tracks().iter().find(|track| track.id == self.track).and_then(|track| track.time_base);
        self.skip = found.ok().zip(base).map_or(0, |(found, base)| {
            let [wanted, here] = [found.required_ts, found.actual_ts].map(|at| base.calc_time_saturating(at).as_secs_f64());
            ((wanted - here).max(0.0) * self.rate as f64) as usize
        });
    }

    fn more(&mut self, out: &mut Vec<Frame>) -> bool {
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) | Err(_) => return false,
            };
            if packet.track_id != self.track {
                continue;
            }
            match self.decoder.decode(&packet) {
                Ok(sound) => {
                    let from = out.len();
                    mixed(&sound, out);
                    let left_out = self.skip.min(out.len() - from);
                    out.drain(from..from + left_out);
                    self.skip -= left_out;
                    return true;
                }
                // One bad piece is left out.
                Err(Error::DecodeError(_) | Error::IoError(_)) => {}
                Err(_) => return false,
            }
        }
    }
}

/// What `ffmpeg` unpacks.
pub struct Piped {
    path: PathBuf,
    sound: usize,
    watch: Watch,
    tool: Option<Tool>,
}

impl Piped {
    /// One of the sounds of a file, by its number. `watch` gets hold of every program that is started for it.
    pub fn new(path: &Path, sound: usize, watch: Watch) -> Self {
        let mut piped = Self { path: path.into(), sound, watch, tool: None };
        piped.go(Duration::ZERO);
        piped
    }
}

impl Source for Piped {
    fn rate(&self) -> u32 {
        RATE
    }

    fn go(&mut self, to: Duration) {
        self.tool = None;
        let Some(mut command) = ffmpeg::command("ffmpeg") else { return };
        command.arg("-nostdin");
        if !to.is_zero() {
            command.args(ffmpeg::start(to));
        }
        command.arg("-i").arg(&self.path).args(["-map", &format!("0:a:{}", self.sound)]);
        // If the sound begins later than the film, that stays so.
        command.args(["-af", "aresample=async=1:first_pts=0", "-ac", "2", "-ar", &RATE.to_string(), "-f", "f32le", "pipe:1"]);
        self.tool = Tool::start(command, &self.watch);
    }

    fn more(&mut self, out: &mut Vec<Frame>) -> bool {
        const FRAME: usize = size_of::<Frame>();
        let (mut room, mut filled) = ([0; 1024 * FRAME], 0);
        let Some(tool) = &mut self.tool else { return false };
        while filled < room.len() {
            match tool.read(&mut room[filled..]) {
                Ok(count @ 1..) => filled += count,
                _ => break,
            }
        }
        let ear = |bytes: &[u8]| f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        out.extend(room[..filled].chunks_exact(FRAME).map(|frame| [ear(frame), ear(&frame[4..])]));
        filled >= FRAME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tone that grows louder, as a file with plain samples.
    fn song(rate: u32, ears: u16, seconds: u32) -> Vec<u8> {
        let samples: Vec<u8> = (0..rate * seconds).flat_map(|i| {
            let loud = (i as f32 / (rate * seconds) as f32 * 30_000.0 * (i as f32 * 0.05).sin()) as i16;
            (0..ears).flat_map(move |_| loud.to_le_bytes())
        }).collect();
        let line = ears * 2;
        let head = [&b"RIFF"[..], &(samples.len() as u32 + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &ears.to_le_bytes(), &rate.to_le_bytes(), &(rate * line as u32).to_le_bytes(), &line.to_le_bytes(), &16u16.to_le_bytes(), b"data", &(samples.len() as u32).to_le_bytes()].concat();
        [head, samples].concat()
    }

    fn all(song: &mut Song) -> Vec<Frame> {
        let mut out = Vec::new();
        while song.more(&mut out) {}
        out
    }

    #[test]
    fn a_song_is_read_from_any_place() {
        let path = std::env::temp_dir().join(format!("kit song {}.wav", std::process::id()));
        for ears in [1, 2] {
            std::fs::write(&path, song(22_050, ears, 3)).unwrap();
            let mut song = Song::open(&path).unwrap();
            assert_eq!((song.rate(), song.length), (22_050, Duration::from_secs(3)));
            let whole = all(&mut song);
            assert_eq!(whole.len(), 66_150);
            song.go(Duration::from_millis(1500));
            let rest = all(&mut song);
            assert_eq!(rest.len(), 33_075);
            assert_eq!(rest[..100], whole[33_075..33_175]);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn many_speakers_become_two() {
        let around = Position::FRONT_LEFT | Position::FRONT_RIGHT | Position::FRONT_CENTER | Position::LFE1 | Position::SIDE_LEFT | Position::SIDE_RIGHT;
        let shares = shares(&Channels::Positioned(around));
        assert_eq!(shares.len(), 6);
        assert!((shares.iter().map(|share| share[0]).sum::<f32>() - 1.0).abs() < 1e-5);
        assert_eq!((shares[0][1], shares[1][0], shares[3]), (0.0, 0.0, [0.0; 2]));
        assert_eq!(super::shares(&Channels::Positioned(Position::FRONT_CENTER)), [[1.0; 2]]);
    }
}
