//! The picture behind the letters: one from a file, a moving one, one after the other from a folder, the
//! desktop's own, or two colours that run into each other.

use crate::look::{Backing, Behind, Look};
use crate::schemes::mix;
use gif::{ColorOutput, DecodeOptions, Decoder, DisposalMethod};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Pictures larger than this are made smaller when they are read.
const LARGEST: u32 = 2560;
const ENDINGS: [&str; 9] = ["gif", "png", "jpg", "jpeg", "webp", "bmp", "tif", "tiff", "jfif"];
/// What a browser waits after a picture that says it wants no time at all.
const HASTY: u64 = 100;

/// Pixels without any that can be seen through, blue in the lowest byte.
struct Picture {
    w: usize,
    h: usize,
    px: Vec<u32>,
}

/// A moving picture that is unpacked one step at a time.
struct Reel {
    bytes: Arc<[u8]>,
    decoder: Decoder<Cursor<Arc<[u8]>>>,
    picture: Picture,
    /// What the last step wants to have done with its place, and that place as it was.
    after: Option<(DisposalMethod, [usize; 4], Vec<u32>)>,
    is_still: bool,
}

enum Source {
    Still(Picture),
    Reel(Box<Reel>),
}

/// What a look at the chosen file or folder has brought.
struct Read {
    file: Option<PathBuf>,
    source: Option<Source>,
    /// It is the one that is shown already, and was not read again.
    is_same: bool,
    /// More pictures of the folder wait for their turn.
    has_others: bool,
}

#[derive(Default)]
pub struct Backdrop {
    /// The finished picture in the size of the window, letters and all else go on top of it.
    layer: Vec<u32>,
    size: (usize, usize),
    /// What `layer` was made for.
    of: Option<(Behind, u32, u32)>,
    source: Option<Source>,
    /// The file that `source` is.
    file: Option<PathBuf>,
    reading: Option<Receiver<Read>>,
    pub failed: bool,
    next: Option<Instant>,
    /// When the next picture of a folder is due, and how many were shown.
    change: Option<Instant>,
    shown: usize,
}

impl Backdrop {
    /// Brings the picture up to date for a window of so many real pixels; one that moves waits while the window rests. Returns true if it changed.
    pub fn update(&mut self, look: &Look, (w, h): (usize, usize), rests: bool, window: HWND, message: u32) -> bool {
        let alpha = (look.solid * 255.0 + 0.5) as u32;
        let of = (look.behind.clone(), look.scheme.back, alpha);
        let mut changed = self.of.as_ref() != Some(&of) || self.size != (w, h);
        let backing = match &look.behind {
            Behind::Nothing => {
                *self = Self { of: Some(of), size: (w, h), ..Self::default() };
                return changed;
            }
            Behind::Gradient { from, to, angle, strength } => {
                if changed {
                    *self = Self { of: Some(of), size: (w, h), ..Self::default() };
                    self.layer = gradient((w, h), [*from, *to].map(|color| mix(look.scheme.back, color, *strength)), *angle, alpha);
                }
                return changed;
            }
            Behind::Picture(backing) => backing,
        };
        self.look_for(backing, window, message);
        if let Some(read) = self.reading.as_ref().and_then(|reading| reading.try_recv().ok()) {
            self.reading = None;
            self.change = (read.has_others && backing.minutes > 0.0).then(|| Instant::now() + Duration::from_secs_f32(backing.minutes * 60.0));
            if !read.is_same {
                self.failed = read.source.is_none();
                self.source = read.source;
                self.file = read.file;
                self.next = None;
                changed = true;
            }
        }
        let now = Instant::now();
        if let Some(Source::Reel(reel)) = &mut self.source {
            if self.next.is_none_or(|next| next <= now && !rests && !reel.is_still) {
                let wait = Duration::from_millis(reel.step()).div_f32(backing.speed.max(0.05));
                // Keeps the beat, but does not hurry after a rest.
                let due = self.next.filter(|due| *due + wait > now).unwrap_or(now);
                self.next = Some(due + wait);
                changed = true;
            }
        }
        if changed {
            self.of = Some(of);
            self.size = (w, h);
            self.compose(backing, look.scheme.back, alpha);
        }
        changed
    }

