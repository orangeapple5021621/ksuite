//! Looks at the screens, and at where the windows are.

use crate::grab::{both, is_empty, moved, Desk, Screen, Shot};
use kit::Canvas;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// All screens at once. Here they are one large place.
pub fn desks() -> windows::core::Result<Vec<Desk>> {
    Ok(vec![all()])
}

pub fn whole() -> Option<Desk> {
    Some(all())
}

fn all() -> Desk {
    let [x, y, w, h] = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN].map(|which| unsafe { GetSystemMetrics(which) });
    let canvas = Canvas::exact(w, h);
    unsafe {
        let screen = GetDC(None);
        let _ = BitBlt(canvas.dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
        ReleaseDC(None, screen);
        let _ = GdiFlush();
    }
    let px = canvas.pixels().iter().map(|p| p | 0xFF00_0000).collect();
    let screen = |area: RECT| {
        let middle = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
        Screen { area: moved(area, -x, -y), scale: kit::scale::of_monitor(kit::window::monitor_at(middle)) }
    };
    Desk { x, y, shot: Shot { w, h, px }, screens: kit::window::screens().into_iter().map(screen).collect() }
}

/// Only this window, or its whole screen if there is only the desktop.
pub fn picture_of(window: HWND) -> Shot {
    let area = place_of(window);
    if kit::sight::stage() == kit::sight::Stage::Exclusive {
        if let Ok(shot) = crate::with_com(|| crate::native::eye::still(kit::window::monitor_at(POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 }))) {
            return shot;
        }
    }
    let desk = all();
    desk.shot.cut(desk.inside(area))
}

/// The screen of a game that would be thrown off it by any window, as all of it has to be taken at once.
pub fn untouchable() -> Option<Shot> {
    if kit::sight::stage() != kit::sight::Stage::Exclusive {
        return None;
    }
    crate::with_com(|| crate::native::eye::still(kit::window::monitor_at(kit::window::pointer()))).ok()
}

/// How round Windows draws the corners of a window, on a screen at 100 %.
pub fn corners(window: HWND) -> f32 {
    let mut chosen = DWMWCP_DEFAULT;
    unsafe {
        let is_framed = WINDOW_STYLE(GetWindowLongW(window, GWL_STYLE) as u32).contains(WS_THICKFRAME);
        let _ = DwmGetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw mut chosen).cast(), 4);
        match chosen {
            _ if IsZoomed(window).as_bool() => 0.0,
            DWMWCP_ROUND => 8.0,
            DWMWCP_ROUNDSMALL => 4.0,
            DWMWCP_DEFAULT if is_framed => 8.0,
            _ => 0.0,
        }
    }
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
