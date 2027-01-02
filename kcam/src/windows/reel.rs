//! The file of a film, pressed by Windows.

use kit::film::{attributes, film_size, pressed_kind, VIDEO};
use kit::sound::Frame;
use kit::tape::{add_sound, write_sound, SECOND};
use std::path::Path;
use super::{Lens, Shot};
use windows::core::{Result, HSTRING};
use windows::Win32::Media::MediaFoundation::*;

pub struct Reel {
    writer: IMFSinkWriter,
    video: u32,
    sound: u32,
    long: i64,
}

impl Reel {
    pub fn begin(path: &Path, lens: &Lens, has_sound: bool) -> Result<Self> {
        let speed = lens.quality.speed.max(1);
        unsafe {
            let sent = lens.reader.GetCurrentMediaType(VIDEO)?;
            let ways = attributes(1)?;
            ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &ways)?;
            let video = writer.AddStream(&pressed_kind(film_size(lens.lie.size.0 as u32, lens.lie.size.1 as u32), speed)?)?;
            writer.SetInputMediaType(video, &sent, None)?;
            let sound = if has_sound { add_sound(&writer)? } else { 0 };
            writer.BeginWriting()?;
            Ok(Self { writer, video, sound, long: SECOND / speed as i64 })
        }
    }

    pub fn picture(&mut self, _: &mut Lens, shot: &Shot, at: i64) -> Result<()> {
        unsafe {
            shot.SetSampleTime(at)?;
            shot.SetSampleDuration(self.long)?;
            self.writer.WriteSample(self.video, shot)
        }
    }

    pub fn sound(&mut self, frames: &[Frame], at: i64) -> Result<()> {
        write_sound(&self.writer, self.sound, frames, at)
    }

    pub fn finish(self) -> Result<()> {
        unsafe { self.writer.Finalize() }
    }
}
