//! What can be seen of a window behind the others.

use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Whether other windows hide all of this one, like a game over the whole screen does.
pub fn is_covered(window: HWND) -> bool {
    let Some(area) = covered_by(window) else { return false };
    // Overlays lie on top of everything and draw see-through without saying so.
    let is_overlay = |window: &HWND| {
        let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(*window, GWL_EXSTYLE) } as u32);
        style.contains(WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP)
    };
    let above: Vec<RECT> = windows().into_iter().take_while(|other| *other != window).filter(|other| !is_overlay(other)).filter_map(covered_by).collect();
    share_left(area, &above) == 0.0
}

/// How much of the area the covers leave free, from 0 to 1.
pub fn share_left(area: RECT, covers: &[RECT]) -> f32 {
    let size = |r: &RECT| (r.right - r.left) as f32 * (r.bottom - r.top) as f32;
    unsafe {
        let left = CreateRectRgnIndirect(&area);
        for cover in covers {
            let cover = CreateRectRgnIndirect(cover);
            CombineRgn(Some(left), Some(left), Some(cover), RGN_DIFF);
            let _ = DeleteObject(cover.into());
        }
        let length = GetRegionData(left, 0, None);
        let mut data = vec![0u32; (length as usize).div_ceil(4)];
        let head = data.as_mut_ptr().cast::<RGNDATA>();
        let read = GetRegionData(left, length, Some(head));
        let _ = DeleteObject(left.into());
        if read == 0 || data.len() * 4 < size_of::<RGNDATAHEADER>() {
            return 1.0;
        }
        let parts = std::slice::from_raw_parts((&raw const (*head).Buffer).cast::<RECT>(), (*head).rdh.nCount as usize);
        parts.iter().map(size).sum::<f32>() / size(&area).max(1.0)
    }
}

/// Where a window hides what is behind it, if it does.
pub fn covered_by(window: HWND) -> Option<RECT> {
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || style.contains(WS_EX_TRANSPARENT) || is_desktop(window) {
            return None;
        }
        if style.contains(WS_EX_LAYERED) {
            let (mut alpha, mut flags) = (0, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
            GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)).ok()?;
            (alpha == 255 && !flags.contains(LWA_COLORKEY)).then_some(())?;
        }
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut hidden).cast(), 4);
        (hidden == 0).then_some(())?;
        let mut area = RECT::default();
        DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut area).cast(), size_of::<RECT>() as u32).ok()?;
        Some(area)
    }
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(window, &mut name) } as usize;
    matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

/// Every window, from the front to the back.
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HWND>)).push(window);
        true.into()
    }
    let mut list: Vec<HWND> = Vec::with_capacity(256);
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) };
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn covers_are_counted_once() {
        let screen = area(100, 0, 200, 100);
        assert_eq!(share_left(screen, &[]), 1.0);
        assert_eq!(share_left(screen, &[area(0, 0, 150, 100)]), 0.5);
        assert_eq!(share_left(screen, &[area(0, 0, 150, 100), area(100, 0, 150, 100), area(150, 0, 200, 50)]), 0.25);
        assert_eq!(share_left(screen, &[area(-9, -9, 999, 999)]), 0.0);
        assert_eq!(share_left(screen, &[area(300, 0, 400, 100)]), 1.0);
    }
}
