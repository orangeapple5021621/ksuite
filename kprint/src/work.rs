//! What is to be printed: pictures, one on each page, a text, or sheets that another program has laid out.

use kit::paper::text_of;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Gdi::{DeleteEnhMetaFile, GetEnhMetaFileDescriptionW, GetEnhMetaFileHeader, GetEnhMetaFileW, ENHMETAHEADER, HENHMETAFILE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToUInt16WithDefault, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

pub enum Work {
    /// Files, and which picture of each.
    Pictures(Vec<(PathBuf, u32)>),
    Text { lines: Vec<Vec<u16>>, font: String },
    /// Drawings of whole sheets, as Write makes them.
    Sheets(Vec<PathBuf>),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Pictures,
    Text,
    Sheets,
}

pub fn kind_of(files: &[PathBuf]) -> Kind {
    match files.first() {
        Some(file) if is_sheet(file) => Kind::Sheets,
        _ if files.iter().any(|file| is_picture(file)) => Kind::Pictures,
        _ => Kind::Text,
    }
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

/// A drawing that Windows plays, let go of in the end.
pub struct Drawing(pub HENHMETAFILE);

impl Drawing {
    pub fn open(file: &Path) -> windows::core::Result<Self> {
        let drawing = unsafe { GetEnhMetaFileW(&HSTRING::from(file)) };
        if drawing.is_invalid() { Err(windows::core::Error::from_thread()) } else { Ok(Self(drawing)) }
    }

    /// How large the sheet is, in hundredths of a millimetre. Write says it behind its name, because a drawing only
    /// knows it roughly.
    pub fn size(&self) -> (i32, i32) {
        let mut words = [0u16; 128];
        let length = unsafe { GetEnhMetaFileDescriptionW(self.0, Some(&mut words)) } as usize;
        let words = String::from_utf16_lossy(&words[..length.min(128)]);
        let told = words.split('\0').nth(1).and_then(|size| size.split_once(' ')).and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
        if let Some(size) = told {
            return size;
        }
        let mut head = ENHMETAHEADER::default();
        unsafe { GetEnhMetaFileHeader(self.0, size_of::<ENHMETAHEADER>() as u32, Some(&mut head)) };
        (head.rclFrame.right - head.rclFrame.left, head.rclFrame.bottom - head.rclFrame.top)
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        let _ = unsafe { DeleteEnhMetaFile(Some(self.0)) };
    }
}

pub fn is_sheet(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("emf"))
}

impl Work {
    pub fn open(files: &[PathBuf], font: &str) -> Result<Self> {
        if kind_of(files) == Kind::Sheets {
            return Ok(Self::Sheets(files.to_vec()));
        }
        let pictures: Vec<&PathBuf> = files.iter().filter(|file| is_picture(file)).collect();
        if pictures.is_empty() {
            let mut lines = Vec::new();
            for file in files {
                if !lines.is_empty() {
                    lines.push(vec![FEED]);
                }
                lines.extend(lines_of(&units(&text_of(&std::fs::read(file)?))));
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

    /// The paper that sheets were laid out for, by Windows' number for it.
    pub fn paper(&self) -> Option<i16> {
        const KNOWN: [(i16, i32, i32); 4] = [(9, 21000, 29700), (1, 21590, 27940), (11, 14800, 21000), (5, 21590, 35560)];
        let Self::Sheets(all) = self else { return None };
        let (w, h) = Drawing::open(all.first()?).ok()?.size();
        KNOWN.iter().find(|(_, wide, high)| (w.min(h) - wide).abs() < 200 && (w.max(h) - high).abs() < 200).map(|(number, ..)| *number)
    }

    /// Most pictures are wide, and most texts are not.
    pub fn is_wide(&self) -> bool {
        match self {
            Self::Text { .. } => false,
            Self::Sheets(all) => all.first().and_then(|file| Drawing::open(file).ok()).is_some_and(|sheet| sheet.size().0 > sheet.size().1),
            Self::Pictures(all) => all.first().and_then(|(file, page)| Picture::open(file, *page, 64).ok()).is_some_and(|picture| picture.inches.0 > picture.inches.1),
        }
    }
}

/// Begins a new page, wherever it stands.
pub const FEED: u16 = 12;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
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
        lines_of(&units(text)).iter().map(|line| String::from_utf16_lossy(line)).collect()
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
}
