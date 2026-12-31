//! What is on the screens: one picture of all of them, and where the windows are in it.

use kit::Canvas;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A picture without anything see-through in it, except where a free shape was cut out.
#[derive(Clone, PartialEq, Debug)]
pub struct Shot {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Shot {
    /// The part of it that lies within `area`.
    pub fn cut(&self, area: RECT) -> Self {
        let area = both(area, RECT { left: 0, top: 0, right: self.w, bottom: self.h });
        if is_empty(area) {
            return Self { w: 0, h: 0, px: Vec::new() };
        }
        let columns = area.left as usize..area.right as usize;
        let px = (area.top..area.bottom).flat_map(|y| self.row(y)[columns.clone()].iter().copied()).collect();
        Self { w: area.right - area.left, h: area.bottom - area.top, px }
    }

    pub fn row(&self, y: i32) -> &[u32] {
        &self.px[(y * self.w) as usize..][..self.w as usize]
    }

    pub fn at(&self, x: i32, y: i32) -> u32 {
        if (0..self.w).contains(&x) && (0..self.h).contains(&y) { self.px[(y * self.w + x) as usize] } else { 0xFF00_0000 }
    }
}

/// All screens as one picture, and where its corner is.
pub struct Desk {
    pub x: i32,
    pub y: i32,
    pub shot: Shot,
}

impl Desk {
    pub fn take() -> Self {
        let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|which| unsafe { GetSystemMetrics(which) });
        let canvas = Canvas::exact(w, h);
        unsafe {
            let screen = GetDC(None);
            let _ = BitBlt(canvas.dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            ReleaseDC(None, screen);
            let _ = GdiFlush();
        }
        let px = canvas.pixels().iter().map(|p| p | 0xFF00_0000).collect();
        Self { x, y, shot: Shot { w, h, px } }
    }

    /// From places on the screen to places in the picture.
    pub fn inside(&self, area: RECT) -> RECT {
        moved(area, -self.x, -self.y)
    }

    /// Each screen, as a place in the picture.
    pub fn screens(&self) -> Vec<RECT> {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, area: *mut RECT, all: LPARAM) -> BOOL {
            (*(all.0 as *mut Vec<RECT>)).push(*area);
            true.into()
        }
        let mut all = Vec::<RECT>::new();
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut all as isize)) };
        all.into_iter().map(|area| self.inside(area)).collect()
    }
}

pub fn moved(area: RECT, x: i32, y: i32) -> RECT {
    RECT { left: area.left + x, top: area.top + y, right: area.right + x, bottom: area.bottom + y }
}

/// Where two areas lie over each other. Empty if they don't.
pub fn both(a: RECT, b: RECT) -> RECT {
    let (left, top) = (a.left.max(b.left), a.top.max(b.top));
    RECT { left, top, right: a.right.min(b.right).max(left), bottom: a.bottom.min(b.bottom).max(top) }
}

/// The smallest area that both fit in.
pub fn together(a: RECT, b: RECT) -> RECT {
    match (is_empty(a), is_empty(b)) {
        (true, _) => b,
        (_, true) => a,
        _ => RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) },
    }
}

pub fn has(area: RECT, at: POINT) -> bool {
    (area.left..area.right).contains(&at.x) && (area.top..area.bottom).contains(&at.y)
}

pub fn is_empty(area: RECT) -> bool {
    area.right <= area.left || area.bottom <= area.top
}

/// The windows that can be seen, from the front to the back, with where their frames are on the screen.
pub fn windows() -> Vec<(HWND, RECT)> {
    unsafe extern "system" fn add(window: HWND, all: LPARAM) -> BOOL {
        if let Some(area) = seen(window) {
            (*(all.0 as *mut Vec<(HWND, RECT)>)).push((window, area));
        }
        true.into()
    }
    let mut all = Vec::<(HWND, RECT)>::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut all as isize)) };
    all
}

/// Where this window is, or its whole screen if there is only the desktop.
pub fn place_of(window: HWND) -> RECT {
    let area = if window.is_invalid() || kit::sight::is_desktop_part(window) { None } else { unsafe { seen(window) } };
    let screen = area.map_or_else(kit::window::pointer, |area| POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 });
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(kit::window::monitor_at(screen), &mut about) };
    area.map(|area| both(area, about.rcMonitor)).filter(|area| !is_empty(*area)).unwrap_or(about.rcMonitor)
}

unsafe fn seen(window: HWND) -> Option<RECT> {
    if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
        return None;
    }
    // Signs and veils that let the mouse through are nothing that one points at.
    let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
    if cloaked != 0 || style.contains(WS_EX_TRANSPARENT) {
        return None;
    }
    let mut name = [0u16; 32];
    let count = GetClassNameW(window, &mut name) as usize;
    if ["Progman", "WorkerW"].contains(&String::from_utf16_lossy(&name[..count]).as_str()) {
        return None;
    }
    let mut area = RECT::default();
    if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut area).cast(), size_of::<RECT>() as u32).is_err() {
        GetWindowRect(window, &mut area).ok()?;
    }
    (area.right - area.left > 24 && area.bottom - area.top > 24).then_some(area)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn stripes(w: i32, h: i32) -> Shot {
        Shot { w, h, px: (0..w * h).map(|i| 0xFF00_0000 | i as u32).collect() }
    }

    #[test]
    fn a_part_is_cut_out() {
        let shot = stripes(10, 5);
        let part = shot.cut(RECT { left: 8, top: 3, right: 30, bottom: 30 });
        assert_eq!((part.w, part.h, part.px), (2, 2, vec![0xFF00_0000 | 38, 0xFF00_0000 | 39, 0xFF00_0000 | 48, 0xFF00_0000 | 49]));
        assert_eq!(shot.cut(RECT { left: 20, top: 0, right: 30, bottom: 5 }).w, 0);
        assert_eq!((shot.at(9, 4), shot.at(10, 4)), (0xFF00_0000 | 49, 0xFF00_0000));
    }

    #[test]
    fn areas_overlap_or_not() {
        let area = |left, top, right, bottom| RECT { left, top, right, bottom };
        assert_eq!(both(area(0, 0, 10, 10), area(5, -5, 20, 5)), area(5, 0, 10, 5));
        assert!(is_empty(both(area(0, 0, 10, 10), area(20, 0, 30, 5))) && has(area(0, 0, 10, 10), POINT { x: 0, y: 9 }) && !has(area(0, 0, 10, 10), POINT { x: 10, y: 9 }));
    }
}
