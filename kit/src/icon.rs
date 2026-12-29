//! Shell icons as sprites.

use crate::canvas::Sprite;
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The icon of a file, folder or `shell:AppsFolder\…` item, or None if it has none.
pub fn load(path: &str, size: i32) -> Option<Sprite> {
    image(path, size, SIIGBF_ICONONLY)
}

/// A preview of a picture or video file.
pub fn thumbnail(path: &str, size: i32) -> Option<Sprite> {
    image(path, size, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
}

/// The icon stored inside a program file, read without the shell to stay light.
pub fn of_program(path: &str, size: i32) -> Option<Sprite> {
    let mut name = [0u16; 260];
    let text: Vec<u16> = path.encode_utf16().collect();
    name.get_mut(..text.len()).filter(|n| !n.is_empty() && n.len() < 260)?.copy_from_slice(&text);
    let mut icons = [HICON::default()];
    unsafe {
        PrivateExtractIconsW(&name, 0, size, size, Some(&mut icons), None, 0);
        let sprite = drawn(icons[0]);
        let _ = DestroyIcon(icons[0]);
        sprite
    }
}

/// The icon a window shows for itself, usually a small one.
pub fn of_window(window: HWND) -> Option<Sprite> {
    let mut icon = 0;
    unsafe {
        SendMessageTimeoutW(window, WM_GETICON, WPARAM(ICON_BIG as usize), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut icon));
        if icon == 0 {
            icon = GetClassLongPtrW(window, GCLP_HICON);
        }
        drawn(HICON(icon as *mut _))
    }
}

unsafe fn drawn(icon: HICON) -> Option<Sprite> {
    let mut parts = ICONINFO::default();
    GetIconInfo(icon, &mut parts).ok()?;
    let mut sprite = read(parts.hbmColor);
    sprite.iter_mut().for_each(premultiply);
    let _ = DeleteObject(parts.hbmColor.into());
    let _ = DeleteObject(parts.hbmMask.into());
    sprite
}

fn image(path: &str, size: i32, kind: SIIGBF) -> Option<Sprite> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item.GetImage(SIZE { cx: size, cy: size }, kind).ok()?;
        let mut sprite = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        // Windows multiplies the alpha into some pictures and leaves it out of most icons.
        sprite.iter_mut().filter(|s| is_straight(s)).for_each(premultiply);
        sprite
    }
}

/// True if a colour is brighter than its alpha allows once the two are multiplied.
fn is_straight(s: &Sprite) -> bool {
    s.px.iter().any(|p| [16, 8, 0].iter().any(|shift| (p >> shift & 255) > (p >> 24) + 1))
}

fn premultiply(s: &mut Sprite) {
    for p in &mut s.px {
        let a = *p >> 24;
        *p = [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((*p >> shift & 255) * a + 127) / 255);
    }
}

/// # Safety
/// `bitmap` has to be a bitmap.
pub unsafe fn read(bitmap: HBITMAP) -> Option<Sprite> {
    let mut shape = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    GetObjectW(bitmap.into(), size, Some(&mut shape as *mut _ as *mut _));
    let (w, h) = (shape.bmWidth, shape.bmHeight.abs());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut info = BITMAPINFO {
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
    let mut px = vec![0u32; (w * h) as usize];
    let dc = CreateCompatibleDC(None);
    GetDIBits(dc, bitmap, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut info, DIB_RGB_COLORS);
    let _ = DeleteDC(dc);
    if px.iter().all(|p| p >> 24 == 0) {
        px.iter_mut().for_each(|p| *p |= 0xFF00_0000);
    }
    let side = w.max(h) as usize;
    let mut square = vec![0u32; side * side];
    let (ox, oy) = ((side - w as usize) / 2, (side - h as usize) / 2);
    for y in 0..h as usize {
        let from = y * w as usize;
        square[(y + oy) * side + ox..][..w as usize].copy_from_slice(&px[from..from + w as usize]);
    }
    Some(Sprite::new(side, square))
}

/// Resizes to `size` without cropping anything.
pub fn fill_square(s: &Sprite, size: usize) -> Sprite {
    resample(s, s.size as f32 / 2.0, s.size as f32 / 2.0, s.size as f32, size)
}

/// Crops empty borders and resizes to `size`, so every icon looks equally large.
pub fn normalise(s: &Sprite, size: usize) -> Sprite {
    let side = s.size;
    let (mut x0, mut y0, mut x1, mut y1) = (side, side, 0, 0);
    for y in 0..side {
        for x in 0..side {
            if s.px[y * side + x] >> 24 > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    if x1 <= x0 {
        return Sprite::new(size, vec![0; size * size]);
    }
    let extent = (x1 - x0).max(y1 - y0) as f32;
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    resample(s, cx, cy, extent, size)
}

/// Scales the square of side `extent` around `cx`, `cy` to `size` pixels.
fn resample(s: &Sprite, cx: f32, cy: f32, extent: f32, size: usize) -> Sprite {
    let ratio = extent / size as f32;
    let samples = (ratio.ceil() as usize * 2).clamp(2, 8);
    let mut px = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0f32; 4];
            for i in 0..samples * samples {
                let (sx, sy) = ((i % samples) as f32 + 0.5, (i / samples) as f32 + 0.5);
                let u = cx + ((x as f32 + sx / samples as f32) - size as f32 / 2.0) * ratio - 0.5;
                let v = cy + ((y as f32 + sy / samples as f32) - size as f32 / 2.0) * ratio - 0.5;
                add_sample(s, u, v, &mut sum);
            }
            let n = (samples * samples) as f32;
            px.push(sum.iter().rev().fold(0, |p, c| p << 8 | (c / n + 0.5) as u32));
        }
    }
    Sprite::new(size, px)
}

fn add_sample(s: &Sprite, u: f32, v: f32, sum: &mut [f32; 4]) {
    let (ui, vi) = (u.floor(), v.floor());
    let (fu, fv) = (u - ui, v - vi);
    for (dx, dy, weight) in
        [(0, 0, (1.0 - fu) * (1.0 - fv)), (1, 0, fu * (1.0 - fv)), (0, 1, (1.0 - fu) * fv), (1, 1, fu * fv)]
    {
        let (x, y) = (ui as i32 + dx, vi as i32 + dy);
        if x < 0 || y < 0 || x >= s.size as i32 || y >= s.size as i32 {
            continue;
        }
        let p = s.px[y as usize * s.size + x as usize];
        for (channel, total) in sum.iter_mut().enumerate() {
            *total += (p >> (channel * 8) & 255) as f32 * weight;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    #[test]
    fn soft_edges_never_glow() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for file in ["explorer.exe", "System32", "System32\\shell32.dll"] {
            for size in [20, 72, 256] {
                let icon = load(&format!("C:\\Windows\\{file}"), size).unwrap();
                assert!(icon.px.iter().any(|p| p >> 24 > 0), "{file} is empty");
                assert!(!is_straight(&icon), "{file} glows at {size}");
            }
        }
    }
}
