//! Pictures from the internet, made ready in exactly the size in which they are shown.

use crate::net::{ask, ask_into};
use crate::post::{Lane, Post, Told};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use windows::core::{w, Interface, Result, HSTRING};
use windows::Win32::Foundation::GENERIC_READ;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

/// Bytes of pictures that stay in memory.
const KEPT: usize = 20 << 20;
/// What a picture may weigh on its way here, and how many points it may have.
const HEAVIEST: usize = 24 << 20;
const MOST_POINTS: u64 = 80_000_000;

/// In real pixels.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct Want {
    /// Where it is, or the letters of an emoji.
    pub from: Arc<str>,
    pub w: u16,
    pub h: u16,
    /// Of the corners.
    pub round: u16,
    pub is_letter: bool,
    /// Shows all of it instead of cutting off what sticks out.
    pub is_whole: bool,
}

pub struct Picture {
    pub w: i32,
    pub px: Vec<u32>,
}

struct Known {
    /// Nothing until it is here, or if there is none.
    picture: Option<Picture>,
    /// How much of it can be seen, as it fades in.
    there: f32,
    used: u64,
}

/// What was already asked for, and what came.
pub struct Pictures {
    known: HashMap<Want, Known>,
    /// The newest wish comes first: it is the one that can be seen.
    wants: Arc<Mutex<Vec<Want>>>,
    lane: Lane,
    post: Post,
    bytes: usize,
    turn: u64,
}

impl Pictures {
    pub fn new(post: Post) -> Self {
        Self { known: HashMap::new(), wants: Default::default(), lane: Lane::new(3), post, bytes: 0, turn: 0 }
    }

    /// The picture, if it is there. If not, it is asked for and comes later.
    pub fn get(&mut self, want: &Want) -> Option<&Picture> {
        self.turn += 1;
        if let Some(known) = self.known.get_mut(want) {
            known.used = self.turn;
        } else {
            self.known.insert(want.clone(), Known { picture: None, there: 0.0, used: self.turn });
            self.wants.lock().unwrap().push(want.clone());
            let (wants, post) = (self.wants.clone(), self.post.clone());
            self.lane.add(move || {
                let Some(want) = wants.lock().unwrap().pop() else { return };
                let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
                let picture = make(&want).ok();
                post.tell(Told::Picture(want, picture));
            });
        }
        self.known.get(want).and_then(|known| known.picture.as_ref())
    }

    /// How much of a picture can be seen by now. Every question lets it grow.
    pub fn there(&mut self, want: &Want, dt: f32) -> f32 {
        let Some(known) = self.known.get_mut(want).filter(|known| known.picture.is_some()) else { return 0.0 };
        known.there = (known.there + dt * 6.0).min(1.0);
        known.there
    }

    pub fn put(&mut self, want: Want, picture: Option<Picture>) {
        let Some(known) = self.known.get_mut(&want) else { return };
        self.bytes += picture.as_ref().map_or(0, |picture| picture.px.len() * 4);
        known.picture = picture;
        while self.bytes > KEPT {
            let oldest = self.known.iter().filter(|(_, known)| known.picture.is_some()).min_by_key(|(_, known)| known.used).map(|(want, _)| want.clone());
            let Some(gone) = oldest.filter(|gone| *gone != want).and_then(|gone| self.known.remove(&gone)) else { return };
            self.bytes -= gone.picture.map_or(0, |picture| picture.px.len() * 4);
        }
    }

    /// Lets everything go that isn't needed while nobody looks.
    pub fn forget(&mut self) {
        self.known.retain(|_, known| known.picture.is_none());
        self.known.clear();
        self.bytes = 0;
    }

    #[cfg(test)]
    fn weight(&self) -> usize {
        self.bytes
    }
}

fn make(want: &Want) -> Result<Picture> {
    let (w, h) = (want.w.max(1) as u32, want.h.max(1) as u32);
    let mut px = if want.is_letter { letter(&want.from, w)? } else { picture(&load(&want.from)?, w, h, want.is_whole)? };
    if want.round > 0 {
        round(&mut px, w as i32, h as i32, want.round as f32);
    }
    Ok(Picture { w: w as i32, px })
}

