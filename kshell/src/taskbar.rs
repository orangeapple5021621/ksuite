//! Keeps Windows' own taskbar out of sight while the bar runs.

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Hides the taskbar and keeps hiding it, the moment Windows tries to show it again.
pub fn banish() {
    in_the_background(give_back_its_space);
    let mut explorer = 0;
    unsafe {
        let Ok(taskbar) = FindWindowW(w!("Shell_TrayWnd"), None) else { return };
        GetWindowThreadProcessId(taskbar, Some(&mut explorer));
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(shown), explorer, 0, WINEVENT_OUTOFCONTEXT);
    }
    hide();
}

/// Called now and then as well, in case Windows never announced the taskbar.
pub fn hide() {
    each(|taskbar| {
        if unsafe { IsWindowVisible(taskbar) }.as_bool() {
            let _ = unsafe { ShowWindowAsync(taskbar, SW_HIDE) };
        }
    });
}

pub fn show() {
    each(|taskbar| _ = unsafe { ShowWindowAsync(taskbar, SW_SHOWNOACTIVATE) });
}

/// Called now and then: whoever restarts Explorer or changes its settings may bring back the empty strip.
pub fn keep_its_space_free() {
    /// If that is not enough, somebody else wants the strip.
    const PATIENCE: u32 = 5;
    static TRIES: AtomicU32 = AtomicU32::new(0);
    let mut is_taken = false;
    each(|taskbar| is_taken |= takes_space(taskbar));
    if !is_taken {
        TRIES.store(0, Relaxed);
    } else if TRIES.fetch_add(1, Relaxed) < PATIENCE {
        in_the_background(|| {
            // Windows may believe that it hides already. Only a change makes it measure the screen again.
            set_state(0);
            give_back_its_space();
        });
    }
}

/// Explorer answers these questions, and it may be busy.
fn in_the_background(action: fn()) {
    let _ = std::thread::Builder::new().name("taskbar".into()).stack_size(64 * 1024).spawn(action);
}

/// Whether maximised windows stop above `taskbar`.
fn takes_space(taskbar: HWND) -> bool {
    let (mut area, mut screen) = (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
    let is_known = unsafe { GetWindowRect(taskbar, &mut area).is_ok() && GetMonitorInfoW(MonitorFromWindow(taskbar, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool() };
    is_known && is_kept_for(area, screen.rcMonitor, screen.rcWork)
}

fn is_kept_for(taskbar: RECT, screen: RECT, free: RECT) -> bool {
    let height = taskbar.bottom - taskbar.top;
    height > 0 && screen.bottom - free.bottom >= height
}

/// Lets other windows use the bottom of the screen, which only an auto-hiding taskbar does.
fn give_back_its_space() {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    if unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32 & ABS_AUTOHIDE == 0 {
        set_state(ABS_AUTOHIDE);
    }
}

fn set_state(state: u32) {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, lParam: LPARAM(state as isize), ..Default::default() };
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

unsafe extern "system" fn shown(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    let mut class = [0; 32];
    let length = if object == OBJID_WINDOW.0 { GetClassNameW(window, &mut class) } else { 0 };
    let class = &class[..length.max(0) as usize];
    if [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")].iter().any(|taskbar| taskbar.as_wide() == class) {
        hide();
    }
}

/// The main taskbar and the ones on other screens.
fn each(mut action: impl FnMut(HWND)) {
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(taskbar) = unsafe { FindWindowExW(None, last, class, None) } {
            action(taskbar);
            last = Some(taskbar);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_strip_of_the_taskbar_counts() {
        let rect = |top, bottom| RECT { left: 0, top, right: 1920, bottom };
        let (screen, resting, hidden) = (rect(0, 1080), rect(1032, 1080), rect(1078, 1126));
        assert!(is_kept_for(resting, screen, rect(36, 1032)));
        assert!(is_kept_for(hidden, screen, rect(36, 1032)), "Windows says that it hides and keeps the strip");
        assert!(!is_kept_for(hidden, screen, rect(36, 1080)));
        assert!(!is_kept_for(hidden, screen, rect(36, 1060)), "a small bar of another program");
        assert!(!is_kept_for(RECT::default(), screen, rect(36, 1080)), "a taskbar that is not there yet");
    }
}