    /// When there is something new to be shown, if ever.
    pub fn due(&self) -> Option<Instant> {
        let moves = matches!(&self.source, Some(Source::Reel(reel)) if !reel.is_still);
        self.next.filter(|_| moves).into_iter().chain(self.change).min()
    }

    /// The pixels behind a line of the window, or nothing where only the colour of the scheme is.
    pub fn line(&self, y: usize) -> Option<&[u32]> {
        let w = self.size.0;
        self.layer.get(y * w..(y + 1) * w).filter(|line| !line.is_empty())
    }

    /// Starts to read the file that should be shown now, if it is another one. The drive it is on may take its time.
    fn look_for(&mut self, backing: &Backing, window: HWND, message: u32) {
        let is_new = !matches!(&self.of, Some((Behind::Picture(old), ..)) if (&old.path, old.minutes) == (&backing.path, backing.minutes));
        if !is_new && self.change.is_none_or(|change| change > Instant::now()) {
            return;
        }
        self.shown = if is_new { 0 } else { self.shown + 1 };
        self.change = None;
        let (send, receive) = channel();
        self.reading = Some(receive);
        let (chosen, shown, window) = (backing.path.clone(), self.shown, window.0 as isize);
        let before = self.file.clone().filter(|_| self.source.is_some());
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let _ = send.send(look(chosen, shown, before));
            let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), message, WPARAM(0), LPARAM(0)) };
        });
    }

    fn compose(&mut self, backing: &Backing, back: u32, alpha: u32) {
        let (w, h) = self.size;
        let picture = match &self.source {
            Some(Source::Still(picture)) => picture,
            Some(Source::Reel(reel)) => &reel.picture,
            None => return self.layer.clear(),
        };
        // A blurred picture has no detail that would need all of its pixels.
        let blur = backing.blur * kit::scale::now();
        let softer = blur >= 2.0;
        let part = if softer { (blur / 3.0).clamp(2.0, 12.0) } else { 1.0 };
        let (small_w, small_h) = ((w as f32 / part).ceil().max(1.0) as usize, (h as f32 / part).ceil().max(1.0) as usize);
        let tone = Tone { back, strength: backing.strength, light: backing.light, colour: backing.colour, alpha };
        self.layer.resize(w * h, 0);
        if softer {
            let mut small = vec![0; small_w * small_h];
            place(picture, backing, &mut small, (small_w, small_h), 1.0 / part, back);
            soften(&mut small, small_w, blur / part);
            let small = Picture { w: small_w, h: small_h, px: small };
            let whole = [0.0, 0.0, small_w as f32 / w as f32, small_h as f32 / h as f32];
            scale(&small, &mut self.layer, w, [0, 0, w, h], whole);
        } else {
            place(picture, backing, &mut self.layer, (w, h), 1.0, back);
        }
        tone.apply(&mut self.layer);
    }
}

fn look(chosen: Option<PathBuf>, shown: usize, before: Option<PathBuf>) -> Read {
    let all = match chosen {
        None => wallpaper().into_iter().collect(),
        Some(folder) if folder.is_dir() => pictures(&folder),
        Some(file) => vec![file],
    };
    let file = all.get(shown % all.len().max(1)).cloned();
    let is_same = file.is_some() && file == before;
    let source = file.as_deref().filter(|_| !is_same).and_then(read);
    Read { file, source, is_same, has_others: all.len() > 1 }
}

/// Where the desktop's picture is kept.
fn wallpaper() -> Option<PathBuf> {
    let own = kit::settings::folder().join("lock.jpg");
    let chosen = kit::registry::text(kit::registry::USER, r"Control Panel\Desktop", "WallPaper").map(PathBuf::from).filter(|path| path.is_file());
    let copy = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Themes\TranscodedWallpaper");
    chosen.or_else(|| [copy, own].into_iter().find(|path| path.is_file()))
}

pub fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

fn pictures(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| is_picture(path)).collect();
    all.sort();
    all
}

fn read(path: &Path) -> Option<Source> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.starts_with(b"GIF8") {
        if let Some(reel) = Reel::new(bytes.clone().into()) {
            return Some(Source::Reel(Box::new(reel)));
        }
    }
    unsafe { still(&bytes, LARGEST) }.ok().map(Source::Still)
}

