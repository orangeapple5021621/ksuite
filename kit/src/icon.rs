//! Shell icons as sprites.

use crate::canvas::Sprite;
use crate::{dress, link};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The icon of a file, folder or `shell:AppsFolder\…` item, or None if it has none.
pub fn load(path: &str, size: i32) -> Option<Sprite> {
    const SMALL: i32 = 48;
    let target = path.to_ascii_lowercase().ends_with(".lnk").then(|| link::program(Path::new(path))).flatten();
    if let Some(own) = dress::picture(target.as_deref().unwrap_or(path), size) {
        return Some(own);
    }
    let icon = image(path, size, SIIGBF_ICONONLY)?;
    if size <= SMALL || !is_framed(&icon) {
        return Some(icon);
    }
    Some(fill_square(&image(path, SMALL, SIIGBF_ICONONLY)?, size as usize))
}

/// Windows puts an icon it only has in small into the middle of a large empty frame.
fn is_framed(s: &Sprite) -> bool {
    const LINE: usize = 8;
    let whole = (0, 0, s.size, s.size);
    let Some((x0, y0, x1, y1)) = bounds(s, whole) else { return false };
    if x1 - x0 < s.size * 9 / 10 || y1 - y0 < s.size * 9 / 10 {
        return false;
    }
    bounds(s, (x0 + LINE, y0 + LINE, x1 - LINE, y1 - LINE)).is_some_and(|(x0, y0, x1, y1)| (x1 - x0).max(y1 - y0) < s.size * 3 / 10)
}

/// A preview of a picture or video file.
pub fn thumbnail(path: &str, size: i32) -> Option<Sprite> {
    image(path, size, SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK)
}

/// The icon stored inside a program file, read without the shell to stay light.
pub fn of_program(path: &str, size: i32) -> Option<Sprite> {
    dress::picture(path, size).or_else(|| first_in(path, size))
}

/// The first icon in a file, also in one of the suite's programs that shows itself with another.
pub fn first_in(path: &str, size: i32) -> Option<Sprite> {
    extracted(path, 0, size)
}

/// The icon with this number in a file of Windows.
pub fn in_file(path: &str, number: u16, size: i32) -> Option<Sprite> {
    extracted(path, -(number as i32), size)
}

/// The icon that all files with this ending have by now. `load` shows the one of before for as long as a program runs.
/// None if it is not simply in a file.
pub fn of_ending(ending: &str, size: i32) -> Option<Sprite> {
    let (mut place, mut length) = ([0u16; 300], 300);
    let asked = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_DEFAULTICON, &HSTRING::from(ending), None, Some(PWSTR(place.as_mut_ptr())), &mut length) };
    let place = String::from_utf16_lossy(place.get(..length.saturating_sub(1) as usize).filter(|_| asked.is_ok())?);
    let numbered = place.rsplit_once(',').and_then(|(file, which)| Some((file, which.trim().parse().ok()?)));
    let (file, which) = numbered.unwrap_or((&place, 0));
    let is_plain = !file.starts_with('@') && !file.contains('%');
    let drawn = |size| extracted(file.trim_matches('"'), which, size);
    // Between its usual sizes Windows would enlarge a small one.
    match size {
        _ if !is_plain => None,
        ..=48 => drawn(size),
        _ => drawn(256).map(|large| resample(&large, 128.0, 128.0, 256.0, size as usize)),
    }
}

/// `which` counts from the first one, or is a number of its own if it is negative.
fn extracted(path: &str, which: i32, size: i32) -> Option<Sprite> {
    let mut name = [0u16; 260];
    let text: Vec<u16> = path.encode_utf16().collect();
    name.get_mut(..text.len()).filter(|n| !n.is_empty() && n.len() < 260)?.copy_from_slice(&text);
    let mut icons = [HICON::default()];
    unsafe {
        PrivateExtractIconsW(&name, which, size, size, Some(&mut icons), None, 0);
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

/// Makes an icon that Windows can show.
pub fn handle(picture: &Sprite) -> Option<HICON> {
    let side = picture.size as i32;
    let straight: Vec<u32> = picture.px.iter().map(|p| match p >> 24 {
        0 => 0,
        a => [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((*p >> shift & 255) * 255 / a).min(255)),
    }).collect();
    unsafe {
        let colour = CreateBitmap(side, side, 1, 32, Some(straight.as_ptr() as *const _));
        let mask = CreateBitmap(side, side, 1, 1, None);
        let icon = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmColor: colour, hbmMask: mask, ..Default::default() });
        let _ = DeleteObject(colour.into());
        let _ = DeleteObject(mask.into());
        icon.ok()
    }
}

