//! A wallpaper made ready for this PC: its picture at the size of the screen and its masks,
//! unpacked in one file.

use crate::map::Map;
use crate::package::{Kind, Package, Result, Texture};
use crate::scene::Scene;
use std::path::Path;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::*;

const MARK: u32 = u32::from_le_bytes(*b"kw02");
const NUMBERS: usize = 20;

/// Numbers at the start of the file, in this order. The parts of the wallpaper follow.
#[repr(usize)]
#[derive(Clone, Copy)]
enum At {
    Mark = 0,
    /// Size of the largest screen the picture was made for, in halves of one number.
    Screen = 1,
    Picture = 2,
    ShakeMask = 4,
    ShakeSpeed = 6,
    ShakeStrength = 7,
    ShakeBounds = 8,
    ShakeFriction = 10,
    FlowMask = 12,
    Noise = 14,
    FlowSpeed = 16,
    FlowStrength = 17,
    FlowFeather = 18,
    NoiseScale = 19,
}

/// A picture, or a mask, inside the file. Without a size it is not there.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub width: usize,
    pub height: usize,
    pub bytes: &'a [u8],
}

pub struct Shaking<'a> {
    pub mask: Plane<'a>,
    pub speed: f32,
    pub strength: f32,
    pub bounds: [f32; 2],
    pub friction: [f32; 2],
}

pub struct Flowing<'a> {
    pub mask: Plane<'a>,
    pub noise: Plane<'a>,
    pub speed: f32,
    pub strength: f32,
    pub feather: f32,
    pub noise_scale: f32,
}

pub struct Ready(Map);

impl Ready {
    pub fn open(path: &Path) -> Option<Self> {
        let ready = Self(Map::open(path).ok()?);
        ready.is_whole().then_some(ready)
    }

    fn number(&self, at: usize) -> u32 {
        u32::from_le_bytes(self.0[at * 4..at * 4 + 4].try_into().unwrap())
    }

    fn float(&self, at: usize) -> f32 {
        f32::from_bits(self.number(at))
    }

    fn dimensions(&self, at: At) -> (usize, usize) {
        (self.number(at as usize) as usize, self.number(at as usize + 1) as usize)
    }

    /// Lengths of the parts that follow the numbers: picture, half picture, masks, noise.
    fn lengths(&self) -> Option<[usize; 5]> {
        let area = |(w, h): (usize, usize), each: usize| (w <= 16384 && h <= 16384).then_some(w * h * each);
        let picture = self.dimensions(At::Picture);
        Some([
            area(picture, 4)?,
            area((picture.0 / 2, picture.1 / 2), 4)?,
            area(self.dimensions(At::ShakeMask), 2)?,
            area(self.dimensions(At::FlowMask), 2)?,
            area(self.dimensions(At::Noise), 4)?,
        ])
    }

    fn is_whole(&self) -> bool {
        self.0.len() >= NUMBERS * 4
            && self.number(At::Mark as usize) == MARK
            && self.lengths().is_some_and(|all| all[0] > 0 && all.iter().sum::<usize>() + NUMBERS * 4 == self.0.len())
    }

    fn part(&self, which: usize) -> &[u8] {
        let lengths = self.lengths().unwrap();
        let start = NUMBERS * 4 + lengths[..which].iter().sum::<usize>();
        &self.0[start..start + lengths[which]]
    }

    fn plane(&self, at: At, which: usize) -> Plane<'_> {
        let (width, height) = self.dimensions(at);
        Plane { width, height, bytes: self.part(which) }
    }

    pub fn screen(&self) -> (u32, u32) {
        let both = self.number(At::Screen as usize);
        (both >> 16, both & 0xFFFF)
    }

    pub fn picture(&self) -> Plane<'_> {
        self.plane(At::Picture, 0)
    }

    /// The picture at half its size, for smaller screens.
    pub fn half(&self) -> &[u8] {
        self.part(1)
    }

    pub fn shake(&self) -> Option<Shaking<'_>> {
        let mask = self.plane(At::ShakeMask, 2);
        (mask.width > 0).then(|| Shaking {
            mask,
            speed: self.float(At::ShakeSpeed as usize),
            strength: self.float(At::ShakeStrength as usize),
            bounds: [0, 1].map(|i| self.float(At::ShakeBounds as usize + i)),
            friction: [0, 1].map(|i| self.float(At::ShakeFriction as usize + i)),
        })
    }

    pub fn flow(&self) -> Option<Flowing<'_>> {
        let mask = self.plane(At::FlowMask, 3);
        (mask.width > 0).then(|| Flowing {
            mask,
            noise: self.plane(At::Noise, 4),
            speed: self.float(At::FlowSpeed as usize),
            strength: self.float(At::FlowStrength as usize),
            feather: self.float(At::FlowFeather as usize),
            noise_scale: self.float(At::NoiseScale as usize),
        })
    }
}

