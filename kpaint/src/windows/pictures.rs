//! Windows reads and writes most kinds of pictures itself.

use crate::blend::lay;
use crate::files::{fit, full, Found, Kind};
use std::path::Path;
use windows::core::{w, Interface, Result, GUID, PCWSTR};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_R4};

pub fn read(bytes: &[u8]) -> Option<Found> {
    unsafe { found(bytes) }.ok()
}

fn tools() -> Result<IWICImagingFactory> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

unsafe fn found(bytes: &[u8]) -> Result<Found> {
    let tools = tools()?;
    let stream = tools.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let decoder = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
    // Icons have a picture for every size, of which the largest counts.
    let mut best = (0, decoder.GetFrame(0)?);
    for at in 0..decoder.GetFrameCount()? {
        let frame = decoder.GetFrame(at)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        if w * h > best.0 && (at == 0 || decoder.GetContainerFormat()? == GUID_ContainerFormatIco) {
            best = (w * h, frame);
        }
    }
    let frame = best.1;
    let (mut dpi, mut other) = (0.0, 0.0);
    let _ = frame.GetResolution(&mut dpi, &mut other);
    let mut source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &as_usual(&tools, &frame).unwrap_or(frame.cast()?))?;
    let turn = turn(&frame);
    if turn != WICBitmapTransformRotate0 {
        // Turning goes from column to column, and would unpack the whole file again for each of them.
        let unpacked = tools.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
        let turned = tools.CreateBitmapFlipRotator()?;
        turned.Initialize(&unpacked, turn)?;
        source = turned.cast()?;
    }
    let (mut w, mut h) = (0, 0);
    source.GetSize(&mut w, &mut h)?;
    let count = fit(w as usize, h as usize).map_err(|_| windows::core::Error::empty())?;
    let mut px = vec![0u32; count];
    let raw = std::slice::from_raw_parts_mut(px.as_mut_ptr() as *mut u8, count * 4);
    source.CopyPixels(std::ptr::null(), w * 4, raw)?;
    Ok(Found { w: w as usize, h: h as usize, px, dpi: if dpi > 1.0 { dpi as f32 } else { 96.0 } })
}

/// Cameras and other programs may have colours of their own, which are turned into the usual ones.
unsafe fn as_usual(tools: &IWICImagingFactory, frame: &IWICBitmapFrameDecode) -> Option<IWICBitmapSource> {
    let mut contexts = [Some(tools.CreateColorContext().ok()?)];
    let mut count = 0;
    frame.GetColorContexts(&mut contexts, &mut count).ok()?;
    let own = contexts[0].as_ref().filter(|own| count > 0 && own.GetType().is_ok_and(|kind| kind == WICColorContextProfile))?;
    let usual = tools.CreateColorContext().ok()?;
    const SRGB: u32 = 1;
    usual.InitializeFromExifColorSpace(SRGB).ok()?;
    let change = tools.CreateColorTransformer().ok()?;
    change.Initialize(frame, own, &usual, &GUID_WICPixelFormat32bppBGRA).ok()?;
    change.cast().ok()
}

/// How a camera was held is only noted in the file.
unsafe fn turn(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let noted = || {
        let mut note = PROPVARIANT::default();
        frame.GetMetadataQueryReader().ok()?.GetMetadataByName(w!("System.Photo.Orientation"), &mut note).ok()?;
        u32::try_from(&note).ok()
    };
    let mirrored = |turn: WICBitmapTransformOptions| WICBitmapTransformOptions(turn.0 | WICBitmapTransformFlipHorizontal.0);
    match noted() {
        Some(2) => mirrored(WICBitmapTransformRotate0),
        Some(3) => WICBitmapTransformRotate180,
        Some(4) => WICBitmapTransformFlipVertical,
        Some(5) => mirrored(WICBitmapTransformRotate90),
        Some(6) => WICBitmapTransformRotate90,
        Some(7) => mirrored(WICBitmapTransformRotate270),
        Some(8) => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

/// Three bytes for every pixel, on white.
fn on_white(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|p| lay(0xFFFF_FFFF, *p).to_le_bytes().into_iter().take(3)).collect()
}

struct Raw<'a> {
    w: usize,
    h: usize,
    bytes: &'a [u8],
    kind: GUID,
    /// Bits of a pixel.
    deep: usize,
    colours: Option<&'a [u32]>,
}

