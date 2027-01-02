//! Recordings as files, which Media Foundation writes and reads.

use super::{small, SECOND};
use crate::sound::{Frame, RATE};
use std::path::Path;
use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

/// What can be read. The first is what a tape is written as.
pub const ENDINGS: [&str; 7] = ["m4a", "mp3", "wav", "wma", "flac", "aac", "3gp"];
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

/// A file of sound that is being written.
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
}
