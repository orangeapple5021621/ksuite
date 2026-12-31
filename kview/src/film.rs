//! Pictures that move: GIF and WebP. Each frame is made when it is needed, so that long ones take no more memory.

use crate::paint::{levels, Level};
use kpaint::files::Found;
use std::path::Path;
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;

/// Browsers take shorter times for a mistake, too.
const LEAST: u32 = 20;
const USUAL: u32 = 100;

pub struct Frame {
    pub levels: Vec<Level>,
    /// How long it is seen.
    pub stays: Duration,
}

pub struct Film(Receiver<Frame>);

impl Film {
    /// Starts one if there is more than a single frame. It ends with the last one who wants to see it.
    pub fn of(path: &Path) -> Option<Self> {
        let kind = path.extension()?.to_string_lossy().to_lowercase();
        if !["gif", "webp"].contains(&kind.as_str()) {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let mut reel = Reel::open(bytes)?;
        let (sender, frames) = sync_channel(2);
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            while let Some((found, ms)) = reel.next() {
                let stays = Duration::from_millis(if ms < LEAST { USUAL } else { ms } as u64);
                if sender.send(Frame { levels: levels(Level::new(found.w, found.h, found.px)), stays }).is_err() {
                    return;
                }
            }
        });
        Some(Self(frames))
    }

    pub fn next(&self) -> Option<Frame> {
        self.0.try_recv().ok()
    }
}

enum Reel {
    Gif(Gif),
    WebP(Box<image_webp::WebPDecoder<std::io::Cursor<Vec<u8>>>>),
}

impl Reel {
    fn open(bytes: Vec<u8>) -> Option<Self> {
        if bytes.starts_with(b"GIF8") {
            return Gif::open(bytes).ok().filter(|gif| gif.count > 1).map(Self::Gif);
        }
        let decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
        (decoder.is_animated() && decoder.num_frames() > 1).then(|| Self::WebP(decoder.into()))
    }

    /// The next frame as it is seen, from the start again after the last one.
    fn next(&mut self) -> Option<(Found, u32)> {
        match self {
            Self::Gif(gif) => unsafe { gif.next() }.ok(),
            Self::WebP(decoder) => {
                let mut raw = vec![0; decoder.output_buffer_size()?];
                let ms = decoder.read_frame(&mut raw).or_else(|_| {
                    decoder.reset_animation();
                    decoder.read_frame(&mut raw)
                }).ok()?;
                let (w, h) = decoder.dimensions();
                let px = if decoder.has_alpha() {
                    raw.chunks_exact(4).map(|p| u32::from_be_bytes([p[3], p[0], p[1], p[2]])).collect()
                } else {
                    raw.chunks_exact(3).map(|p| u32::from_be_bytes([255, p[0], p[1], p[2]])).collect()
                };
                Some((Found { w: w as usize, h: h as usize, px, dpi: 96.0 }, ms))
            }
        }
    }
}

struct Gif {
    /// The thread that opens it is not the one that plays it.
    bytes: Vec<u8>,
    decoder: Option<IWICBitmapDecoder>,
    count: u32,
    at: u32,
    size: (usize, usize),
    canvas: Vec<u32>,
    /// What has to be undone before the next frame comes.
    undo: Undo,
}

unsafe impl Send for Gif {}

enum Undo {
    Nothing,
    Clear([usize; 4]),
    Back(Vec<u32>),
}

impl Gif {
    fn open(bytes: Vec<u8>) -> Result<Self> {
        let mut gif = Self { bytes, decoder: None, count: 0, at: 0, size: (0, 0), canvas: Vec::new(), undo: Undo::Nothing };
        unsafe {
            let decoder = gif.decoder()?;
            gif.count = decoder.GetFrameCount()?;
            let about = decoder.GetMetadataQueryReader()?;
            gif.size = (number(&about, w!("/logscrdesc/Width")) as usize, number(&about, w!("/logscrdesc/Height")) as usize);
        }
        gif.decoder = None;
        Ok(gif)
    }

    unsafe fn decoder(&mut self) -> Result<IWICBitmapDecoder> {
        if self.decoder.is_none() {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let tools: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let stream = tools.CreateStream()?;
            stream.InitializeFromMemory(&self.bytes)?;
            self.decoder = Some(tools.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?);
        }
        Ok(self.decoder.clone().unwrap())
    }

