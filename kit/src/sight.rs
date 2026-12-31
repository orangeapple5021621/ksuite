//! What can be seen of a window behind the others.

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What the suite's own desktop has written on its lowest window.
pub const OWN_DESKTOP: PCWSTR = w!("ksuite desktop");

/// Who has the screen right now.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stage {
    Free,
    /// A game or a film fills a screen.
    Taken,
    /// A game has a screen to itself, and anything else on it would disturb it.
    Exclusive,
    /// Windows was told that somebody gives a talk.
    Talk,
    /// Locked, or nobody signed in.
    Away,
}

impl Stage {
    pub fn is_taken(self) -> bool {
        matches!(self, Self::Taken | Self::Exclusive)
    }
}

pub fn stage() -> Stage {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN) => Stage::Exclusive,
        // Windows takes every desktop but Explorer's for a game.
        Ok(QUNS_BUSY) if is_desktop_ours() && !fills_a_screen(unsafe { GetForegroundWindow() }) => Stage::Free,
        Ok(QUNS_BUSY) => Stage::Taken,
        Ok(QUNS_PRESENTATION_MODE) => Stage::Talk,
        Ok(QUNS_NOT_PRESENT) | Err(_) => Stage::Away,
        Ok(_) => Stage::Free,
    }
}

/// Whether the desktop is the suite's own instead of Explorer's.
pub fn is_desktop_ours() -> bool {
    unsafe { !GetPropW(GetShellWindow(), OWN_DESKTOP).is_invalid() }
}

/// Whether the window lies over a whole screen, bars included. The desktop doesn't count.
pub fn fills_a_screen(window: HWND) -> bool {
    unsafe {
        let mut area = RECT::default();
        let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !IsWindowVisible(window).as_bool() || is_desktop_part(window) || GetWindowRect(window, &mut area).is_err() {
            return false;
        }
        let there = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool();
        let whole = screen.rcMonitor;
        there && area.left <= whole.left && area.top <= whole.top && area.right >= whole.right && area.bottom >= whole.bottom
    }
}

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

/// Which of the screens have a window in front that fills them, bars included.
pub fn taken(screens: &[RECT]) -> Vec<bool> {
    let meets = |a: &RECT, b: &RECT| a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    let is_extra = |window: &HWND| {
        let style = WINDOW_EX_STYLE(unsafe { GetWindowLongW(*window, GWL_EXSTYLE) } as u32);
        style.contains(WS_EX_NOACTIVATE) || style.contains(WS_EX_TOOLWINDOW)
    };
    let seen: Vec<(HWND, RECT)> = windows().into_iter().filter(|window| !is_extra(window)).filter_map(|window| Some((window, covered_by(window)?))).collect();
    let front = |screen| seen.iter().find(|(_, area)| meets(area, screen));
    screens.iter().map(|screen| front(screen).is_some_and(|(window, _)| fills_a_screen(*window))).collect()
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

/// Whether the window is the desktop, or belongs to the program that has it.
pub fn is_desktop_part(window: HWND) -> bool {
    window.is_invalid() || is_desktop(window) || (is_desktop_ours() && process_of(window) == process_of(unsafe { GetShellWindow() }))
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(window, &mut name) } as usize;
    matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

/// Where a window of another desktop keeps that one's number, counted from 1.
const HOME: PCWSTR = w!("ksuite home space");

/// The desktop a window is on, or None if it is in sight or was hidden by its own program.
pub fn desktop_of(window: HWND) -> Option<usize> {
    (unsafe { GetPropW(window, HOME) }.0 as usize).checked_sub(1)
}

/// Returns false for windows that take nothing from us, like those of an administrator.
pub fn set_desktop(window: HWND, space: Option<usize>) -> bool {
    match space {
        Some(space) => unsafe { SetPropW(window, HOME, Some(HANDLE((space + 1) as *mut _))) }.is_ok(),
        None => unsafe { RemovePropW(window, HOME) }.is_ok(),
    }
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
    fn a_desktop_is_no_game() {
        assert!(!fills_a_screen(unsafe { GetShellWindow() }));
        assert!(!fills_a_screen(HWND::default()));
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
