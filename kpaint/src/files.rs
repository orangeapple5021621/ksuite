//! Pictures from files and into files. Windows reads and writes most kinds itself.

use crate::area::{rows, Area};
use crate::blend::{lay, light, split};
use crate::picture::{Picture, State};
use std::io::{Error, Result};
use std::path::Path;
use windows::core::{w, Interface, GUID, PCWSTR};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Variant::{VARIANT, VT_BOOL, VT_R4};

/// How files are called, and what each kind can hold.
pub const KINDS: [(&str, &str); 10] = [
    ("PNG", "*.png"),
    ("JPEG", "*.jpg;*.jpeg"),
    ("OpenRaster, keeps layers", "*.ora"),
    ("WebP", "*.webp"),
    ("BMP", "*.bmp"),
    ("GIF", "*.gif"),
    ("TIFF", "*.tif;*.tiff"),
    ("Icon", "*.ico"),
    ("TGA", "*.tga"),
    ("QOI", "*.qoi"),
];
pub const READABLE: &str = "*.png;*.jpg;*.jpeg;*.jfif;*.ora;*.pdn;*.psd;*.webp;*.bmp;*.dib;*.gif;*.tif;*.tiff;*.ico;*.cur;*.tga;*.qoi;*.heic;*.heif;*.avif;*.jxl;*.jxr;*.dds;*.dng;*.cr2;*.nef;*.arw";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Choices {
    /// Of a JPEG, up to 100.
    pub quality: u8,
    /// Of a GIF.
    pub colours: usize,
    pub dither: bool,
    /// Takes no place for transparency where a kind can do without.
    pub solid: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self { quality: 92, colours: 256, dither: true, solid: false }
    }
}

pub struct Found {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
    pub dpi: f32,
}

const MOST: usize = 65_536;

fn fit(w: usize, h: usize) -> Result<usize> {
    const MOST_PIXELS: usize = 600_000_000;
    let count = w.checked_mul(h).filter(|count| w > 0 && h > 0 && w <= MOST && h <= MOST && *count <= MOST_PIXELS);
    count.ok_or_else(|| Error::other("This picture is too large."))
}

pub fn kind(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn keeps_layers(path: &Path) -> bool {
    kind(path) == "ora"
}

pub fn can_write(path: &Path) -> bool {
    let kind = format!("*.{}", kind(path));
    KINDS.iter().any(|(_, ends)| ends.split(';').any(|end| end == kind))
}

enum Content {
    Layered(Picture),
    Flat(Found),
}

fn read(path: &Path) -> Result<Content> {
    let bytes = std::fs::read(path)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let broken = |what: &str| Error::other(format!("This {what} file is damaged or of a kind that is not known yet."));
    Ok(match &bytes[..] {
        [b'P', b'D', b'N', b'3', ..] => Content::Layered(crate::pdn::read(&bytes, &name).ok_or_else(|| broken("Paint.NET"))?),
        [b'8', b'B', b'P', b'S', ..] => Content::Layered(crate::psd::read(&bytes, &name).ok_or_else(|| broken("Photoshop"))?),
        [b'P', b'K', ..] => Content::Layered(crate::ora::read(&bytes, &name)?),
        _ if kind(path) == "tga" => Content::Flat(from_tga(&bytes).ok_or_else(|| broken("TGA"))?),
        _ => Content::Flat(decode(&bytes)?),
    })
}

pub fn open(path: &Path) -> Result<Picture> {
    let mut picture = match read(path)? {
        Content::Layered(picture) => picture,
        Content::Flat(found) => {
            let mut picture = Picture::from_pixels(found.w, found.h, &found.px, &path.file_name().unwrap_or_default().to_string_lossy());
            picture.dpi = found.dpi;
            picture
        }
    };
    picture.path = Some(path.into());
    Ok(picture)
}

/// Only what is seen of a file, without its layers.
pub fn look(path: &Path) -> Result<Found> {
    Ok(match read(path)? {
        Content::Layered(picture) => {
            let whole = picture.state.whole();
            Found { w: whole.w(), h: whole.h(), px: picture.state.merged(whole), dpi: picture.dpi }
        }
        Content::Flat(found) => found,
    })
}

/// Pixels from any kind of file that Windows knows, and a few more.
pub fn decode(bytes: &[u8]) -> Result<Found> {
    if bytes.starts_with(b"qoif") {
        return from_qoi(bytes).ok_or_else(|| Error::other("This QOI file is damaged."));
    }
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        if let Some(found) = from_webp(bytes) {
            return Ok(found);
        }
    }
    unsafe { by_windows(bytes) }.map_err(|_| Error::other("This is not a picture that can be opened."))
}

