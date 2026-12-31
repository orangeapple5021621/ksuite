//! Scanned pages in files: made small for the screen, turned, and saved as pictures or as a PDF.

use crate::pdf::{self, Ink, Leaf};
use std::fs::File;
use std::io::{BufWriter, Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{Interface, Result as Done, HSTRING};
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HGLOBAL};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};

/// A page as it is kept until it is saved.
#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    pub file: PathBuf,
    pub dots: f32,
    /// Quarters to the right.
    pub turns: u32,
}

/// A picture for the screen.
#[derive(Clone, Default)]
pub struct Seen {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Kind {
    #[default]
    Pdf,
    Jpeg,
    Png,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Pdf, Kind::Jpeg, Kind::Png];

    pub fn ending(self) -> &'static str {
        ["pdf", "jpg", "png"][self as usize]
    }

    pub fn name(self) -> &'static str {
        ["PDF", "JPEG picture", "PNG picture"][self as usize]
    }

    pub fn of(file: &Path) -> Option<Self> {
        let ending = file.extension()?.to_string_lossy().to_lowercase();
        Self::ALL.into_iter().find(|kind| kind.ending() == ending || (*kind == Kind::Jpeg && ending == "jpeg"))
    }
}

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

fn leaf(page: &Page) -> Result<Leaf> {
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

/// Pictures get a file each, and the first one has the name that was asked for.
pub fn names(to: &Path, count: usize) -> Vec<PathBuf> {
    let (stem, ending) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().unwrap_or_default().to_string_lossy());
    let mut number = 1;
    (0..count).map(|i| {
        if i == 0 {
            return to.to_path_buf();
        }
        // The dialog only asked about the first one.
        loop {
            number += 1;
            let name = to.with_file_name(format!("{stem} {number}.{ending}"));
            if !name.exists() {
                return name;
            }
        }
    }).collect()
}

/// Writes all pages. What was there before stays until everything has worked.
pub fn save(pages: &[Page], to: &Path, kind: Kind) -> Result<()> {
    let beside = |file: &Path| file.with_file_name(format!("{}.part", file.file_name().unwrap_or_default().to_string_lossy()));
    let names = if kind == Kind::Pdf { vec![to.to_path_buf()] } else { names(to, pages.len()) };
    let write_all = || match kind {
        Kind::Pdf => pdf::write(BufWriter::new(File::create(beside(to))?), pages.len(), pages.iter().map(leaf)),
        _ => pages.iter().zip(&names).try_for_each(|(page, name)| {
            plainly(unsafe {
                tools().and_then(|tools| {
                    let source = turned(&tools, open(&tools, &page.file)?.cast()?, page.turns)?;
                    write(&tools, &source, page.dots, &file(&tools, &beside(name))?, kind)
                })
            })
        }),
    };
    let result = write_all().and_then(|()| names.iter().try_for_each(|name| std::fs::rename(beside(name), name)));
    if result.is_err() {
        names.iter().for_each(|name| _ = std::fs::remove_file(beside(name)));
    }
    result
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    /// The top left quarter is dark, the rest is light. As a scanner sends it, with so many bits for each dot.
    pub fn bmp(w: usize, h: usize, bits: usize) -> Vec<u8> {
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

    fn folder(name: &str) -> PathBuf {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let folder = std::env::temp_dir().join(format!("kpage {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn page(folder: &Path, bits: usize, turns: u32) -> Page {
        let (raw, file) = (folder.join(format!("{bits} {turns}.bmp")), folder.join(format!("{bits} {turns}.png")));
        std::fs::write(&raw, bmp(400, 600, bits)).unwrap();
        pack(&raw, &file, 100.0).unwrap();
        assert!(!raw.exists());
        Page { file, dots: 100.0, turns }
    }

    fn is_dark(seen: &Seen, x: f32, y: f32) -> bool {
        let p = seen.px[(seen.h as f32 * y) as usize * seen.w as usize + (seen.w as f32 * x) as usize];
        (p >> 8 & 255) < 128
    }

    #[test]
    fn pages_are_seen_the_way_they_are_turned() {
        let folder = folder("seen");
        for bits in [1, 8, 24] {
            for (turns, corner) in [(0, (0.2, 0.2)), (1, (0.8, 0.2)), (2, (0.8, 0.8)), (3, (0.2, 0.8))] {
                let page = page(&folder, bits, turns);
                let seen = see(&page.file, turns, (300, 300)).unwrap();
                assert_eq!((seen.w, seen.h), if turns % 2 == 0 { (200, 300) } else { (300, 200) });
                for (x, y) in [(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)] {
                    assert_eq!(is_dark(&seen, x, y), (x, y) == corner, "{bits} bits, {turns} turns, at {x} {y}");
                }
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pictures_keep_their_size_and_get_a_file_each() {
        let folder = folder("saved");
        let pages = [page(&folder, 24, 1), page(&folder, 1, 0), page(&folder, 8, 0)];
        for kind in [Kind::Jpeg, Kind::Png] {
            let to = folder.join(format!("Scan.{}", kind.ending()));
            std::fs::write(folder.join(format!("Scan 2.{}", kind.ending())), "mine").unwrap();
            let names = names(&to, 3);
            save(&pages, &to, kind).unwrap();
            assert_eq!(names.iter().map(|name| name.file_stem().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["Scan", "Scan 3", "Scan 4"]);
            for (name, wanted) in names.iter().zip([(600, 400), (400, 600), (400, 600)]) {
                unsafe {
                    let frame = open(&tools().unwrap(), name).unwrap();
                    let (mut across, mut down) = (0.0, 0.0);
                    frame.GetResolution(&mut across, &mut down).unwrap();
                    assert_eq!((size(&frame.cast().unwrap()).unwrap(), across.round(), down.round()), (wanted, 100.0, 100.0));
                }
            }
        }
        assert!(std::fs::read_dir(&folder).unwrap().flatten().all(|entry| !entry.path().to_string_lossy().ends_with(".part")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Windows' own PDF reader looks at it in `pdf.ps1` of the checks. Here only the parts are counted.
    #[test]
    fn a_pdf_takes_every_kind_of_page() {
        let folder = folder("pdf");
        let pages = [page(&folder, 24, 0), page(&folder, 8, 1), page(&folder, 1, 0)];
        let to = std::env::var_os("KPAGE_KEEP").map_or(folder.join("all.pdf"), PathBuf::from);
        save(&pages, &to, Kind::Pdf).unwrap();
        let text: String = std::fs::read(&to).unwrap().iter().map(|byte| *byte as char).collect();
        assert_eq!((text.matches("/DCTDecode").count(), text.matches("/FlateDecode").count(), text.matches("/Type/Page/").count()), (2, 1, 3));
        assert!(text.contains("/MediaBox[0 0 288.00 432.00]") && text.contains("/MediaBox[0 0 432.00 288.00]"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn endings_say_the_kind() {
        assert_eq!(["a.pdf", "a.JPG", "a.jpeg", "a.png", "a.txt", "a"].map(|name| Kind::of(Path::new(name))), [Some(Kind::Pdf), Some(Kind::Jpeg), Some(Kind::Jpeg), Some(Kind::Png), None, None]);
    }
}
