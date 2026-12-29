//! Reads the cursor currently on screen, whatever app set it.

use windows::core::Result;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Sprite {
    pub width: u32,
    pub height: u32,
    pub hotspot: (f32, f32),
    /// Premultiplied BGRA.
    pub pixels: Vec<u8>,
    /// Width of a square with the same visible area.
    pub solid_width: f32,
}

/// Position and handle, or `None` while the cursor is hidden (games, touch, lock screen).
pub fn current() -> Option<(f32, f32, HCURSOR)> {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    unsafe { GetCursorInfo(&mut info) }.ok()?;
    (info.flags == CURSOR_SHOWING && !info.hCursor.is_invalid())
        .then_some((info.ptScreenPos.x as f32, info.ptScreenPos.y as f32, info.hCursor))
}

pub fn load(cursor: HCURSOR) -> Result<Sprite> {
    unsafe {
        let mut info = ICONINFO::default();
        GetIconInfo(cursor.into(), &mut info)?;
        let mask = read_bitmap(info.hbmMask);
        let color = (!info.hbmColor.is_invalid()).then(|| read_bitmap(info.hbmColor));
        let _ = DeleteObject(info.hbmMask.into());
        let _ = DeleteObject(info.hbmColor.into());

        let (width, height, mut pixels) = match color {
            Some((w, h, color)) => (w, h, from_color(color, &mask.2)),
            None => (mask.0, mask.1 / 2, from_mask(&mask.2)),
        };
        for p in pixels.chunks_exact_mut(4) {
            let alpha = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = (*c as u32 * alpha / 255) as u8);
        }
        let area: f32 = pixels.chunks_exact(4).map(|p| p[3] as f32 / 255.0).sum();
        Ok(Sprite {
            width,
            height,
            hotspot: (info.xHotspot as f32, info.yHotspot as f32),
            pixels,
            solid_width: area.sqrt().max(3.0),
        })
    }
}

const INVERTED: [u8; 4] = [128, 128, 128, 255];

fn from_color(mut color: Vec<u8>, mask: &[u8]) -> Vec<u8> {
    if color.chunks_exact(4).any(|p| p[3] != 0) {
        return color;
    }
    for (p, m) in color.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
        if m[0] == 0 {
            p[3] = 255;
        } else if p[..3] != [0, 0, 0] {
            p.copy_from_slice(&INVERTED);
        }
    }
    color
}

/// Old two-colour cursors stack an AND mask on top of an XOR mask.
fn from_mask(mask: &[u8]) -> Vec<u8> {
    let (and, xor) = mask.split_at(mask.len() / 2);
    and.chunks_exact(4)
        .zip(xor.chunks_exact(4))
        .flat_map(|(and, xor)| match (and[0] != 0, xor[0] != 0) {
            (false, false) => [0, 0, 0, 255],
            (false, true) => [255; 4],
            (true, false) => [0; 4],
            (true, true) => INVERTED,
        })
        .collect()
}

unsafe fn read_bitmap(bitmap: HBITMAP) -> (u32, u32, Vec<u8>) {
    let mut shape = BITMAP::default();
    GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut shape as *mut _ as *mut _));
    let (w, h) = (shape.bmWidth, shape.bmHeight);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = GetDC(None);
    GetDIBits(dc, bitmap, 0, h as u32, Some(pixels.as_mut_ptr() as *mut _), &mut header, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    (w as u32, h as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_system_cursor_loads() {
        for id in [IDC_ARROW, IDC_IBEAM, IDC_HAND, IDC_WAIT, IDC_CROSS, IDC_SIZEALL, IDC_NO] {
            let sprite = load(unsafe { LoadCursorW(None, id) }.unwrap()).unwrap();
            assert_eq!(sprite.pixels.len(), (sprite.width * sprite.height * 4) as usize);
            assert!(sprite.solid_width > 3.0);
        }
    }

    #[test]
    fn two_colour_cursor_decodes() {
        let px = |v: u8| [v, v, v, 0];
        let mask = [px(0), px(0), px(255), px(255), px(0), px(255), px(0), px(255)].concat();
        let expected = [[0, 0, 0, 255], [255; 4], [0; 4], INVERTED].concat();
        assert_eq!(from_mask(&mask), expected);
    }
}