fn load(address: &str) -> Result<Vec<u8>> {
    // A picture that is still here on this PC, on its way out.
    if let Some(path) = address.strip_prefix("file:") {
        return Ok(std::fs::read(path)?);
    }
    let answer = ask("GET", address, "", Vec::new(), HEAVIEST, &|_| ())?;
    if answer.status == 200 { Ok(answer.body) } else { Err(windows::Win32::Foundation::E_FAIL.into()) }
}

fn picture(file: &[u8], w: u32, h: u32, is_whole: bool) -> Result<Vec<u32>> {
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = tools.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        let frame = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut whole_w, mut whole_h) = (0, 0);
        frame.GetSize(&mut whole_w, &mut whole_h)?;
        if whole_w == 0 || whole_h == 0 || whole_w as u64 * whole_h as u64 > MOST_POINTS {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        }
        let (across, down) = (w as f32 / whole_w as f32, h as f32 / whole_h as f32);
        let grow = if is_whole { across.min(down) } else { across.max(down) };
        let size = |whole: u32, room: u32| ((whole as f32 * grow).round() as u32).max(if is_whole { 1 } else { room });
        let (wide, high) = (size(whole_w, w), size(whole_h, h));
        let shape = tools.CreateFormatConverter()?;
        shape.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let scaled = tools.CreateBitmapScaler()?;
        scaled.Initialize(&shape, wide, high, WICBitmapInterpolationModeFant)?;
        if !is_whole {
            let mut px = vec![0u32; (w * h) as usize];
            let area = WICRect { X: ((wide - w) / 2) as i32, Y: ((high - h) / 2) as i32, Width: w as i32, Height: h as i32 };
            scaled.CopyPixels(&area, w * 4, bytes(&mut px))?;
            return Ok(px);
        }
        let (wide, high) = (wide.min(w), high.min(h));
        let mut px = vec![0u32; (wide * high) as usize];
        scaled.CopyPixels(&WICRect { X: 0, Y: 0, Width: wide as i32, Height: high as i32 }, wide * 4, bytes(&mut px))?;
        // In the middle of the room it has.
        let mut all = vec![0u32; (w * h) as usize];
        let (left, top) = ((w - wide) / 2, (h - high) / 2);
        for (y, line) in px.chunks_exact(wide as usize).enumerate() {
            let at = ((top as usize + y) * w as usize) + left as usize;
            all[at..at + wide as usize].copy_from_slice(line);
        }
        Ok(all)
    }
}

/// How large the picture in a file is, if it is one.
pub fn size(path: &std::path::Path) -> Option<(u32, u32)> {
    let end = path.extension()?.to_string_lossy().to_lowercase();
    if !["png", "jpg", "jpeg", "gif", "bmp", "webp"].contains(&end.as_str()) {
        return None;
    }
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = tools.CreateDecoderFromFilename(&HSTRING::from(path), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let (mut w, mut h) = (0, 0);
        file.GetFrame(0).ok()?.GetSize(&mut w, &mut h).ok()?;
        (w > 0 && h > 0).then_some((w, h))
    }
}

fn bytes(px: &mut [u32]) -> &mut [u8] {
    unsafe { std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4) }
}

/// An emoji in its colours.
fn letter(text: &str, size: u32) -> Result<Vec<u32>> {
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = tools.CreateBitmap(size, size, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
        let painter: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let how = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = painter.CreateWicBitmapRenderTarget(&bitmap, &how)?;
        let writer: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        // The drawings are a third larger than the size of the letters.
        let format = writer.CreateTextFormat(w!("Segoe UI Emoji"), None, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size as f32 * 0.74, w!("en-us"))?;
        format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        let units: Vec<u16> = text.encode_utf16().collect();
        target.BeginDraw();
        target.Clear(None);
        let brush = target.CreateSolidColorBrush(&D2D1_COLOR_F { r: 0.45, g: 0.45, b: 0.47, a: 1.0 }, None)?;
        let area = D2D_RECT_F { left: 0.0, top: 0.0, right: size as f32, bottom: size as f32 };
        target.cast::<ID2D1RenderTarget>()?.DrawText(&units, &format, &area, &brush, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, DWRITE_MEASURING_MODE_NATURAL);
        target.EndDraw(None, None)?;
        let mut px = vec![0u32; (size * size) as usize];
        bitmap.CopyPixels(std::ptr::null(), size * 4, bytes(&mut px))?;
        Ok(px)
    }
}

