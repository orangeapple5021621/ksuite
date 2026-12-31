//! Pictures in documents: rich text takes PNG and JPEG as they are, everything else is turned into PNG.

use crate::model::{kind_of, Kind, Picture, INCH};
use windows::core::{Interface, Result};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_END, STREAM_SEEK_SET};

/// A picture that can stand in a document, as large as it is `drawn`, or as large as it says itself.
pub fn ready(bytes: Vec<u8>, drawn: Option<(i32, i32)>) -> Option<Picture> {
    let drawn = drawn.filter(|(w, h)| *w > 0 && *h > 0);
    let kind = kind_of(&bytes);
    if let Some(kind @ (Kind::Emf | Kind::Wmf)) = kind {
        let (w, h) = drawn.unwrap_or((3 * INCH, 2 * INCH));
        return Some(Picture { kind, bytes, w, h });
    }
    if let (Some(kind), Some((w, h))) = (kind, drawn) {
        return Some(Picture { kind, bytes, w, h });
    }
    let (turned, own) = unsafe { look_at(&bytes, kind.is_none()) }.ok()?;
    let (w, h) = drawn.unwrap_or(own);
    Some(Picture { kind: kind.unwrap_or(Kind::Png), bytes: turned.unwrap_or(bytes), w, h })
}

/// Makes it no wider than the text.
pub fn within(picture: Picture, most: i32) -> Picture {
    if picture.w <= most {
        return picture;
    }
    let h = (picture.h as i64 * most as i64 / picture.w as i64).max(1) as i32;
    Picture { w: most, h, ..picture }
}

/// How large a picture is, and the picture as PNG if `turns`.
unsafe fn look_at(bytes: &[u8], turns: bool) -> Result<(Option<Vec<u8>>, (i32, i32))> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let from = tools.CreateStream()?;
    from.InitializeFromMemory(bytes)?;
    let decoder = tools.CreateDecoderFromStream(&from, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let (mut w, mut h, mut across, mut down) = (0, 0, 0.0, 0.0);
    frame.GetSize(&mut w, &mut h)?;
    let _ = frame.GetResolution(&mut across, &mut down);
    let long = |pixels: u32, dots: f64| (pixels as f64 / if dots >= 30.0 { dots } else { 96.0 } * INCH as f64).round().clamp(15.0, 31000.0) as i32;
    let size = (long(w, across), long(h, down));
    if !turns {
        return Ok((None, size));
    }
    let to = CreateStreamOnHGlobal(Default::default(), true)?;
    let encoder = tools.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
    encoder.Initialize(&to, WICBitmapEncoderNoCache)?;
    let mut sheet = None;
    encoder.CreateNewFrame(&mut sheet, &mut None)?;
    let sheet = sheet.ok_or(windows::core::Error::empty())?;
    sheet.Initialize(None)?;
    sheet.SetSize(w, h)?;
    let plain = tools.CreateFormatConverter()?;
    plain.Initialize(&frame, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
    let mut format = GUID_WICPixelFormat32bppBGRA;
    sheet.SetPixelFormat(&mut format)?;
    sheet.WriteSource(&plain.cast::<IWICBitmapSource>()?, std::ptr::null())?;
    sheet.Commit()?;
    encoder.Commit()?;
    let mut length = 0;
    to.Seek(0, STREAM_SEEK_END, Some(&mut length))?;
    to.Seek(0, STREAM_SEEK_SET, None)?;
    let mut out = vec![0; length as usize];
    to.Read(out.as_mut_ptr().cast(), length as u32, None).ok()?;
    Ok((Some(out), size))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A real picture, an inch wide.
    pub fn small() -> Picture {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        ready(bitmap(), Some((INCH, INCH / 2))).unwrap()
    }

    /// Two by two points in 24 bits.
    fn bitmap() -> Vec<u8> {
        let mut bytes = b"BM".to_vec();
        bytes.extend(70u32.to_le_bytes());
        bytes.extend([0; 4]);
        bytes.extend(54u32.to_le_bytes());
        bytes.extend([40u32, 2, 2].map(u32::to_le_bytes).concat());
        bytes.extend([1, 0, 24, 0]);
        bytes.extend([0u32, 16, 3780, 3780, 0, 0].map(u32::to_le_bytes).concat());
        bytes.extend([255, 0, 0, 0, 255, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0]);
        bytes
    }

    #[test]
    fn other_kinds_become_png() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        let picture = ready(bitmap(), None).unwrap();
        assert_eq!((picture.kind, picture.w, picture.h), (Kind::Png, 30, 30));
        assert_eq!(kind_of(&picture.bytes), Some(Kind::Png));
        let again = ready(picture.bytes.clone(), Some((1440, 720))).unwrap();
        assert_eq!((again.w, again.h, &again.bytes), (1440, 720, &picture.bytes));
        assert!(ready(b"no picture".to_vec(), None).is_none());
        assert_eq!(within(again, 720).h, 360);
    }
}
