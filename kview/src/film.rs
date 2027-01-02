//! Pictures that move: GIF and WebP. Each frame is made when it is needed, so that long ones take no more memory.

use crate::native::gif::Gif;
use crate::paint::{levels, Level};
use kpaint::files::Found;
use std::path::Path;
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;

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
            return Gif::open(bytes).map(Self::Gif);
        }
        let decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
        (decoder.is_animated() && decoder.num_frames() > 1).then(|| Self::WebP(decoder.into()))
    }

    /// The next frame as it is seen, from the start again after the last one.
    fn next(&mut self) -> Option<(Found, u32)> {
        match self {
            Self::Gif(gif) => gif.next(),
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
        let mut reel = Reel::open(THREE.to_vec()).unwrap();
        let (red, green, blue, white) = (0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFFFF_FFFF);
        let wanted = [([red, green], 50), ([red, blue], 10), ([white, green], 70)];
        for (px, ms) in wanted.iter().chain(&wanted) {
            let (found, stays) = reel.next().unwrap();
            assert_eq!((found.w, &found.px[..], stays), (2, &px[..], *ms), "{:x?}", found.px);
        }
    }

    #[test]
    fn still_pictures_are_no_film() {
        let still = &THREE[..25 + 8 + 10 + 5];
        assert!(Reel::open([still, b"\x3B"].concat()).is_none());
        assert!(Reel::open(b"RIFF".to_vec()).is_none());
    }
}
