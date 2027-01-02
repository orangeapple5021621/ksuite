//! Reads the pictures that come into a document.

use crate::model::INCH;
use windows::core::{Interface, Result};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, STREAM_SEEK_END, STREAM_SEEK_SET};

/// How large a picture is on paper, and the picture as PNG if `turns`.
pub fn look_at(bytes: &[u8], turns: bool) -> Option<(Option<Vec<u8>>, (i32, i32))> {
    unsafe { read(bytes, turns) }.ok()
}

unsafe fn read(bytes: &[u8], turns: bool) -> Result<(Option<Vec<u8>>, (i32, i32))> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let from = tools.CreateStream()?;
    from.InitializeFromMemory(bytes)?;
    let decoder = tools.CreateDecoderFromStream(&from, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
    let frame = decoder.GetFrame(0)?;
    let (mut w, mut h, mut across, mut down) = (0, 0, 0.0, 0.0);
    frame.GetSize(&mut w, &mut h)?;
    let _ = frame.GetResolution(&mut across, &mut down);
    let long = |pixels: u32, dots: f64| (pixels as f64 / if dots >= 30.0 { dots } else { 96.0 } * INCH as f64).round() as i32;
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