/// An icon that some program holds. The handle works in all of them.
pub fn of_handle(icon: HICON) -> Option<Sprite> {
    unsafe { drawn(icon) }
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
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).or_else(|gone| if is_in_archive(path) { of_kind(path) } else { Err(gone) }).ok()?;
        let bitmap = patiently(|| item.GetImage(SIZE { cx: size, cy: size }, kind)).ok()?;
        let mut sprite = read(bitmap);
        let _ = DeleteObject(bitmap.into());
        // Windows multiplies the alpha into some pictures and leaves it out of most icons.
        sprite.iter_mut().filter(|s| is_straight(s)).for_each(premultiply);
        sprite
    }
}

/// While one thread gets the first icon of a program, Windows tells all others that theirs is not ready yet.
fn patiently<T>(get: impl Fn() -> Result<T>) -> Result<T> {
    const TRIES: usize = 40;
    const E_PENDING: HRESULT = HRESULT(0x8000000A_u32 as i32);
    let is_pending = |answer: &Result<T>| answer.as_ref().is_err_and(|error| error.code() == E_PENDING);
    for _ in 0..TRIES {
        let answer = get();
        if !is_pending(&answer) {
            return answer;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    get()
}

fn is_in_archive(path: &str) -> bool {
    Path::new(path).ancestors().skip(1).any(Path::is_file)
}

/// A file that is not on the disk itself, for the icon of its kind.
unsafe fn of_kind(path: &str) -> Result<IShellItemImageFactory> {
    let name = HSTRING::from(path.rsplit('\\').next().unwrap_or(path));
    let list = SHSimpleIDListFromPath(&name);
    let item = SHCreateItemFromIDList(list);
    ILFree(Some(list));
    item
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
    let Some((x0, y0, x1, y1)) = bounds(s, (0, 0, s.size, s.size)) else {
        return Sprite::new(size, vec![0; size * size]);
    };
    let extent = (x1 - x0).max(y1 - y0) as f32;
    let (cx, cy) = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
    resample(s, cx, cy, extent, size)
}

/// What can be seen inside `area`, both as left, top, right and bottom.
fn bounds(s: &Sprite, area: (usize, usize, usize, usize)) -> Option<(usize, usize, usize, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (s.size, s.size, 0, 0);
    for y in area.1..area.3 {
        for x in area.0..area.2 {
            if s.px[y * s.size + x] >> 24 > 24 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
            }
        }
    }
    (x1 > x0).then_some((x0, y0, x1, y1))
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
    fn a_small_icon_in_a_frame_is_noticed() {
        let picture = |frame: bool, inside: usize| {
            let from = (256 - inside) / 2;
            let is_seen = |i: usize| {
                let (x, y) = (i % 256, i / 256);
                let is_edge = [x, y].iter().any(|at| *at == 0 || *at == 255);
                is_edge && frame || [x, y].iter().all(|at| (from..from + inside).contains(at))
            };
            Sprite::new(256, (0..256 * 256).map(|i| if is_seen(i) { 0xFF00_0000 } else { 0 }).collect())
        };
        assert!(is_framed(&picture(true, 48)));
        assert!(!is_framed(&picture(false, 48)) && !is_framed(&picture(true, 200)) && !is_framed(&picture(false, 256)));
    }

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

    #[test]
    fn a_kind_has_the_icon_of_its_files() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        for size in [16, 32, 48, 72, 96] {
            let (kind, file) = (of_ending(".dll", size).unwrap(), load(r"C:\Windows\System32\shell32.dll", size).unwrap());
            assert!(!is_straight(&kind) && kind.size == file.size);
            let far = |a: &u32, b: &u32| [0, 8, 16, 24].map(|shift| (a >> shift & 255).abs_diff(b >> shift & 255)).into_iter().max().unwrap_or(0) as usize;
            let apart: usize = kind.px.iter().zip(&file.px).map(|(a, b)| far(a, b)).sum();
            assert!(apart / kind.px.len() < 8, "{size}: {}", apart / kind.px.len());
        }
        assert!(of_ending(".no such kind", 32).is_some() && of_ending("", 32).is_none());
    }
}
