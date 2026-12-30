//! The place behind the desktop's icons, and whether anything covers it.

use kit::sight::{covered_by, share_left, windows};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Asks the desktop for a window of its own behind the icons. It has no official name.
const MAKE_ROOM: u32 = 0x052C;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    pub area: RECT,
    /// The part below the bar.
    pub free: RECT,
}

impl Screen {
    pub fn size(&self) -> (u32, u32) {
        ((self.area.right - self.area.left) as u32, (self.area.bottom - self.area.top) as u32)
    }
}

/// The window behind the icons, once the desktop is there.
pub fn behind_icons() -> Option<HWND> {
    unsafe {
        let desktop = FindWindowW(w!("Progman"), None).ok()?;
        SendMessageTimeoutW(desktop, MAKE_ROOM, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        // The suite's own desktop has it inside, and so does Windows since 24H2.
        if let Ok(inside) = FindWindowExW(Some(desktop), None, w!("WorkerW"), None) {
            return Some(inside);
        }
        let with_icons = windows().into_iter().find(|window| FindWindowExW(Some(*window), None, w!("SHELLDLL_DefView"), None).is_ok())?;
        FindWindowExW(None, Some(with_icons), w!("WorkerW"), None).ok()
    }
}

pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            (*(list.0 as *mut Vec<Screen>)).push(Screen { area: info.rcMonitor, free: info.rcWork });
        }
        true.into()
    }
    let mut list: Vec<Screen> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

/// True while something fills a whole screen, like a game or a film.
#[cfg(not(test))]
pub fn is_busy() -> bool {
    kit::sight::stage().is_taken()
}

/// Tests run on a desktop of their own, whatever is going on in front.
#[cfg(test)]
pub fn is_busy() -> bool {
    tests::BUSY.load(std::sync::atomic::Ordering::Relaxed)
}

/// How much of each screen's free area shows the wallpaper, from 0 to 1.
pub fn uncovered(screens: &[Screen]) -> Vec<f32> {
    let covers: Vec<RECT> = windows().into_iter().filter_map(covered_by).collect();
    screens.iter().map(|screen| share_left(screen.free, &covers)).collect()
}

/// True if another program's wallpaper lies over this one.
pub fn is_buried(window: HWND) -> bool {
    let area = |window| {
        let mut area = RECT::default();
        let _ = unsafe { GetWindowRect(window, &mut area) };
        area
    };
    let own = area(window);
    let above = std::iter::successors(Some(window), |window| unsafe { GetWindow(*window, GW_HWNDPREV).ok() }).skip(1);
    above.filter(|other| unsafe { IsWindowVisible(*other) }.as_bool()).any(|other| {
        let other = area(other);
        other.left <= own.left && other.top <= own.top && other.right >= own.right && other.bottom >= own.bottom
    })
}

#[cfg(test)]
pub mod tests {
    pub static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
}
