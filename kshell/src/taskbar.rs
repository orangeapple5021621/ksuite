//! Keeps Windows' own taskbar out of sight while the bar runs.

use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Hides the taskbar and keeps hiding it, the moment Windows tries to show it again.
pub fn banish() {
    let _ = std::thread::Builder::new().name("taskbar".into()).stack_size(64 * 1024).spawn(give_back_its_space);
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

/// Lets other windows use the bottom of the screen, which only an auto-hiding taskbar does.
fn give_back_its_space() {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    unsafe {
        if SHAppBarMessage(ABM_GETSTATE, &mut data) as u32 & ABS_AUTOHIDE == 0 {
            data.lParam = LPARAM(ABS_AUTOHIDE as isize);
            SHAppBarMessage(ABM_SETSTATE, &mut data);
        }
    }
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
fn each(action: impl Fn(HWND)) {
    for class in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(taskbar) = unsafe { FindWindowExW(None, last, class, None) } {
            action(taskbar);
            last = Some(taskbar);
        }
    }
}