/// Reads any kind of picture that Windows knows.
unsafe fn still(bytes: &[u8], largest: u32) -> Result<Picture> {
    let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
    let stream = tools.CreateStream()?;
    stream.InitializeFromMemory(bytes)?;
    let frame = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
    let (mut w, mut h) = (0, 0);
    frame.GetSize(&mut w, &mut h)?;
    let turned = tools.CreateBitmapFlipRotator()?;
    turned.Initialize(&frame, turn(&frame))?;
    let is_sideways = turn(&frame).0 & 1 == 1;
    if is_sideways {
        std::mem::swap(&mut w, &mut h);
    }
    let part = (largest as f32 / w.max(h) as f32).min(1.0);
    let (small_w, small_h) = (((w as f32 * part) as u32).max(1), ((h as f32 * part) as u32).max(1));
    let kind = &GUID_WICPixelFormat32bppPBGRA;
    let mut source: IWICBitmapSource = WICConvertBitmapSource(kind, &turned)?;
    if part < 1.0 {
        let scaler = tools.CreateBitmapScaler()?;
        scaler.Initialize(&source, small_w, small_h, WICBitmapInterpolationModeFant)?;
        source = scaler.cast()?;
    }
    let count = small_w as usize * small_h as usize;
    let mut raw = vec![0u8; count * 4];
    source.CopyPixels(std::ptr::null(), small_w * 4, &mut raw)?;
    if count == 0 {
        return Err(E_FAIL.into());
    }
    let px = raw.chunks_exact(4).map(|p| u32::from_le_bytes([p[0], p[1], p[2], p[3]])).collect();
    Ok(Picture { w: small_w as usize, h: small_h as usize, px })
}

/// How a camera was held is only noted in the file.
unsafe fn turn(frame: &IWICBitmapFrameDecode) -> WICBitmapTransformOptions {
    let noted = || {
        let value = frame.GetMetadataQueryReader().ok()?;
        let mut note = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
        value.GetMetadataByName(w!("System.Photo.Orientation"), &mut note).ok()?;
        u32::try_from(&note).ok()
    };
    match noted() {
        Some(3) => WICBitmapTransformRotate180,
        Some(6) => WICBitmapTransformRotate90,
        Some(8) => WICBitmapTransformRotate270,
        _ => WICBitmapTransformRotate0,
    }
}

impl Reel {
    fn new(bytes: Arc<[u8]>) -> Option<Self> {
        let decoder = open(&bytes)?;
        let (w, h) = (decoder.width() as usize, decoder.height() as usize);
        let is_fine = w > 0 && h > 0 && w * h <= 64 << 20;
        is_fine.then(|| Self { bytes, decoder, picture: Picture { w, h, px: vec![0; w * h] }, after: None, is_still: false })
    }

    /// Goes on to the next picture and returns how long it stays, in milliseconds.
    fn step(&mut self) -> u64 {
        let mut again = false;
        loop {
            self.tidy();
            match self.draw() {
                Some(wait) => return wait,
                None if again => {
                    self.is_still = true;
                    return HASTY;
                }
                None => {
                    // The end, or a broken part: from the start again.
                    again = true;
                    let Some(decoder) = open(&self.bytes) else { continue };
                    self.decoder = decoder;
                    self.after = None;
                    self.picture.px.fill(0);
                }
            }
        }
    }

    /// Leaves the place of the last step as it wanted.
    fn tidy(&mut self) {
        let Some((how, [x, y, w, h], before)) = self.after.take() else { return };
        for line in 0..h {
            let from = (y + line) * self.picture.w + x;
            let row = &mut self.picture.px[from..from + w];
            match how {
                DisposalMethod::Background => row.fill(0),
                DisposalMethod::Previous => row.copy_from_slice(&before[line * w..(line + 1) * w]),
                _ => {}
            }
        }
    }