    unsafe fn next(&mut self) -> Result<(Found, u32)> {
        let decoder = self.decoder()?;
        if self.at == 0 {
            (self.canvas, self.undo) = (vec![0; self.size.0 * self.size.1], Undo::Nothing);
        }
        match std::mem::replace(&mut self.undo, Undo::Nothing) {
            Undo::Nothing => {}
            Undo::Back(before) => self.canvas = before,
            Undo::Clear([x, y, w, h]) => (y..y + h).for_each(|y| self.canvas[y * self.size.0 + x..][..w].fill(0)),
        }
        let frame = decoder.GetFrame(self.at)?;
        self.at = (self.at + 1) % self.count;
        let about = frame.GetMetadataQueryReader()?;
        let (left, top) = (number(&about, w!("/imgdesc/Left")) as usize, number(&about, w!("/imgdesc/Top")) as usize);
        let source = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &frame.cast::<IWICBitmapSource>()?)?;
        let (mut w, mut h) = (0, 0);
        source.GetSize(&mut w, &mut h)?;
        let mut px = vec![0u32; (w * h) as usize];
        source.CopyPixels(std::ptr::null(), w * 4, std::slice::from_raw_parts_mut(px.as_mut_ptr().cast(), px.len() * 4))?;
        let (wide, tall) = ((w as usize).min(self.size.0.saturating_sub(left)), (h as usize).min(self.size.1.saturating_sub(top)));
        self.undo = match number(&about, w!("/grctlext/Disposal")) {
            2 if wide * tall > 0 => Undo::Clear([left, top, wide, tall]),
            3 => Undo::Back(self.canvas.clone()),
            _ => Undo::Nothing,
        };
        for y in 0..if wide > 0 { tall } else { 0 } {
            let row = &mut self.canvas[(top + y) * self.size.0 + left..][..wide];
            row.iter_mut().zip(&px[y * w as usize..]).filter(|(_, new)| **new >> 24 != 0).for_each(|(p, new)| *p = *new);
        }
        let ms = number(&about, w!("/grctlext/Delay")) * 10;
        Ok((Found { w: self.size.0, h: self.size.1, px: self.canvas.clone(), dpi: 96.0 }, ms))
    }
}

unsafe fn number(about: &IWICMetadataQueryReader, name: PCWSTR) -> u32 {
    let mut value = PROPVARIANT::default();
    let _ = about.GetMetadataByName(name, &mut value);
    u32::try_from(&value).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two by one, three frames: red and green, blue on the right for a moment, then a white one on the left.
    const THREE: &[u8] = b"GIF89a\x02\0\x01\0\x91\0\0\xFF\0\0\0\xFF\0\0\0\xFF\xFF\xFF\xFF\
        \x21\xF9\x04\x04\x05\0\0\0\x2C\0\0\0\0\x02\0\x01\0\0\x02\x02\x44\x0A\0\
        \x21\xF9\x04\x0C\x01\0\0\0\x2C\x01\0\0\0\x01\0\x01\0\0\x02\x02\x54\x01\0\
        \x21\xF9\x04\x04\x07\0\0\0\x2C\0\0\0\0\x01\0\x01\0\0\x02\x02\x5C\x01\0\x3B";

    #[test]
    fn frames_lie_on_top_of_each_other_and_start_again() {
        let mut gif = Gif::open(THREE.to_vec()).unwrap();
        assert_eq!((gif.count, gif.size), (3, (2, 1)));
        let (red, green, blue, white) = (0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF);
        let wanted = [([red, green], 50), ([red, blue], 10), ([white, green], 70)];
        for (px, ms) in wanted.iter().chain(&wanted) {
            let (found, stays) = unsafe { gif.next() }.unwrap();
            assert_eq!((&found.px[..], stays), (&px[..], *ms), "{:x?}", found.px);
        }
    }

    #[test]
    fn still_pictures_are_no_film() {
        let still = &THREE[..25 + 8 + 10 + 5];
        assert!(Reel::open([still, b"\x3B"].concat()).is_none());
        assert!(Reel::open(b"RIFF".to_vec()).is_none());
    }
}