/// Cuts the corners round.
fn round(px: &mut [u32], w: i32, h: i32, radius: f32) {
    let radius = radius.min(w as f32 / 2.0).min(h as f32 / 2.0);
    for y in 0..h {
        let v = radius - (y as f32 + 0.5).min(h as f32 - y as f32 - 0.5);
        if v <= 0.0 {
            continue;
        }
        for x in 0..radius.ceil() as i32 {
            let u = radius - (x as f32 + 0.5);
            let inside = (radius - u.max(0.0).hypot(v) + 0.5).clamp(0.0, 1.0);
            if inside < 1.0 {
                for at in [x, w - 1 - x] {
                    let p = &mut px[(y * w + at) as usize];
                    let part = (inside * 256.0) as u32;
                    *p = (((*p & 0xFF00FF) * part) >> 8 & 0xFF00FF) | (((*p >> 8 & 0xFF00FF) * part) & 0xFF00FF00);
                }
            }
        }
    }
}

/// Saves what is behind `address` with the other downloads and never over something else.
pub fn save(address: &str, name: &str) -> Option<PathBuf> {
    let folder = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let folder = PathBuf::from(path.to_string().ok()?);
        CoTaskMemFree(Some(path.0.cast()));
        folder
    };
    let name = tame(name);
    let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(stem, end)| (stem, format!(".{end}")));
    let mut names = std::iter::once(name.clone()).chain((2..1000).map(|i| format!("{stem} ({i}){end}"))).map(|name| folder.join(name));
    let (path, mut file) = names.find_map(|path| std::fs::File::create_new(&path).ok().map(|file| (path, file)))?;
    let mut is_written = true;
    let status = ask_into("GET", address, "", Vec::new(), &|_| (), &mut |part| {
        is_written = file.write_all(part).is_ok();
        is_written
    });
    if !matches!(status, Ok(200)) || !is_written {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return None;
    }
    // Windows warns before it starts something that came from the internet.
    let _ = std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    Some(path)
}

/// A name that somebody else chose, without anything that leads elsewhere.
fn tame(name: &str) -> String {
    let safe: String = name.chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|\u{202A}\u{202B}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}".contains(*c)).take(120).collect();
    let safe = safe.trim_matches(['.', ' ']);
    let base = safe.split('.').next().unwrap_or_default().to_uppercase();
    let is_device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT"));
    if safe.is_empty() || is_device { format!("File {safe}").trim_end().into() } else { safe.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(from: &str, size: u16) -> Want {
        Want { from: from.into(), w: size, h: size, round: 0, is_letter: true, is_whole: false }
    }

    #[test]
    fn emoji_have_colours() {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let made = make(&want("\u{2764}\u{fe0f}", 48)).unwrap();
        let reds = made.px.iter().filter(|p| (**p >> 16 & 0xFF) > 180 && (**p >> 8 & 0xFF) < 100 && **p >> 24 == 255).count();
        assert!(reds > 300, "{reds} red points");
        assert_eq!(made.px[0], 0, "nothing in the corner");
        // It should not be cut off: the outermost lines are empty.
        assert!(made.px[..48].iter().all(|p| p >> 24 < 40));
    }

    #[test]
    fn only_some_pictures_are_kept() {
        let mut pictures = Pictures::new(Post::new(kit::Win { hwnd: Default::default() }));
        for i in 0..40 {
            let want = want(&i.to_string(), 512);
            pictures.known.insert(want.clone(), Known { picture: None, there: 0.0, used: i });
            pictures.put(want, Some(Picture { w: 512, px: vec![0; 512 * 512] }));
        }
        assert!(pictures.weight() <= KEPT);
        assert!(pictures.known.contains_key(&want("39", 512)) && !pictures.known.contains_key(&want("0", 512)));
    }

    #[test]
    fn names_stay_where_they_belong() {
        assert_eq!(tame("..\\..\\a.txt"), "a.txt");
        assert_eq!(tame("photo\u{202E}gpj.exe"), "photogpj.exe");
        assert_eq!(tame("nul.txt"), "File nul.txt");
        assert_eq!(tame("  ..  "), "File");
    }

    #[test]
    fn corners_are_cut() {
        let mut px = vec![0xFFFFFFFF; 400];
        round(&mut px, 20, 20, 10.0);
        assert_eq!((px[0], px[19], px[399]), (0, 0, 0));
        assert!(px[10] >> 24 > 240 && px[210] == 0xFFFFFFFF);
    }
}