    fn draw(&mut self) -> Option<u64> {
        let colours: Vec<u32> = self.decoder.global_palette().map(colours).unwrap_or_default();
        let frame = self.decoder.read_next_frame().ok()??;
        let own = frame.palette.as_deref().map(self::colours);
        let colours = own.as_ref().unwrap_or(&colours);
        let (wide, high) = (self.picture.w, self.picture.h);
        let (x, y) = ((frame.left as usize).min(wide), (frame.top as usize).min(high));
        let (w, h) = ((frame.width as usize).min(wide - x), (frame.height as usize).min(high - y));
        let mut before = Vec::new();
        let clear = frame.transparent;
        for line in 0..h {
            let row = &mut self.picture.px[(y + line) * wide + x..][..w];
            if frame.dispose == DisposalMethod::Previous {
                before.extend_from_slice(row);
            }
            let source = frame.buffer.get(line * frame.width as usize..).unwrap_or_default();
            for (p, index) in row.iter_mut().zip(source).filter(|(_, index)| Some(**index) != clear) {
                *p = colours.get(*index as usize).copied().unwrap_or(0xFF00_0000);
            }
        }
        self.after = Some((frame.dispose, [x, y, w, h], before));
        Some(if frame.delay < 2 { HASTY } else { frame.delay as u64 * 10 })
    }
}

fn open(bytes: &Arc<[u8]>) -> Option<Decoder<Cursor<Arc<[u8]>>>> {
    let mut how = DecodeOptions::new();
    how.set_color_output(ColorOutput::Indexed);
    how.read_info(Cursor::new(bytes.clone())).ok()
}

