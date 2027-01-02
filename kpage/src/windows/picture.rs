//! Pages as Windows' own picture parts read and write them.

use crate::pdf::{self, Ink, Leaf};
use crate::picture::{Kind, Page, Seen};
use std::io::{Error, Result};
use std::path::Path;
use windows::core::{Interface, Result as Done, HSTRING};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HGLOBAL};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};

unsafe fn tools() -> Done<IWICImagingFactory> {
    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
}

unsafe fn open(tools: &IWICImagingFactory, file: &Path) -> Done<IWICBitmapFrameDecode> {
    tools.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?.GetFrame(0)
}

unsafe fn size(source: &IWICBitmapSource) -> Done<(u32, u32)> {
    let (mut w, mut h) = (0, 0);
    source.GetSize(&mut w, &mut h)?;
    Ok((w, h))
}

unsafe fn converted(tools: &IWICImagingFactory, source: &IWICBitmapSource, to: &windows::core::GUID) -> Done<IWICBitmapSource> {
    if source.GetPixelFormat()? == *to {
        return Ok(source.clone());
    }
    let converter = tools.CreateFormatConverter()?;
    converter.Initialize(source, to, WICBitmapDitherTypeNone, None, 0.5, WICBitmapPaletteTypeCustom)?;
    converter.cast()
}

/// The fewest colours that show all there is.
unsafe fn plain(tools: &IWICImagingFactory, source: &IWICBitmapSource) -> Done<(IWICBitmapSource, windows::core::GUID)> {
    let now = source.GetPixelFormat()?;
    let to = match () {
        _ if now == GUID_WICPixelFormat1bppIndexed || now == GUID_WICPixelFormatBlackWhite => GUID_WICPixelFormatBlackWhite,
        _ if now == GUID_WICPixelFormat8bppIndexed || now == GUID_WICPixelFormat8bppGray => GUID_WICPixelFormat8bppGray,
        _ => GUID_WICPixelFormat24bppBGR,
    };
    Ok((converted(tools, source, &to)?, to))
}

unsafe fn turned(tools: &IWICImagingFactory, source: IWICBitmapSource, turns: u32) -> Done<IWICBitmapSource> {
    let way = match turns % 4 {
        1 => WICBitmapTransformRotate90,
        2 => WICBitmapTransformRotate180,
        3 => WICBitmapTransformRotate270,
        _ => return Ok(source),
    };
    // It jumps from row to row, which takes forever while it still has to unpack them.
    let whole = tools.CreateBitmapFromSource(&source, WICBitmapCacheOnLoad)?;
    let turner = tools.CreateBitmapFlipRotator()?;
    turner.Initialize(&whole, way)?;
    turner.cast()
}

unsafe fn write(tools: &IWICImagingFactory, source: &IWICBitmapSource, dots: f32, to: &IStream, kind: Kind) -> Done<()> {
    let (source, mut format) = plain(tools, source)?;
    let container = if kind == Kind::Jpeg { &GUID_ContainerFormatJpeg } else { &GUID_ContainerFormatPng };
    let encoder = tools.CreateEncoder(container, std::ptr::null())?;
    encoder.Initialize(to, WICBitmapEncoderNoCache)?;
    let mut frame = None;
    encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
    let frame = frame.ok_or_else(windows::core::Error::empty)?;
    frame.Initialize(None)?;
    let (w, h) = size(&source)?;
    frame.SetSize(w, h)?;
    frame.SetResolution(dots as f64, dots as f64)?;
    frame.SetPixelFormat(&mut format)?;
    // JPEG has no black and white, for one.
    frame.WriteSource(&converted(tools, &source, &format)?, std::ptr::null())?;
    frame.Commit()?;
    encoder.Commit()
}

unsafe fn file(tools: &IWICImagingFactory, to: &Path) -> Done<IStream> {
    let stream = tools.CreateStream()?;
    stream.InitializeFromFilename(&HSTRING::from(to), GENERIC_WRITE.0)?;
    stream.cast()
}

unsafe fn bytes_of(memory: &IStream) -> Done<Vec<u8>> {
    let mut about = STATSTG::default();
    memory.Stat(&mut about, STATFLAG_NONAME)?;
    memory.Seek(0, STREAM_SEEK_SET, None)?;
    let mut bytes = vec![0; about.cbSize as usize];
    memory.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, None).ok()?;
    Ok(bytes)
}

fn plainly<T>(result: Done<T>) -> Result<T> {
    result.map_err(|problem| Error::other(problem.message().trim_end_matches('.').to_string()))
}

