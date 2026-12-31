//! Pictures as cameras send them: the brightness of each pixel, then two colours for every four.

use kit::film::{Lie, VIDEO};
use windows::core::Result;
use windows::Win32::Media::MediaFoundation::*;

/// How the numbers of a picture become colours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colours {
    is_full: bool,
    is_wide: bool,
}

impl Colours {
    pub fn of(reader: &IMFSourceReader, tall: i32) -> Result<Self> {
        let about = unsafe { reader.GetCurrentMediaType(VIDEO)? };
        let told = |key| unsafe { about.GetUINT32(key) }.unwrap_or(0) as i32;
        let is_wide = match told(&MF_MT_YUV_MATRIX) {
            matrix if matrix == MFVideoTransferMatrix_BT709.0 => true,
            matrix if matrix == MFVideoTransferMatrix_BT601.0 => false,
            _ => tall >= 720,
        };
        Ok(Self { is_full: told(&MF_MT_VIDEO_NOMINAL_RANGE) == MFNominalRange_0_255.0, is_wide })
    }

    /// What brightness is multiplied by, then red by its own number, green by both, and blue by its own. All in 65536ths.
    fn parts(self) -> [i32; 5] {
        let parts = if self.is_wide { [1.0, 1.5748, -0.1873, -0.4681, 1.8556] } else { [1.0, 1.402, -0.3441, -0.7141, 1.772] };
        let (light, colour) = if self.is_full { (1.0, 1.0) } else { (255.0 / 219.0, 255.0 / 224.0) };
        [parts[0] * light, parts[1] * colour, parts[2] * colour, parts[3] * colour, parts[4] * colour].map(|part| (part * 65536.0) as i32)
    }
}

/// A picture that is still in the camera's own memory.
pub struct Frame<'a> {
    pub bytes: &'a [u8],
    pub lie: Lie,
    pub colours: Colours,
}

#[derive(Clone, Default)]
pub struct Sight {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// Where to look for a pixel: at two places, and how much the second counts, in 256ths.
fn places(from: usize, to: usize) -> Vec<(usize, usize, i32)> {
    let step = from as f32 / to as f32;
    (0..to)
        .map(|i| {
            if step >= 1.0 {
                let first = (i as f32 * step) as usize;
                (first.min(from - 1), (first + (step / 2.0) as usize).min(from - 1), 128)
            } else {
                let at = ((i as f32 + 0.5) * step - 0.5).max(0.0);
                (at as usize, (at as usize + 1).min(from - 1), (at.fract() * 256.0) as i32)
            }
        })
        .collect()
}

impl Frame<'_> {
    pub fn size(&self) -> (usize, usize) {
        (self.lie.size.0 as usize, self.lie.size.1 as usize)
    }

    fn is_whole(&self) -> bool {
        self.lie.pitch > 0 && self.bytes.len() >= self.lie.pitch as usize * self.lie.rows as usize * 3 / 2
    }

    /// The largest size with this shape that fits.
    pub fn fitted(&self, room: (usize, usize)) -> (usize, usize) {
        let (w, h) = self.size();
        let by = (room.0 as f32 / w as f32).min(room.1 as f32 / h as f32);
        (((w as f32 * by) as usize).max(1), ((h as f32 * by) as usize).max(1))
    }

    /// The picture in any size.
    pub fn seen(&self, (w, h): (usize, usize)) -> Sight {
        let (from_w, from_h) = self.size();
        if !self.is_whole() {
            return Sight { w, h, px: vec![0xFF00_0000; w * h] };
        }
        let pitch = self.lie.pitch as usize;
        let (lights, tints) = self.bytes.split_at(pitch * self.lie.rows as usize);
        let [light, red, green_u, green_v, blue] = self.colours.parts();
        let black = if self.colours.is_full { 0 } else { 16 };
        let columns = places(from_w, w);
        let mut px = Vec::with_capacity(w * h);
        for (a, b, down) in places(from_h, h) {
            let (upper, lower, tints) = (&lights[a * pitch..][..from_w], &lights[b * pitch..][..from_w], &tints[a / 2 * pitch..][..from_w / 2 * 2]);
            px.extend(columns.iter().map(|&(a, b, over)| {
                let across = |row: &[u8]| row[a] as i32 * (256 - over) + row[b] as i32 * over;
                let bright = ((across(upper) * (256 - down) + across(lower) * down) >> 8) - black * 256;
                let at = (a / 2 * 2).min(tints.len() - 2);
                let (u, v) = (tints[at] as i32 - 128, tints[at + 1] as i32 - 128);
                let bright = (bright * (light >> 8)) + (1 << 15);
                let part = |sum: i32| (sum >> 16).clamp(0, 255) as u32;
                0xFF00_0000 | part(bright + v * red) << 16 | part(bright + u * green_u + v * green_v) << 8 | part(bright + u * blue)
            }));
        }
        Sight { w, h, px }
    }

    /// Reads a QR code that is held into the camera.
    pub fn code(&self) -> Option<String> {
        const ROOM: usize = 900;
        if !self.is_whole() {
            return None;
        }
        let ((from_w, from_h), (w, h)) = (self.size(), self.fitted((ROOM.min(self.size().0), ROOM)));
        let pitch = self.lie.pitch as usize;
        let mut picture = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| self.bytes[y * from_h / h * pitch + x * from_w / w]);
        picture.detect_grids().iter().filter_map(|code| Some(code.decode().ok()?.1)).find(|text| !text.trim().is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(size: (i32, i32), [y, u, v]: [u8; 3]) -> Vec<u8> {
        let count = (size.0 * size.1) as usize;
        [vec![y; count], [u, v].repeat(count / 4)].concat()
    }

    #[test]
    fn colours_come_out_right() {
        let wide = Colours { is_full: false, is_wide: true };
        let lie = Lie { size: (16, 8), rows: 8, pitch: 16 };
        for (sent, wanted) in [([235, 128, 128], 0xFFFFFF), ([16, 128, 128], 0x000000), ([126, 128, 128], 0x808080), ([63, 102, 240], 0xFF0000), ([173, 42, 26], 0x00FF00), ([32, 240, 118], 0x0000FF)] {
            let bytes = plain(lie.size, sent);
            for size in [(16, 8), (5, 3), (40, 20)] {
                let seen = Frame { bytes: &bytes, lie, colours: wide }.seen(size);
                assert_eq!(seen.px.len(), size.0 * size.1);
                for px in seen.px {
                    let near = (0..3).all(|part| ((px >> (part * 8) & 255) as i32 - (wanted >> (part * 8) & 255)).abs() <= 3);
                    assert!(near, "{px:X}, not {wanted:X}");
                }
            }
        }
    }

    #[test]
    fn shapes_stay_when_the_window_changes() {
        let frame = |size| Frame { bytes: &[], lie: Lie { size, rows: size.1, pitch: size.0 }, colours: Colours { is_full: true, is_wide: false } };
        assert_eq!(frame((1920, 1080)).fitted((960, 900)), (960, 540));
        assert_eq!(frame((640, 480)).fitted((2000, 960)), (1280, 960));
        // Half a picture is a black one, not a crash.
        assert_eq!(frame((640, 480)).seen((4, 3)).px, [0xFF00_0000; 12]);
        assert!(frame((640, 480)).code().is_none());
    }

    #[test]
    fn places_never_leave_the_picture() {
        for (from, to) in [(1080, 1), (1080, 333), (100, 100), (100, 777), (1, 9)] {
            assert!(places(from, to).iter().all(|(a, b, over)| *a < from && *b < from && (0..=256).contains(over)), "{from} {to}");
        }
    }
}
