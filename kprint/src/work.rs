//! What is to be printed: pictures, one on each page, or a text.

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt16WithDefault, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

pub enum Work {
    /// Files, and which picture of each.
    Pictures(Vec<(PathBuf, u32)>),
    Text { lines: Vec<Vec<u16>>, font: String },
}

/// A picture, with the lines from the top to the bottom, on white.
pub struct Picture {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// How large it is on paper, in inches.
    pub inches: (f32, f32),
}

const PICTURES: [&str; 14] = ["png", "jpg", "jpeg", "jfif", "bmp", "dib", "gif", "tif", "tiff", "webp", "heic", "avif", "ico", "jxr"];

pub fn is_picture(file: &Path) -> bool {
    file.extension().is_some_and(|kind| PICTURES.iter().any(|known| kind.eq_ignore_ascii_case(known)))
}

impl Work {
    pub fn open(files: &[PathBuf], font: &str) -> Result<Self> {
        let pictures: Vec<&PathBuf> = files.iter().filter(|file| is_picture(file)).collect();
        if pictures.is_empty() {
            let mut lines = Vec::new();
            for file in files {
                if !lines.is_empty() {
                    lines.push(vec![FEED]);
                }
                lines.extend(lines_of(&read(&std::fs::read(file)?)));
            }
            return Ok(Self::Text { lines, font: font.into() });
        }
        let mut all = Vec::new();
        for file in pictures {
            // Only these hold pages. What moves is printed as it begins.
            let is_book = file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("tif") || kind.eq_ignore_ascii_case("tiff"));
            let count = unsafe { decoder(file).and_then(|(_, decoder)| decoder.GetFrameCount()) }.map_err(|error| Error::other(error.message()))?;
            all.extend((0..if is_book { count } else { 1 }).map(|page| (file.clone(), page)));
        }
        Ok(Self::Pictures(all))
    }

    /// Most pictures are wide, and most texts are not.
    pub fn is_wide(&self) -> bool {
        match self {
            Self::Text { .. } => false,
            Self::Pictures(all) => all.first().and_then(|(file, page)| Picture::open(file, *page, 64).ok()).is_some_and(|picture| picture.inches.0 > picture.inches.1),
        }
    }
}

/// Begins a new page, wherever it stands.
pub const FEED: u16 = 12;

fn read(bytes: &[u8]) -> Vec<u16> {
    let pairs = |bytes: &[u8], how: fn([u8; 2]) -> u16| bytes.chunks_exact(2).map(|pair| how([pair[0], pair[1]])).collect();
    match bytes {
        [0xFF, 0xFE, rest @ ..] => pairs(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => pairs(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).encode_utf16().collect(),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.encode_utf16().collect(),
            Err(_) => unsafe {
                let mut units = vec![0; bytes.len() + 1];
                let length = MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units));
                units.truncate(length.max(0) as usize);
                units
            },
        },
    }
}