fn tools() -> windows::core::Result<IWICImagingFactory> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
    }
}

unsafe fn by_windows(bytes: &[u8]) -> windows::core::Result<Found> {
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

fn from_webp(bytes: &[u8]) -> Option<Found> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    let (w, h) = (w as usize, h as usize);
    fit(w, h).ok()?;
    let mut raw = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut raw).ok()?;
    let px = if decoder.has_alpha() {
        raw.chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect()
    } else {
        raw.chunks_exact(3).map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect()
    };
    Some(Found { w, h, px, dpi: 96.0 })
}

// ---- writing ----

fn is_solid(px: &[u32]) -> bool {
    px.iter().all(|p| p >> 24 == 255)
}

/// Three bytes for every pixel, on white.
fn on_white(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|p| lay(0xFFFF_FFFF, *p).to_le_bytes().into_iter().take(3)).collect()
}

fn full(px: &[u32]) -> Vec<u8> {
    px.iter().flat_map(|p| p.to_le_bytes()).collect()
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

unsafe fn encode(container: &GUID, raw: &Raw, dpi: f32, quality: Option<f32>) -> windows::core::Result<Vec<u8>> {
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

fn by_kind(container: &GUID, (w, h): (usize, usize), px: &[u32], dpi: f32, solid: bool, quality: Option<f32>) -> Result<Vec<u8>> {
    let solid = solid || is_solid(px);
    let bytes = if solid { on_white(px) } else { full(px) };
    let (kind, deep) = if solid { (GUID_WICPixelFormat24bppBGR, 24) } else { (GUID_WICPixelFormat32bppBGRA, 32) };
    unsafe { encode(container, &Raw { w, h, bytes: &bytes, kind, deep, colours: None }, dpi, quality) }.map_err(|e| Error::other(format!("This picture could not be written: {e}")))
}

pub fn png(w: usize, h: usize, px: &[u32], dpi: f32) -> Result<Vec<u8>> {
    by_kind(&GUID_ContainerFormatPng, (w, h), px, dpi, false, None)
}

/// The bytes of a file, for `area` of a picture.
pub fn bytes(kind: &str, state: &State, area: Area, choices: &Choices, dpi: f32) -> Result<Vec<u8>> {
    if kind == "ora" {
        return crate::ora::write(state, dpi);
    }
    flat_bytes(kind, (area.w(), area.h()), &state.merged(area), choices, dpi)
}

fn flat_bytes(kind: &str, size: (usize, usize), px: &[u32], choices: &Choices, dpi: f32) -> Result<Vec<u8>> {
    let too_large = |most: usize| size.0 > most || size.1 > most;
    match kind {
        "png" => by_kind(&GUID_ContainerFormatPng, size, px, dpi, choices.solid, None),
        "jpg" | "jpeg" if too_large(65_535) => Err(Error::other("A JPEG can be 65,535 pixels wide and high at most.")),
        "jpg" | "jpeg" => by_kind(&GUID_ContainerFormatJpeg, size, px, dpi, true, Some(choices.quality as f32 / 100.0)),
        "bmp" => by_kind(&GUID_ContainerFormatBmp, size, px, dpi, choices.solid, None),
        "tif" | "tiff" => by_kind(&GUID_ContainerFormatTiff, size, px, dpi, choices.solid, None),
        "gif" => to_gif(size, px, choices),
        "webp" if too_large(16_383) => Err(Error::other("A WebP can be 16,383 pixels wide and high at most.")),
        "webp" => to_webp(size, px),
        "ico" => to_icon(size, px),
        "tga" if too_large(65_535) => Err(Error::other("A TGA can be 65,535 pixels wide and high at most.")),
        "tga" => Ok(to_tga(size, px)),
        "qoi" => Ok(to_qoi(size, px)),
        _ => Err(Error::other("Pictures cannot be saved as this kind of file.")),
    }
}

pub fn save(path: &Path, state: &State, area: Area, choices: &Choices, dpi: f32) -> Result<()> {
    write_over(path, &bytes(&kind(path), state, area, choices, dpi)?)
}

/// Writes a picture without layers, in the kind that the name says.
pub fn keep(path: &Path, found: &Found) -> Result<()> {
    write_over(path, &flat_bytes(&kind(path), (found.w, found.h), &found.px, &Choices::default(), found.dpi)?)
}

/// Writes beside the old file first, so that a full disk never costs the picture.
fn write_over(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".new");
    let beside = path.with_file_name(name);
    let written = std::fs::write(&beside, bytes).and_then(|_| replace(&beside, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&beside);
    }
    written
}

fn replace(new: &Path, old: &Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::{ReplaceFileW, REPLACE_FILE_FLAGS};
    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (from, to) = (wide(new), wide(old));
    // Keeps what else Windows knows about the old file, such as who may open it.
    let kept = old.exists() && unsafe { ReplaceFileW(PCWSTR(to.as_ptr()), PCWSTR(from.as_ptr()), None, REPLACE_FILE_FLAGS(0), None, None) }.is_ok();
    if kept { Ok(()) } else { std::fs::rename(new, old) }
}

fn to_webp((w, h): (usize, usize), px: &[u32]) -> Result<Vec<u8>> {
    let solid = is_solid(px);
    let raw: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8].into_iter().take(if solid { 3 } else { 4 })).collect();
    let mut out = Vec::new();
    let kind = if solid { image_webp::ColorType::Rgb8 } else { image_webp::ColorType::Rgba8 };
    image_webp::WebPEncoder::new(&mut out).encode(&raw, w as u32, h as u32, kind).map_err(|e| Error::other(e.to_string()))?;
    Ok(out)
}