fn colours(palette: &[u8]) -> Vec<u32> {
    palette.chunks_exact(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect()
}

/// Puts a picture into a window that is `size` large, as the settings say.
fn place(picture: &Picture, how: &Backing, out: &mut [u32], (w, h): (usize, usize), zoom: f32, back: u32) {
    out.fill(back | 0xFF00_0000);
    let (across, down) = (w as f32 / picture.w as f32, h as f32 / picture.h as f32);
    let (sx, sy) = match how.fit {
        "stretch" => (across, down),
        "whole" => (across.min(down), across.min(down)),
        "tile" | "real size" => (zoom, zoom),
        _ => (across.max(down), across.max(down)),
    };
    let (wide, high) = (picture.w as f32 * sx, picture.h as f32 * sy);
    let (x, y) = ((w as f32 - wide) * how.place.0, (h as f32 - high) * how.place.1);
    if how.fit == "tile" {
        let one = scaled(picture, (wide.round().max(1.0) as usize, high.round().max(1.0) as usize));
        for (line, row) in out.chunks_exact_mut(w).enumerate() {
            let source = &one.px[(line % one.h) * one.w..][..one.w];
            row.chunks_mut(one.w).for_each(|part| lay(part, &source[..part.len()]));
        }
        return;
    }
    let area = [x.max(0.0).round() as usize, y.max(0.0).round() as usize, (x + wide).min(w as f32).round() as usize, (y + high).min(h as f32).round() as usize];
    let from = [(area[0] as f32 - x) / sx, (area[1] as f32 - y) / sy, 1.0 / sx, 1.0 / sy];
    scale(picture, out, w, area, from);
}

fn scaled(picture: &Picture, (w, h): (usize, usize)) -> Picture {
    let mut px = vec![0; w * h];
    scale(picture, &mut px, w, [0, 0, w, h], [0.0, 0.0, picture.w as f32 / w as f32, picture.h as f32 / h as f32]);
    Picture { w, h, px }
}

/// Lays pixels that may be see-through over others.
fn lay(row: &mut [u32], over: &[u32]) {
    row.iter_mut().zip(over).for_each(|(p, src)| *p = src + part(*p, 255 - (src >> 24)));
}

/// Every channel times `a / 255`.
#[inline(always)]
fn part(c: u32, a: u32) -> u32 {
    let rb = (c & 0x00FF_00FF) * a + 0x0080_0080;
    let ag = ((c >> 8) & 0x00FF_00FF) * a + 0x0080_0080;
    (((rb + ((rb >> 8) & 0x00FF_00FF)) >> 8) & 0x00FF_00FF) | ((ag + ((ag >> 8) & 0x00FF_00FF)) & 0xFF00_FF00)
}

/// A colour between two, `f` of 256 parts on the way.
#[inline(always)]
fn between(a: u32, b: u32, f: u32) -> u32 {
    let rb = ((a & 0x00FF_00FF) * (256 - f) + (b & 0x00FF_00FF) * f) >> 8 & 0x00FF_00FF;
    let ag = ((a >> 8 & 0x00FF_00FF) * (256 - f) + (b >> 8 & 0x00FF_00FF) * f) & 0xFF00_FF00;
    rb | ag
}

/// Fills `area` of a picture that is `wide` with another one: `from` is where in it the first pixel lies,
/// and how far one pixel moves on. Every line is stretched once and then only mixed with the next.
fn scale(picture: &Picture, out: &mut [u32], wide: usize, [x0, y0, x1, y1]: [usize; 4], [left, top, dx, dy]: [f32; 4]) {
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let spot = |at: f32, most: usize| {
        let at = (at - 0.5).clamp(0.0, most as f32 - 1.0);
        let whole = (at as usize).min(most.saturating_sub(2));
        (whole, ((at - whole as f32) * 256.0) as u32)
    };
    let columns: Vec<(u32, u32)> = (0..x1 - x0).map(|x| spot(left + (x as f32 + 0.5) * dx, picture.w)).map(|(at, f)| (at as u32, f)).collect();
    let stretch = |line: usize, row: &mut Vec<u32>| {
        let source = &picture.px[line * picture.w..][..picture.w];
        row.clear();
        if picture.w == 1 {
            return row.resize(columns.len(), source[0]);
        }
        row.extend(columns.iter().map(|(at, f)| between(source[*at as usize], source[*at as usize + 1], *f)));
    };
    let (mut upper, mut lower, mut known) = (Vec::new(), Vec::new(), usize::MAX);
    for y in y0..y1 {
        let (line, f) = spot(top + ((y - y0) as f32 + 0.5) * dy, picture.h);
        if line != known {
            if known != usize::MAX && line == known + 1 {
                std::mem::swap(&mut upper, &mut lower);
            } else {
                stretch(line, &mut upper);
            }
            stretch((line + 1).min(picture.h - 1), &mut lower);
            known = line;
        }
        let row = &mut out[y * wide + x0..y * wide + x1];
        for ((p, a), b) in row.iter_mut().zip(&upper).zip(&lower) {
            let src = between(*a, *b, f);
            *p = if src >> 24 >= 254 { src | 0xFF00_0000 } else { src + part(*p, 255 - (src >> 24)) };
        }
    }
}

/// Blurs a picture: three times the average of the neighbours comes close to a real blur.
fn soften(px: &mut [u32], w: usize, radius: f32) {
    let reach = (radius.round() as usize).clamp(1, 24);
    let h = px.len() / w;
    let mut line = Vec::new();
    let mut run = |px: &mut [u32], start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| px[start + i * step]));
        let at = |i: isize| line[i.clamp(0, count as isize - 1) as usize];
        let split = |c: u32| [c & 255, c >> 8 & 255, c >> 16 & 255];
        let mut sum = [0u32; 3];
        let reach = reach as isize;
        for i in -reach..=reach {
            split(at(i)).iter().zip(&mut sum).for_each(|(c, sum)| *sum += c);
        }
        let all = (reach * 2 + 1) as u32;
        for i in 0..count as isize {
            px[start + i as usize * step] = 0xFF00_0000 | sum[2] / all << 16 | sum[1] / all << 8 | sum[0] / all;
            let (new, old) = (split(at(i + reach + 1)), split(at(i - reach)));
            (0..3).for_each(|k| sum[k] = sum[k] + new[k] - old[k]);
        }
    };
    for _ in 0..3 {
        (0..h).for_each(|y| run(px, y * w, 1, w));
        (0..w).for_each(|x| run(px, x, w, h));
    }
}

/// How strong a picture shows, and what is done to its colours.
struct Tone {
    back: u32,
    strength: f32,
    light: f32,
    colour: f32,
    alpha: u32,
}