/// Without their ends, and with spaces up to the next eighth column for a tab.
fn lines_of(text: &[u16]) -> Vec<Vec<u16>> {
    let (mut lines, mut line) = (Vec::new(), Vec::new());
    let mut units = text.iter().copied().peekable();
    while let Some(unit) = units.next() {
        match unit {
            13 | 10 => {
                if unit == 13 && units.peek() == Some(&10) {
                    units.next();
                }
                lines.push(std::mem::take(&mut line));
            }
            FEED => {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                lines.push(vec![FEED]);
            }
            9 => line.resize((line.len() / 8 + 1) * 8, b' '.into()),
            _ => line.push(unit),
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

unsafe fn decoder(file: &Path) -> windows::core::Result<(IWICImagingFactory, IWICBitmapDecoder)> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let decoder = tools.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
    Ok((tools, decoder))
}

impl Picture {
    /// Not larger than `most` in either direction.
    pub fn open(file: &Path, page: u32, most: u32) -> windows::core::Result<Self> {
        unsafe {
            let (tools, decoder) = decoder(file)?;
            let frame = decoder.GetFrame(page)?;
            let (mut w, mut h) = (0, 0);
            frame.GetSize(&mut w, &mut h)?;
            let (mut across, mut down) = (0.0, 0.0);
            let _ = frame.GetResolution(&mut across, &mut down);
            let dots = |dots: f64| if dots >= 30.0 { dots as f32 } else { 96.0 };
            let mut inches = (w as f32 / dots(across), h as f32 / dots(down));
            let mut source: IWICBitmapSource = frame.cast()?;
            if w.max(h) > most {
                let by = most as f32 / w.max(h) as f32;
                let smaller = tools.CreateBitmapScaler()?;
                smaller.Initialize(&source, ((w as f32 * by) as u32).max(1), ((h as f32 * by) as u32).max(1), WICBitmapInterpolationModeFant)?;
                source = smaller.cast()?;
            }
            let plain = tools.CreateFormatConverter()?;
            plain.Initialize(&source, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            source = plain.cast()?;
            let held = held(&frame);
            source = upright(&tools, source, held)?;
            if held > 4 {
                inches = (inches.1, inches.0);
            }
            source.GetSize(&mut w, &mut h)?;
            let mut px = vec![0u32; w as usize * h as usize];
            source.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
            // White paper shows where a picture is clear.
            px.iter_mut().for_each(|p| *p = (*p & 0xFF_FFFF) + (255 - (*p >> 24)) * 0x01_0101);
            Ok(Self { w: w as i32, h: h as i32, px, inches })
        }
    }
}

/// Cameras write down how they were held, as a number from 1 to 8.
unsafe fn held(frame: &IWICBitmapFrameDecode) -> u16 {
    let Ok(notes) = frame.GetMetadataQueryReader() else { return 1 };
    let found = ["/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"].iter().find_map(|place| {
        let mut value = PROPVARIANT::default();
        notes.GetMetadataByName(&HSTRING::from(*place), &mut value).ok()?;
        Some(PropVariantToUInt16WithDefault(&value, 1))
    });
    found.unwrap_or(1)
}

unsafe fn upright(tools: &IWICImagingFactory, source: IWICBitmapSource, held: u16) -> windows::core::Result<IWICBitmapSource> {
    let turn = match held {
        2 => WICBitmapTransformFlipHorizontal.0,
        3 => WICBitmapTransformRotate180.0,
        4 => WICBitmapTransformFlipVertical.0,
        // The turn comes last.
        5 => WICBitmapTransformRotate90.0 | WICBitmapTransformFlipVertical.0,
        6 => WICBitmapTransformRotate90.0,
        7 => WICBitmapTransformRotate270.0 | WICBitmapTransformFlipVertical.0,
        8 => WICBitmapTransformRotate270.0,
        _ => return Ok(source),
    };
    let turner = tools.CreateBitmapFlipRotator()?;
    turner.Initialize(&source, WICBitmapTransformOptions(turn))?;
    turner.cast()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        lines_of(&read(text.as_bytes())).iter().map(|line| String::from_utf16_lossy(line)).collect()
    }

    #[test]
    fn texts_are_cut_into_lines() {
        assert_eq!(lines("one\r\ntwo\n\nfour\r"), ["one", "two", "", "four"]);
        assert_eq!(lines("a\tb\n\t\tc"), ["a       b", "                c"]);
        assert_eq!(lines("a\x0Cb"), ["a", "\x0C", "b"]);
        assert_eq!(lines(""), [""]);
    }

    #[test]
    fn pictures_stand_upright() {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        // How a camera keeps the picture `ab/cd/ef` in each of the ways to hold it.
        let kept: [(u16, u32, &[u8]); 8] = [(1, 2, b"abcdef"), (2, 2, b"badcfe"), (3, 2, b"fedcba"), (4, 2, b"efcdab"), (5, 3, b"acebdf"), (6, 3, b"bdface"), (7, 3, b"fdbeca"), (8, 3, b"ecafdb")];
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
            for (held, wide, letters) in kept {
                let bytes: Vec<u8> = letters.iter().flat_map(|letter| [*letter, 0, 0, 255]).collect();
                let stored = tools.CreateBitmapFromMemory(wide, 6 / wide, &GUID_WICPixelFormat32bppPBGRA, wide * 4, &bytes).unwrap();
                let turned = upright(&tools, stored.cast().unwrap(), held).unwrap();
                let mut seen = [0u8; 24];
                turned.CopyPixels(std::ptr::null(), 8, &mut seen).unwrap();
                assert_eq!(seen.iter().step_by(4).map(|letter| *letter as char).collect::<String>(), "abcdef", "held {held}");
            }
        }
    }

    #[test]
    fn every_way_of_writing_is_read() {
        let text: Vec<u16> = "Grüße".encode_utf16().collect();
        let small: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.iter().flat_map(|unit| unit.to_le_bytes())).collect();
        let big: Vec<u8> = [0xFE, 0xFF].into_iter().chain(text.iter().flat_map(|unit| unit.to_be_bytes())).collect();
        assert!([read(&small), read(&big), read("Grüße".as_bytes()), read("\u{FEFF}Grüße".as_bytes())].iter().all(|read| *read == text));
        assert_eq!(read(b"Gr\xFC").len(), 3);
    }
}