/// An icon with the usual sizes, as far as the picture is large enough for them.
fn to_icon((w, h): (usize, usize), px: &[u32]) -> Result<Vec<u8>> {
    const SIZES: [usize; 7] = [256, 128, 64, 48, 32, 24, 16];
    let side = w.max(h);
    let mut square = vec![0; side * side];
    let (left, top) = ((side - w) / 2, (side - h) / 2);
    px.chunks_exact(w).enumerate().for_each(|(y, row)| square[(top + y) * side + left..][..w].copy_from_slice(row));
    let sizes: Vec<usize> = SIZES.into_iter().filter(|size| *size <= side.max(16)).collect();
    let pictures = sizes.iter().map(|size| png(*size, *size, &crate::sizes::resize(&square, (side, side), (*size, *size), Default::default()), 96.0)).collect::<Result<Vec<_>>>()?;
    let mut out = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut at = 6 + 16 * sizes.len();
    for (size, picture) in sizes.iter().zip(&pictures) {
        out.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        out.extend((picture.len() as u32).to_le_bytes());
        out.extend((at as u32).to_le_bytes());
        at += picture.len();
    }
    pictures.iter().for_each(|picture| out.extend(picture));
    Ok(out)
}

fn to_tga((w, h): (usize, usize), px: &[u32]) -> Vec<u8> {
    let (w, h) = ((w as u16).to_le_bytes(), (h as u16).to_le_bytes());
    let mut out = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, w[0], w[1], h[0], h[1], 32, 0x28];
    out.extend(full(px));
    out
}

