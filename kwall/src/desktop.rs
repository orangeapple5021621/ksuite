//! The place behind the desktop's icons, and whether anything covers it.

use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
#[cfg(not(test))]
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN};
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
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN))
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

fn share_left(area: RECT, covers: &[RECT]) -> f32 {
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
fn covered_by(window: HWND) -> Option<RECT> {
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

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(window, &mut name) } as usize;
    matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

fn windows() -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HWND>)).push(window);
        true.into()
    }
    let mut list: Vec<HWND> = Vec::with_capacity(256);
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) };
    list
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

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