/// Unpacks `package` for screens of at most `width` by `height` into the file `to`.
pub fn prepare(package: &Path, to: &Path, width: u32, height: u32) -> Result<()> {
    let scene = Scene::read(&Package::open(package)?)?;
    let broken = |e: windows::core::Error| format!("the picture cannot be read: {}", e.message());
    let (size, picture, half) = pictures(&scene.picture, width, height).map_err(broken)?;

    let mut numbers = [0u32; NUMBERS];
    let mut set = |at: At, values: &[u32]| numbers[at as usize..at as usize + values.len()].copy_from_slice(values);
    let sizes = |texture: &Texture| [texture.width as u32, texture.height as u32];
    set(At::Mark, &[MARK]);
    set(At::Screen, &[width << 16 | height]);
    set(At::Picture, &size);
    if let Some(shake) = &scene.shake {
        set(At::ShakeMask, &sizes(&shake.mask));
        set(At::ShakeSpeed, &[shake.speed, shake.strength].map(f32::to_bits));
        set(At::ShakeBounds, &shake.bounds.map(f32::to_bits));
        set(At::ShakeFriction, &shake.friction.map(f32::to_bits));
    }
    if let Some(flow) = &scene.flow {
        set(At::FlowMask, &sizes(&flow.mask));
        set(At::Noise, &sizes(&flow.noise));
        set(At::FlowSpeed, &[flow.speed, flow.strength, flow.feather, flow.noise_scale].map(f32::to_bits));
    }

    let mut out: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    let mask = |texture: Option<&Texture>| texture.map_or(Vec::new(), |t| t.bytes.clone());
    out.extend([picture, half].concat());
    out.extend(mask(scene.shake.as_ref().map(|s| &s.mask)));
    out.extend(mask(scene.flow.as_ref().map(|f| &f.mask)));
    out.extend(mask(scene.flow.as_ref().map(|f| &f.noise)));
    // A copy that is running still has the old file open, so the new one takes its place in one step.
    let fresh = to.with_extension("new");
    std::fs::write(&fresh, out).and_then(|_| std::fs::rename(&fresh, to)).map_err(|e| format!("{}: {e}", to.display()))
}

/// The picture at the size it is shown at, and at half of that.
fn pictures(from: &Texture, width: u32, height: u32) -> windows::core::Result<([u32; 2], Vec<u8>, Vec<u8>)> {
    unsafe {
        let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let source: IWICBitmapSource = if from.kind == Kind::File {
            let stream = tools.CreateStream()?;
            stream.InitializeFromMemory(&from.bytes)?;
            let decoder = tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
            decoder.GetFrame(0)?.into()
        } else {
            let line = from.width as u32 * 4;
            let bitmap = tools.CreateBitmapFromMemory(from.width as u32, from.height as u32, &GUID_WICPixelFormat32bppRGBA, line, &from.bytes)?;
            bitmap.into()
        };
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGR, &source)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let fit = (width as f64 / w as f64).max(height as f64 / h as f64).min(1.0);
        let size = [w, h].map(|side| ((side as f64 * fit).round() as u32).max(2));
        let scaled = |size: [u32; 2]| -> windows::core::Result<Vec<u8>> {
            let scaler = tools.CreateBitmapScaler()?;
            let how = if size == [w, h] { WICBitmapInterpolationModeNearestNeighbor } else { WICBitmapInterpolationModeHighQualityCubic };
            scaler.Initialize(&source, size[0], size[1], how)?;
            let mut bytes = vec![0; size[0] as usize * size[1] as usize * 4];
            scaler.CopyPixels(std::ptr::null(), size[0] * 4, &mut bytes)?;
            Ok(bytes)
        };
        Ok((size, scaled(size)?, scaled(size.map(|side| side / 2))?))
    }
}