impl Tone {
    fn apply(&self, px: &mut [u32]) {
        let strength = (self.strength * 256.0 + 0.5) as u32;
        let (light, colour) = ((self.light * 256.0) as i32, (self.colour * 256.0) as i32);
        let (back, alpha) = (self.back | 0xFF00_0000, self.alpha);
        let changes = light != 256 || colour != 256;
        for p in px {
            let mut c = *p;
            if changes {
                let [b, g, r] = [c & 255, c >> 8 & 255, c >> 16 & 255].map(|v| v as i32);
                let grey = (r * 77 + g * 150 + b * 29) >> 8;
                let of = |v: i32| ((grey + (((v - grey) * colour) >> 8)) * light >> 8).clamp(0, 255) as u32;
                c = 0xFF00_0000 | of(r) << 16 | of(g) << 8 | of(b);
            }
            c = between(back, c, strength) | 0xFF00_0000;
            *p = if alpha == 255 { c } else { part(c, alpha) };
        }
    }
}

fn gradient((w, h): (usize, usize), [from, to]: [u32; 2], angle: f32, alpha: u32) -> Vec<u32> {
    let (sin, cos) = (angle.to_radians().sin(), -angle.to_radians().cos());
    let (wide, high) = (w as f32, h as f32);
    let long = (wide * sin).abs() + (high * cos).abs();
    let split = |c: u32| [c & 255, c >> 8 & 255, c >> 16 & 255].map(|v| v as f32);
    let (from, to) = (split(from), split(to));
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let at = ((x as f32 - wide / 2.0) * sin + (y as f32 - high / 2.0) * cos) / long.max(1.0) + 0.5;
            // A little unevenness, or the steps between similar colours would show as stripes.
            let grain = [0.0, 0.5, 0.75, 0.25][(x & 1) + (y & 1) * 2] + 0.125;
            let of = |k: usize| ((from[k] + (to[k] - from[k]) * at.clamp(0.0, 1.0) + grain) as u32).min(255);
            let c = 0xFF00_0000 | of(2) << 16 | of(1) << 8 | of(0);
            out.push(if alpha == 255 { c } else { part(c, alpha) });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::look::Book;

    fn backing(fit: &'static str) -> Backing {
        Backing { path: None, minutes: 0.0, fit, place: (0.5, 0.5), strength: 1.0, blur: 0.0, light: 1.0, colour: 1.0, speed: 1.0 }
    }

    /// Four pixels: red, green, blue and white.
    fn four() -> Picture {
        Picture { w: 2, h: 2, px: vec![0xFFFF0000, 0xFF00FF00, 0xFF0000FF, 0xFFFFFFFF] }
    }

    #[test]
    fn pictures_fit_in_every_way() {
        let show = |fit, size: (usize, usize)| {
            let mut out = vec![0; size.0 * size.1];
            place(&four(), &backing(fit), &mut out, size, 1.0, 0x123456);
            out
        };
        let wide = show("whole", (20, 10));
        assert_eq!((wide[0], wide[4], wide[5], wide[14], wide[15]), (0xFF123456, 0xFF123456, 0xFFFF0000, 0xFF00FF00, 0xFF123456));
        assert_eq!((show("fill", (20, 10))[0] >> 16 & 255 > 100, show("stretch", (20, 10))[0]), (true, 0xFFFF0000));
        let tiles = show("tile", (5, 3));
        assert_eq!((tiles[0], tiles[2], tiles[4], tiles[10]), (0xFFFF0000, 0xFFFF0000, 0xFFFF0000, 0xFFFF0000));
        let real = show("real size", (6, 6));
        assert_eq!((real[0], real[2 * 6 + 2], real[3 * 6 + 3]), (0xFF123456, 0xFFFF0000, 0xFFFFFFFF));
        for (w, h) in [(1, 1), (1, 9), (9, 1), (3, 700)] {
            ["fill", "whole", "stretch", "tile", "real size"].iter().for_each(|fit| _ = show(fit, (w, h)));
        }
    }

    #[test]
    fn colours_and_strength() {
        let mut px = [0xFF804020, 0xFFFFFFFF];
        Tone { back: 0, strength: 0.5, light: 1.0, colour: 0.0, alpha: 255 }.apply(&mut px);
        assert!(px[0] & 255 == px[0] >> 8 & 255 && px[0] & 255 == px[0] >> 16 & 255 && px[1] & 255 == 127, "{:08X} {:08X}", px[0], px[1]);
        let mut px = [0xFFFFFFFF];
        Tone { back: 0, strength: 1.0, light: 1.0, colour: 1.0, alpha: 128 }.apply(&mut px);
        assert_eq!(px, [0x80808080]);
        let mut even = vec![0xFF336699; 400];
        soften(&mut even, 20, 5.0);
        assert!(even.iter().all(|p| *p == 0xFF336699));
    }

    /// A moving picture of three steps: all red, a green pixel that is taken back, a blue pixel that stays.
    fn reel() -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut out = gif::Encoder::new(&mut bytes, 3, 3, &[255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0]).unwrap();
        for (at, index, size, dispose, delay) in [(0, 0u8, 3u16, DisposalMethod::Keep, 5), (1, 1, 1, DisposalMethod::Previous, 0), (2, 2, 1, DisposalMethod::Keep, 7)] {
            let frame = gif::Frame { left: at, top: at, width: size, height: size, buffer: vec![index; (size * size) as usize].into(), dispose, delay, ..Default::default() };
            out.write_frame(&frame).unwrap();
        }
        drop(out);
        bytes
    }

    #[test]
    fn a_moving_picture_plays_and_starts_again() {
        let mut reel = Reel::new(reel().into()).unwrap();
        for _ in 0..3 {
            assert_eq!((reel.step(), reel.picture.px[4], reel.picture.px[8]), (50, 0xFFFF0000, 0xFFFF0000));
            assert_eq!((reel.step(), reel.picture.px[4]), (HASTY, 0xFF00FF00));
            assert_eq!((reel.step(), reel.picture.px[4], reel.picture.px[8]), (70, 0xFFFF0000, 0xFF0000FF));
        }
        let mut broken = self::reel();
        broken.truncate(30);
        assert!(Reel::new(broken.into()).is_none_or(|mut reel| reel.step() == HASTY && reel.is_still));
    }

    #[test]
    fn a_file_is_read_and_shown_and_a_missing_one_is_not() {
        let folder = std::env::temp_dir().join("kterm backdrop test");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.gif"), reel()).unwrap();
        let mut book = Book::default();
        book.set("", "behind", "picture");
        book.set("", "strength", "100");
        book.set("", "picture", &folder.join("a.gif").to_string_lossy());
        let mut backdrop = Backdrop::default();
        let wait = |backdrop: &mut Backdrop, book: &Book| {
            for _ in 0..200 {
                backdrop.update(&book.look(""), (12, 12), false, HWND::default(), 0);
                if backdrop.reading.is_none() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        wait(&mut backdrop, &book);
        assert_eq!(backdrop.line(0).unwrap()[0], 0xFFFF0000);
        assert!(backdrop.due().is_some() && !backdrop.failed);
        book.set("", "picture", &folder.to_string_lossy());
        wait(&mut backdrop, &book);
        assert!(backdrop.line(11).is_some() && !backdrop.failed, "a folder shows what is in it");
        book.set("", "picture", "C:\\no such.png");
        wait(&mut backdrop, &book);
        assert!(backdrop.failed && backdrop.line(0).is_none());
        book.set("", "behind", "gradient");
        assert!(backdrop.update(&book.look(""), (12, 12), false, HWND::default(), 0) && backdrop.line(3).is_some() && backdrop.due().is_none());
        assert!(!backdrop.update(&book.look(""), (12, 12), false, HWND::default(), 0));
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    #[ignore]
    fn cost() {
        let picture = Picture { w: 800, h: 450, px: (0..360_000).map(|i| 0xFF000000 | i * 37).collect() };
        for (name, size, blur) in [("window", (1100, 700), 0.0), ("whole screen", (2560, 1400), 0.0), ("whole screen, blurred", (2560, 1400), 20.0)] {
            let mut backdrop = Backdrop { size, source: Some(Source::Still(Picture { px: picture.px.clone(), ..picture })), ..Default::default() };
            let how = Backing { blur, strength: 0.4, ..backing("fill") };
            let start = Instant::now();
            (0..50).for_each(|_| backdrop.compose(&how, 0x101010, 255));
            println!("{name}: {:.2} ms", start.elapsed().as_secs_f32() * 20.0);
        }
    }
}
