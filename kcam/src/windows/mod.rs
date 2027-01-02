//! Cameras and films as Windows has them.

mod reel;

use crate::eye::{best, Camera, Quality, Source};
use crate::frame::{Colours, Frame, Lie};
use kit::film::{attributes, go, read, Read, VIDEO};
use kit::tape::with_media;
pub use reel::Reel;
use std::time::{Duration, Instant};
use windows::core::{Error, Interface, Result, HSTRING, PWSTR};
use windows::Win32::Foundation::{E_ACCESSDENIED, E_FAIL};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;

/// Those that are plugged in.
pub fn cameras() -> Vec<Camera> {
    let text = |camera: &IMFActivate, key| unsafe {
        let (mut text, mut long) = (PWSTR::null(), 0);
        camera.GetAllocatedString(key, &mut text, &mut long).ok()?;
        let own = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        own
    };
    let all = with_media(|| Ok(plugged_in()?.iter().filter_map(|camera| Some(Camera { name: text(camera, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?, link: text(camera, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)? })).collect()));
    all.unwrap_or_default()
}

fn plugged_in() -> Result<Vec<IMFActivate>> {
    unsafe {
        let wanted = attributes(1)?;
        wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
        let (mut first, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&wanted, &mut first, &mut count)?;
        let all = (0..count as usize).filter_map(|i| (*first.add(i)).take()).collect();
        CoTaskMemFree(Some(first.cast()));
        Ok(all)
    }
}

/// Ends the camera's work, so that its light goes out at once.
struct Power(Option<IMFMediaSource>);

impl Drop for Power {
    fn drop(&mut self) {
        self.0.iter().for_each(|source| _ = unsafe { source.Shutdown() });
    }
}

fn open(source: &Source) -> Result<(IMFSourceReader, Power)> {
    unsafe {
        let ways = attributes(2)?;
        ways.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
        ways.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        match source {
            Source::Film(path) => Ok((MFCreateSourceReaderFromURL(&HSTRING::from(path.as_path()), &ways)?, Power(None))),
            Source::Camera(link) => {
                let wanted = attributes(2)?;
                wanted.SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID)?;
                wanted.SetString(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, &HSTRING::from(link))?;
                let source = MFCreateDeviceSource(&wanted)?;
                let power = Power(Some(source.clone()));
                Ok((MFCreateSourceReaderFromMediaSource(&source, &ways)?, power))
            }
        }
    }
}

/// All that a camera offers, the largest first. Each size only in its fastest way.
fn qualities(reader: &IMFSourceReader) -> Vec<(Quality, IMFMediaType)> {
    let about = |kind: &IMFMediaType| unsafe {
        let (size, speed) = (kind.GetUINT64(&MF_MT_FRAME_SIZE).ok()?, kind.GetUINT64(&MF_MT_FRAME_RATE).ok()?);
        let speed = (speed >> 32) as f32 / (speed as u32).max(1) as f32;
        Some(Quality { w: (size >> 32) as u32, h: size as u32, speed: speed.round() as u32 })
    };
    let kinds = (0..).map_while(|i| unsafe { reader.GetNativeMediaType(VIDEO, i).ok() });
    let mut all: Vec<(Quality, IMFMediaType)> = kinds.filter_map(|kind| Some((about(&kind)?, kind))).collect();
    // Of equals the first is taken, which is the one that the camera does best.
    all.sort_by_key(|(quality, _)| std::cmp::Reverse((quality.size(), quality.w, quality.speed)));
    all.dedup_by_key(|(quality, _)| (quality.w, quality.h));
    all
}