fn from_tga(bytes: &[u8]) -> Option<Found> {
    let head = bytes.get(..18)?;
    let word = |at: usize| u16::from_le_bytes([head[at], head[at + 1]]) as usize;
    let (kind, w, h, deep) = (head[2], word(12), word(14), head[16] as usize / 8);
    fit(w, h).ok()?;
    let map_deep = head[7] as usize / 8;
    let mut at = 18 + head[0] as usize;
    let map = bytes.get(at..at + if head[1] == 1 { word(5) * map_deep } else { 0 })?;
    at += map.len();
    let colour = |raw: &[u8]| match *raw {
        [y] => 0xFF00_0000 | y as u32 * 0x01_0101,
        [low, high] => {
            let p = u16::from_le_bytes([low, high]) as u32;
            let up = |c: u32| c << 3 | c >> 2;
            0xFF00_0000 | up(p >> 10 & 31) << 16 | up(p >> 5 & 31) << 8 | up(p & 31)
        }
        [b, g, r] => u32::from_be_bytes([255, r, g, b]),
        [b, g, r, a, ..] => u32::from_be_bytes([a, r, g, b]),
        [] => 0,
    };
    let one = |raw: &[u8]| match kind & 7 {
        1 => map.get((*raw.first()? as usize).checked_sub(word(3))? * map_deep..)?.get(..map_deep).map(colour),
        2 | 3 => Some(colour(raw)),
        _ => None,
    };
    if !(1..=4).contains(&deep) {
        return None;
    }
    let mut px = Vec::with_capacity(w * h);
    while px.len() < w * h {
        let (count, repeats) = if kind & 8 != 0 {
            let head = *bytes.get(at)?;
            at += 1;
            ((head & 127) as usize + 1, head > 127)
        } else {
            (w * h, false)
        };
        for i in 0..count {
            px.push(one(bytes.get(at..at + deep)?)?);
            if !repeats || i + 1 == count {
                at += deep;
            }
        }
    }
    px.truncate(w * h);
    if px.iter().all(|p| p >> 24 == 0) {
        px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
    }
    let from_right = head[17] & 0x10 != 0;
    if from_right {
        px = crate::sizes::flip(&px, (w, h), crate::sizes::Flip::Across);
    }
    let from_top = head[17] & 0x20 != 0;
    if !from_top {
        px = crate::sizes::flip(&px, (w, h), crate::sizes::Flip::Down);
    }
    Some(Found { w, h, px, dpi: 96.0 })
}

fn qoi_place(p: u32) -> usize {
    let [b, g, r, a] = split(p);
    (r * 3 + g * 5 + b * 7 + a * 11) as usize % 64
}

