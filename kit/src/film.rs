//! Films: how they are written, and how the pictures of one or of a camera are read.

use windows::core::{Result, GUID};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

pub const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
pub const ENDS: u32 = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
pub const CHANGED: u32 = MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32;
/// No encoder for this kind of film takes more.
pub const WIDEST: u32 = 4096;
pub const TALLEST: u32 = 2304;


/// Even numbers that keep the shape and that an encoder takes.
pub fn film_size(w: u32, h: u32) -> (u32, u32) {
    let by = (WIDEST as f32 / w as f32).min(TALLEST as f32 / h as f32).min(1.0);
    let even = |long: u32| ((long as f32 * by) as u32 / 2 * 2).max(64);
    (even(w), even(h))
}

/// Bits a second: enough for sharp text, and no more.
fn bits(w: u32, h: u32, speed: u32) -> u32 {
    ((w as u64 * h as u64 * (speed as u64 + 30) * 7 / 100) as u32).clamp(1_500_000, 45_000_000)
}

fn pair(a: u32, b: u32) -> u64 {
    (a as u64) << 32 | b as u64
}

/// Pictures of a kind, size and speed, in the usual shape of pixels.
pub unsafe fn film_kind(kind: &GUID, (w, h): (u32, u32), speed: u32) -> Result<IMFMediaType> {
    let about = MFCreateMediaType()?;
    about.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    about.SetGUID(&MF_MT_SUBTYPE, kind)?;
    about.SetUINT64(&MF_MT_FRAME_SIZE, pair(w, h))?;
    about.SetUINT64(&MF_MT_FRAME_RATE, pair(speed, 1))?;
    about.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
    about.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    Ok(about)
}

/// How the pictures lie in the finished film.
pub unsafe fn pressed_kind(size: (u32, u32), speed: u32) -> Result<IMFMediaType> {
    let about = film_kind(&MFVideoFormat_H264, size, speed)?;
    about.SetUINT32(&MF_MT_AVG_BITRATE, bits(size.0, size.1, speed))?;
    about.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
    usual_colours(&about)?;
    Ok(about)
}

/// Says that colours are written like those of every other film today.
pub unsafe fn usual_colours(about: &IMFMediaType) -> Result<()> {
    about.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
    about.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
    about.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
    about.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
}

pub unsafe fn attributes(count: u32) -> Result<IMFAttributes> {
    let mut made = None;
    MFCreateAttributes(&mut made, count)?;
    made.ok_or_else(|| E_FAIL.into())
}

/// How pictures lie in memory. They are stored in whole squares, of which not all belongs to the picture.
#[derive(Clone, Copy)]
pub struct Lie {
    pub size: (i32, i32),
    /// Lines there are, and how far apart; below nought if the last one comes first.
    pub rows: i32,
    pub pitch: i32,
}

impl Lie {
    /// `bytes` is how many a pixel takes in a line.
    pub fn of(reader: &IMFSourceReader, bytes: i32) -> Result<Self> {
        unsafe {
            let about = reader.GetCurrentMediaType(VIDEO)?;
            let pair = about.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let (w, h) = ((pair >> 32) as i32, pair as u32 as i32);
            let mut seen = MFVideoArea::default();
            let room = std::slice::from_raw_parts_mut((&raw mut seen).cast::<u8>(), size_of::<MFVideoArea>());
            let is_told = about.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, room, None).is_ok() && (1..=w).contains(&seen.Area.cx) && (1..=h).contains(&seen.Area.cy);
            let size = if is_told { (seen.Area.cx, seen.Area.cy) } else { (w, h) };
            Ok(Self { size, rows: h, pitch: about.GetUINT32(&MF_MT_DEFAULT_STRIDE).map_or(w * bytes, |pitch| pitch as i32) })
        }
    }
}

/// Goes to a moment, in tenths of a microsecond.
pub fn go(reader: &IMFSourceReader, to: i64) -> Result<()> {
    unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(to)) }
}

pub enum Read {
    /// When it is seen, and whether pictures lie differently from this one on.
    Sample(i64, IMFSample, bool),
    Nothing,
    End,
}

/// The next sample of a stream.
pub fn read(reader: &IMFSourceReader, stream: u32) -> Result<Read> {
    let (mut flags, mut at, mut sample) = (0, 0, None);
    unsafe { reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut at), Some(&mut sample))? };
    Ok(match sample {
        Some(sample) => Read::Sample(at, sample, flags & CHANGED != 0),
        None if flags & ENDS != 0 => Read::End,
        None => Read::Nothing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_suit_the_encoder() {
        assert_eq!(film_size(1281, 721), (1280, 720));
        assert_eq!(film_size(5120, 1440), (4096, 1152));
        assert_eq!(film_size(3, 3), (64, 64));
        assert!(bits(2560, 1440, 60) < 30_000_000 && bits(200, 100, 30) == 1_500_000);
    }
}