/// How pictures lie in memory, and what their numbers mean.
fn about(reader: &IMFSourceReader, tall: u32) -> Result<(Lie, Colours)> {
    let own = kit::film::Lie::of(reader, 1)?;
    let kind = unsafe { reader.GetCurrentMediaType(VIDEO)? };
    let told = |key| unsafe { kind.GetUINT32(key) }.unwrap_or(0) as i32;
    let is_wide = match told(&MF_MT_YUV_MATRIX) {
        matrix if matrix == MFVideoTransferMatrix_BT709.0 => true,
        matrix if matrix == MFVideoTransferMatrix_BT601.0 => false,
        _ => tall >= 720,
    };
    let colours = Colours { is_full: told(&MF_MT_VIDEO_NOMINAL_RANGE) == MFNominalRange_0_255.0, is_wide };
    Ok((Lie { size: own.size, rows: own.rows, pitch: own.pitch }, colours))
}

/// A camera that is on.
pub struct Lens {
    pub quality: Quality,
    pub all: Vec<Quality>,
    reader: IMFSourceReader,
    lie: Lie,
    colours: Colours,
    /// When a film that is looked at instead began.
    begin: Option<Instant>,
    is_film: bool,
    _power: Power,
}

pub type Shot = IMFSample;

impl Lens {
    pub fn open(source: &Source, wanted: Option<Quality>) -> Result<Self> {
        let (reader, power) = open(source)?;
        let kinds = qualities(&reader);
        let all: Vec<Quality> = kinds.iter().map(|(quality, _)| *quality).collect();
        let at = all.iter().position(|own| Some(*own) == wanted).or_else(|| best(&all)).ok_or(Error::from(E_FAIL))?;
        let quality = all[at];
        unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            reader.cast::<IMFSourceReaderEx>()?.SetNativeMediaType(VIDEO, &kinds[at].1)?;
            let plain = MFCreateMediaType()?;
            plain.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            plain.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
            reader.SetCurrentMediaType(VIDEO, None, &plain)?;
        }
        let (lie, colours) = about(&reader, quality.h)?;
        Ok(Self { quality, all, reader, lie, colours, begin: None, is_film: matches!(source, Source::Film(_)), _power: power })
    }

    /// Waits for the next picture. Nothing means that there is none yet.
    pub fn next(&mut self) -> Result<Option<Shot>> {
        let (at, sample) = match read(&self.reader, VIDEO)? {
            Read::Sample(at, sample, is_new) => {
                if is_new {
                    (self.lie, self.colours) = about(&self.reader, self.quality.h)?;
                }
                (at, sample)
            }
            Read::Nothing => return Ok(None),
            // A film starts over, and a camera does not end.
            Read::End if self.is_film => {
                go(&self.reader, 0)?;
                self.begin = None;
                return Ok(None);
            }
            Read::End => return Err(E_FAIL.into()),
        };
        if self.is_film {
            let at = Duration::from_nanos(at.max(0) as u64 * 100);
            let begin = *self.begin.get_or_insert_with(|| Instant::now() - at);
            std::thread::sleep((begin + at).saturating_duration_since(Instant::now()));
        }
        Ok(Some(sample))
    }

    pub fn show(&mut self, shot: &Shot, job: impl FnOnce(Frame)) -> Result<()> {
        unsafe {
            let buffer = shot.ConvertToContiguousBuffer()?;
            let (mut first, mut long) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut first, None, Some(&mut long))?;
            job(Frame { bytes: std::slice::from_raw_parts(first, long as usize), lie: self.lie, colours: self.colours });
            buffer.Unlock()
        }
    }
}

/// Why a camera does not start, and whether that can be changed in the settings.
pub fn reason(error: &Error) -> (String, bool) {
    match error.code() {
        E_ACCESSDENIED => ("Windows does not let programs use the camera".into(), true),
        MF_E_HW_MFT_FAILED_START_STREAMING | MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED => ("Another program is using the camera".into(), false),
        _ => (format!("The camera does not start: {}", error.message()), false),
    }
}

/// What to say about it.
pub fn words(error: &Error) -> String {
    error.message()
}

/// What is in the way of films.
pub fn lacks() -> Option<&'static str> {
    None
}