/// Makes what came from the scanner smaller without losing anything.
pub fn pack(from: &Path, to: &Path, dots: f32) -> Result<()> {
    plainly(unsafe {
        tools().and_then(|tools| {
            let source = open(&tools, from)?.cast()?;
            write(&tools, &source, dots, &file(&tools, to)?, Kind::Png)
        })
    })?;
    std::fs::remove_file(from)
}

/// The page as large as fits, in the pixels of the screen.
pub fn see(page: &Path, turns: u32, room: (i32, i32)) -> Result<Seen> {
    plainly(unsafe {
        (|| {
            let tools = tools()?;
            let source: IWICBitmapSource = open(&tools, page)?.cast()?;
            let (w, h) = size(&source)?;
            let room = if turns % 2 == 1 { (room.1, room.0) } else { room };
            let by = (room.0.max(1) as f32 / w as f32).min(room.1.max(1) as f32 / h as f32);
            // Black and white has to become grey before it can become smaller.
            let source = converted(&tools, &source, &GUID_WICPixelFormat32bppBGRA)?;
            let scaler = tools.CreateBitmapScaler()?;
            scaler.Initialize(&source, ((w as f32 * by) as u32).max(1), ((h as f32 * by) as u32).max(1), WICBitmapInterpolationModeFant)?;
            let source = turned(&tools, scaler.cast()?, turns)?;
            let (w, h) = size(&source)?;
            let mut px = vec![0u32; w as usize * h as usize];
            source.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
            px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
            Ok(Seen { w: w as i32, h: h as i32, px })
        })()
    })
}

pub fn leaf(page: &Page) -> Result<Leaf> {
    plainly(unsafe {
        (|| {
            let tools = tools()?;
            let source = turned(&tools, open(&tools, &page.file)?.cast()?, page.turns)?;
            let (source, format) = plain(&tools, &source)?;
            let (w, h) = size(&source)?;
            let is_black = format == GUID_WICPixelFormatBlackWhite;
            let memory = CreateStreamOnHGlobal(HGLOBAL::default(), true)?;
            write(&tools, &source, page.dots, &memory, if is_black { Kind::Png } else { Kind::Jpeg })?;
            let bytes = bytes_of(&memory)?;
            let ink = match () {
                _ if is_black => Ink::Black(pdf::rows_of(&bytes)),
                _ if format == GUID_WICPixelFormat8bppGray => Ink::Grey(bytes),
                _ => Ink::Colour(bytes),
            };
            Ok(Leaf { w, h, dots: page.dots, ink })
        })()
    })
}

/// A page as one picture, turned as it was wanted.
pub fn write_page(page: &Page, to: &Path, kind: Kind) -> Result<()> {
    plainly(unsafe {
        tools().and_then(|tools| {
            let source = turned(&tools, open(&tools, &page.file)?.cast()?, page.turns)?;
            write(&tools, &source, page.dots, &file(&tools, to)?, kind)
        })
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The top left quarter is dark, the rest is light. As a scanner sends it, with so many bits for each dot.
    pub fn scanned(w: usize, h: usize, bits: usize) -> Vec<u8> {
        let row = (w * bits).div_ceil(32) * 4;
        let colours: Vec<u8> = match bits {
            24 => Vec::new(),
            _ => (0..1usize << bits).flat_map(|i| { let grey = (i * 255 / ((1 << bits) - 1)) as u8; [grey, grey, grey, 0] }).collect(),
        };
        let start = 54 + colours.len();
        let mut file = b"BM".to_vec();
        [(start + row * h) as u32, 0, start as u32, 40, w as u32, h as u32, 1 | (bits as u32) << 16, 0, 0, 0, 0, 0, 0].iter().for_each(|n| file.extend(n.to_le_bytes()));
        file.extend(colours);
        for y in (0..h).rev() {
            let mut line = vec![0u8; row];
            for x in 0..w {
                let is_dark = x < w / 2 && y < h / 2;
                match bits {
                    1 => line[x / 8] |= (!is_dark as u8) << (7 - x % 8),
                    8 => line[x] = if is_dark { 20 } else { 240 },
                    _ => line[x * 3..x * 3 + 3].copy_from_slice(if is_dark { &[20, 20, 200] } else { &[240, 240, 240] }),
                }
            }
            file.extend(line);
        }
        file
    }

    /// Its size, and how many dots an inch has.
    pub fn measured(picture: &Path) -> ((u32, u32), f64) {
        unsafe {
            let frame = open(&tools().unwrap(), picture).unwrap();
            let (mut across, mut down) = (0.0, 0.0);
            frame.GetResolution(&mut across, &mut down).unwrap();
            assert_eq!(across, down);
            (size(&frame.cast().unwrap()).unwrap(), across.round())
        }
    }
}