unsafe fn encode(container: &GUID, raw: &Raw, dpi: f32, quality: Option<f32>) -> Result<Vec<u8>> {
    let tools = tools()?;
    let memory = CreateStreamOnHGlobal(Default::default(), true)?;
    let encoder = tools.CreateEncoder(container, std::ptr::null())?;
    encoder.Initialize(&memory, WICBitmapEncoderNoCache)?;
    let (mut frame, mut options) = (None, None);
    encoder.CreateNewFrame(&mut frame, &mut options)?;
    let frame = frame.ok_or_else(windows::core::Error::empty)?;
    if let Some(options) = &options {
        let set = |name: PCWSTR, kind, value: VARIANT| {
            let name = PROPBAG2 { pstrName: windows::core::PWSTR(name.as_ptr() as *mut _), vt: kind, ..Default::default() };
            options.Write(1, &name, &value)
        };
        if let Some(quality) = quality {
            set(w!("ImageQuality"), VT_R4, quality.into())?;
        }
        // Only the newest kind of BMP knows transparency.
        if *container == GUID_ContainerFormatBmp && raw.deep == 32 {
            set(w!("EnableV5Header32bppBGRA"), VT_BOOL, true.into())?;
        }
    }
    frame.Initialize(options.as_ref())?;
    frame.SetSize(raw.w as u32, raw.h as u32)?;
    frame.SetResolution(dpi as f64, dpi as f64)?;
    let palette = match raw.colours {
        Some(colours) => {
            let palette = tools.CreatePalette()?;
            palette.InitializeCustom(colours)?;
            frame.SetPalette(&palette)?;
            Some(palette)
        }
        None => None,
    };
    let mut kind = raw.kind;
    frame.SetPixelFormat(&mut kind)?;
    let stride = raw.w * raw.deep / 8;
    let source = tools.CreateBitmapFromMemory(raw.w as u32, raw.h as u32, &raw.kind, stride as u32, raw.bytes)?;
    if let Some(palette) = &palette {
        source.SetPalette(palette)?;
    }
    frame.WriteSource(&source, std::ptr::null())?;
    frame.Commit()?;
    encoder.Commit()?;
    let mut about = STATSTG::default();
    memory.Stat(&mut about, STATFLAG_NONAME)?;
    memory.Seek(0, STREAM_SEEK_SET, None)?;
    let mut bytes = vec![0; about.cbSize as usize];
    memory.Read(bytes.as_mut_ptr() as *mut _, bytes.len() as u32, None).ok()?;
    Ok(bytes)
}

pub fn write(kind: Kind, (w, h): (usize, usize), px: &[u32], solid: bool, dpi: f32) -> Result<Vec<u8>> {
    let bytes = if solid { on_white(px) } else { full(px) };
    let (format, deep) = if solid { (GUID_WICPixelFormat24bppBGR, 24) } else { (GUID_WICPixelFormat32bppBGRA, 32) };
    let (container, quality) = match kind {
        Kind::Png => (GUID_ContainerFormatPng, None),
        Kind::Bmp => (GUID_ContainerFormatBmp, None),
        Kind::Tiff => (GUID_ContainerFormatTiff, None),
        Kind::Jpeg(quality) => (GUID_ContainerFormatJpeg, Some(quality as f32 / 100.0)),
    };
    unsafe { encode(&container, &Raw { w, h, bytes: &bytes, kind: format, deep, colours: None }, dpi, quality) }
}

/// A GIF of one picture. `places` says for each pixel which of the colours it has; the clear one has no alpha.
pub fn write_gif((w, h): (usize, usize), places: &[u8], colours: &[u32], _clear: Option<u8>) -> Result<Vec<u8>> {
    let raw = Raw { w, h, bytes: places, kind: GUID_WICPixelFormat8bppIndexed, deep: 8, colours: Some(colours) };
    unsafe { encode(&GUID_ContainerFormatGif, &raw, 96.0, None) }
}

pub fn replace(new: &Path, old: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (from, to) = (wide(new), wide(old));
    // Keeps what else Windows knows about the old file, such as who may open it.
    let kept = old.exists() && unsafe { ReplaceFileW(PCWSTR(to.as_ptr()), PCWSTR(from.as_ptr()), None, REPLACE_FILE_FLAGS(0), None, None) }.is_ok();
    if kept { Ok(()) } else { std::fs::rename(new, old) }
}