fn to_qoi((w, h): (usize, usize), px: &[u32]) -> Vec<u8> {
    let mut out = b"qoif".to_vec();
    out.extend((w as u32).to_be_bytes());
    out.extend((h as u32).to_be_bytes());
    out.extend([4, 0]);
    let (mut seen, mut last, mut run) = ([0u32; 64], 0xFF00_0000u32, 0u8);
    for p in px.iter().copied() {
        if p == last {
            run += 1;
            if run == 62 {
                out.push(0xC0 | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            out.push(0xC0 | (run - 1));
            run = 0;
        }
        let place = qoi_place(p);
        let ([b, g, r, a], [ob, og, or, oa]) = (p.to_le_bytes(), last.to_le_bytes());
        let way = |new: u8, old: u8| new.wrapping_sub(old) as i8;
        let (dr, dg, db) = (way(r, or), way(g, og), way(b, ob));
        let (rg, bg) = (dr.wrapping_sub(dg), db.wrapping_sub(dg));
        if seen[place] == p {
            out.push(place as u8);
        } else if a != oa {
            out.extend([0xFF, r, g, b, a]);
        } else if [dr, dg, db].iter().all(|d| (-2..2).contains(d)) {
            out.push(0x40 | ((dr + 2) as u8) << 4 | ((dg + 2) as u8) << 2 | (db + 2) as u8);
        } else if (-32..32).contains(&dg) && (-8..8).contains(&rg) && (-8..8).contains(&bg) {
            out.extend([0x80 | (dg + 32) as u8, ((rg + 8) as u8) << 4 | (bg + 8) as u8]);
        } else {
            out.extend([0xFE, r, g, b]);
        }
        (seen[place], last) = (p, p);
    }
    if run > 0 {
        out.push(0xC0 | (run - 1));
    }
    out.extend([0, 0, 0, 0, 0, 0, 0, 1]);
    out
}

fn from_qoi(bytes: &[u8]) -> Option<Found> {
    let mut input = crate::pdn::Reader { rest: bytes.strip_prefix(b"qoif")? };
    let (w, h) = (input.big()? as usize, input.big()? as usize);
    input.take(2)?;
    let count = fit(w, h).ok()?;
    let (mut seen, mut p, mut px) = ([0u32; 64], 0xFF00_0000u32, Vec::with_capacity(count));
    while px.len() < count {
        let head = input.byte()?;
        let [b, g, r, a] = p.to_le_bytes();
        let less = |bits: u8, by: u8| (bits & 3).wrapping_sub(by);
        match head {
            0xFE | 0xFF => {
                let c = input.take(if head == 0xFF { 4 } else { 3 })?;
                p = u32::from_be_bytes([c.get(3).copied().unwrap_or(a), c[0], c[1], c[2]]);
            }
            0..0x40 => p = seen[head as usize],
            0x40..0x80 => p = u32::from_be_bytes([a, r.wrapping_add(less(head >> 4, 2)), g.wrapping_add(less(head >> 2, 2)), b.wrapping_add(less(head, 2))]),
            0x80..0xC0 => {
                let (next, dg) = (input.byte()?, (head & 63).wrapping_sub(32));
                let (dr, db) = (dg.wrapping_add((next >> 4).wrapping_sub(8)), dg.wrapping_add((next & 15).wrapping_sub(8)));
                p = u32::from_be_bytes([a, r.wrapping_add(dr), g.wrapping_add(dg), b.wrapping_add(db)]);
            }
            _ => px.extend(std::iter::repeat_n(p, (head & 63) as usize)),
        }
        seen[qoi_place(p)] = p;
        px.push(p);
    }
    px.truncate(count);
    Some(Found { w, h, px, dpi: 96.0 })
}

fn to_gif((w, h): (usize, usize), px: &[u32], choices: &Choices) -> Result<Vec<u8>> {
    let clear = px.iter().any(|p| p >> 24 < 128);
    let mut colours = palette(px, choices.colours.clamp(2, 256) - clear as usize);
    let places = reduce((w, h), px, &colours, choices.dither);
    let nothing = colours.len() as u8;
    if clear {
        colours.push(0);
    }
    let bytes: Vec<u8> = px.iter().zip(places).map(|(p, place)| if clear && p >> 24 < 128 { nothing } else { place }).collect();
    let raw = Raw { w, h, bytes: &bytes, kind: GUID_WICPixelFormat8bppIndexed, deep: 8, colours: Some(&colours) };
    unsafe { encode(&GUID_ContainerFormatGif, &raw, 96.0, None) }.map_err(|e| Error::other(format!("This picture could not be written: {e}")))
}

/// The colours that stand for all others: boxes of colours are halved until there are enough.
pub fn palette(px: &[u32], count: usize) -> Vec<u32> {
    let mut seen = std::collections::HashMap::new();
    let step = (px.len() / 400_000).max(1);
    px.iter().step_by(step).filter(|p| **p >> 24 >= 128).for_each(|p| *seen.entry(p & 0xFF_FFFF).or_insert(0u32) += 1);
    let mut boxes = vec![seen.into_iter().collect::<Vec<(u32, u32)>>()];
    let channel = |p: u32, at: usize| p >> (at * 8) & 255;
    let spread = |all: &[(u32, u32)]| {
        (0..3).map(|at| {
            let (least, most) = all.iter().fold((255, 0), |(least, most), (p, _)| (channel(*p, at).min(least), channel(*p, at).max(most)));
            (most.saturating_sub(least), at)
        }).max().unwrap_or_default()
    };
    while boxes.len() < count {
        let weight = |all: &Vec<(u32, u32)>| spread(all).0 as u64 * all.iter().map(|(_, count)| (*count as f64).sqrt() as u64 + 1).sum::<u64>();
        let Some((at, _)) = boxes.iter().enumerate().filter(|(_, all)| all.len() > 1).max_by_key(|(_, all)| weight(all)) else { break };
        let mut all = boxes.swap_remove(at);
        let (_, way) = spread(&all);
        all.sort_unstable_by_key(|(p, _)| (channel(*p, way), *p));
        let half: u64 = all.iter().map(|(_, count)| *count as u64).sum::<u64>() / 2;
        let mut sum = 0;
        let middle = all.iter().position(|(_, count)| {
            sum += *count as u64;
            sum > half
        });
        let rest = all.split_off(middle.unwrap_or(1).clamp(1, all.len() - 1));
        boxes.extend([all, rest]);
    }
    let average = |all: &Vec<(u32, u32)>| {
        let total: u64 = all.iter().map(|(_, count)| *count as u64).sum::<u64>().max(1);
        let one = |at| (all.iter().map(|(p, count)| channel(*p, at) as u64 * *count as u64).sum::<u64>() + total / 2) / total;
        0xFF00_0000 | (one(2) << 16 | one(1) << 8 | one(0)) as u32
    };
    let mut colours: Vec<u32> = boxes.iter().filter(|all| !all.is_empty()).map(average).collect();
    colours.sort_by(|a, b| light(*a).total_cmp(&light(*b)));
    if colours.is_empty() {
        colours.push(0xFF00_0000);
    }
    colours
}

/// The place in `colours` that comes closest, for every pixel. `dither` spreads what is lost to the pixels around.
pub fn reduce((w, _): (usize, usize), px: &[u32], colours: &[u32], dither: bool) -> Vec<u8> {
    let parts: Vec<[i32; 3]> = colours.iter().map(|p| [0, 1, 2].map(|at| (p >> (at * 8) & 255) as i32)).collect();
    let nearest = |c: [i32; 3]| {
        let way = |own: &[i32; 3]| 2 * (own[0] - c[0]).pow(2) + 4 * (own[1] - c[1]).pow(2) + 3 * (own[2] - c[2]).pow(2);
        parts.iter().enumerate().min_by_key(|(_, own)| way(own)).map_or(0, |(at, _)| at)
    };
    let mut out = vec![0; px.len()];
    if !dither {
        // The same colours come again and again.
        rows(&mut out, w, |y, row| {
            let mut last = (0, nearest([0; 3]));
            for (out, p) in row.iter_mut().zip(&px[y * w..]) {
                if last.0 != *p {
                    last = (*p, nearest([0, 1, 2].map(|at| (p >> (at * 8) & 255) as i32)));
                }
                *out = last.1 as u8;
            }
        });
        return out;
    }
    let mut known = std::collections::HashMap::new();
    let (mut below, mut here) = (vec![[0i32; 3]; w + 2], vec![[0i32; 3]; w + 2]);
    for (out, px) in out.chunks_mut(w).zip(px.chunks(w)) {
        std::mem::swap(&mut below, &mut here);
        below.fill([0; 3]);
        for (x, (out, p)) in out.iter_mut().zip(px).enumerate() {
            let c = [0, 1, 2].map(|at| ((p >> (at * 8) & 255) as i32 + here[x + 1][at] / 16).clamp(0, 255));
            let at = *known.entry(c).or_insert_with(|| nearest(c));
            *out = at as u8;
            for i in 0..3 {
                let lost = c[i] - parts[at][i];
                here[x + 2][i] += lost * 7;
                below[x][i] += lost * 3;
                below[x + 1][i] += lost * 5;
                below[x + 2][i] += lost;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(clear: bool) -> Picture {
        let (w, h) = (70, 50);
        let px: Vec<u32> = (0..w * h).map(|i| (if clear && i % w < 20 { 0 } else { 0xFF00_0000 }) | (i % w * 3) as u32 | ((i / w * 5) as u32) << 8 | 0x40_0000).collect();
        Picture::from_pixels(w, h, &px, "test")
    }

    #[test]
    fn every_kind_comes_back() {
        for clear in [false, true] {
            let picture = picture(clear);
            let px = picture.state.layer().plane.read(picture.whole());
            for kind in ["png", "bmp", "tif", "webp", "tga", "qoi", "jpg", "gif", "ico"] {
                let bytes = bytes(kind, &picture.state, picture.whole(), &Choices::default(), 120.0).unwrap();
                let found = if kind == "tga" { from_tga(&bytes).unwrap() } else { decode(&bytes).unwrap() };
                if kind == "ico" {
                    assert_eq!((found.w, found.h), (64, 64));
                    continue;
                }
                assert_eq!((found.w, found.h), (70, 50), "{kind}");
                let off = found.px.iter().zip(&px).map(|(a, b)| {
                    let b = if kind == "jpg" { lay(0xFFFF_FFFF, *b) } else { *b };
                    if b >> 24 == 0 { a >> 24 } else { split(*a).iter().zip(split(b)).map(|(a, b)| a.abs_diff(b)).max().unwrap() }
                });
                let (worst, sum) = off.fold((0, 0), |(worst, sum), off| (off.max(worst), sum + off));
                match kind {
                    "jpg" => assert!(sum / 3500 < 14, "{kind} {sum}"),
                    "gif" => assert!(sum / 3500 < 14, "{kind} {sum}"),
                    _ => assert_eq!(worst, 0, "{kind} clear {clear}"),
                }
                if ["png", "tif", "jpg"].contains(&kind) {
                    assert!((found.dpi - 120.0).abs() < 1.0, "{kind} {}", found.dpi);
                }
            }
        }
        assert!(decode(b"nothing").is_err() && decode(b"").is_err());
        assert!(from_tga(&[0; 18]).is_none() && from_qoi(b"qoif\0\0\0\x05\0\0\0\x05\x04\0").is_none());
    }

    #[test]
    fn saving_replaces_a_file_and_leaves_nothing_behind() {
        let folder = std::env::temp_dir().join(format!("kpaint-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("one.png");
        std::fs::write(&path, "old").unwrap();
        let picture = picture(true);
        save(&path, &picture.state, picture.whole(), &Choices::default(), 96.0).unwrap();
        let again = open(&path).unwrap();
        assert_eq!((again.state.w, again.name.as_str(), again.is_saved()), (70, "one.png", true));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
        assert!(save(&folder.join("one.xyz"), &picture.state, picture.whole(), &Choices::default(), 96.0).is_err());
        assert!(save(&folder.join("missing").join("one.png"), &picture.state, picture.whole(), &Choices::default(), 96.0).is_err());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn few_colours_are_chosen_well() {
        let px: Vec<u32> = (0..3000).map(|i| [0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF][i % 3]).collect();
        let colours = palette(&px, 16);
        assert_eq!(colours.len(), 3);
        let places = reduce((100, 30), &px, &colours, true);
        assert!(px.iter().zip(places).all(|(p, place)| colours[place as usize] == *p));
    }
}
