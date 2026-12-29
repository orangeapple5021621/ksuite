//! What Windows and the rest of the suite have to say, through a window nobody sees.

use crate::store;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::RemoteDesktop::{WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: PCWSTR = w!("kwall");
const NAME: PCWSTR = w!("kwall news");
/// Asks the running copy to show the wallpaper that is chosen now.
pub const AGAIN: u32 = WM_APP + 1;
pub const STOP: u32 = WM_APP + 2;

static CHANGED: AtomicBool = AtomicBool::new(false);
static STOPPING: AtomicBool = AtomicBool::new(false);
static DARK: AtomicBool = AtomicBool::new(false);
static LOCKED: AtomicBool = AtomicBool::new(false);

pub fn listen() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: CLASS, ..Default::default() });
        let window = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, NAME, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        RegisterPowerSettingNotification(window.into(), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE)?;
        WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION)
    }
}

/// Tells the copy that is already running. False if there is none.
pub fn tell(message: u32) -> bool {
    unsafe { FindWindowW(CLASS, NAME).is_ok_and(|window| PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)).is_ok()) }
}

/// Ends the stage of a thread, for tests.
#[cfg(test)]
pub fn ring(thread: u32) {
    CHANGED.store(true, Relaxed);
    let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
}

/// Handles waiting messages. True if what is on the screens has to be set up again, or to stop.
pub fn read() -> bool {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
        unsafe { DispatchMessageW(&message) };
    }
    CHANGED.swap(false, Relaxed) || is_stopping()
}

pub fn is_stopping() -> bool {
    STOPPING.load(Relaxed)
}

/// True while the screens are off or the PC is locked.
pub fn is_away() -> bool {
    DARK.load(Relaxed) || LOCKED.load(Relaxed)
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        AGAIN => CHANGED.store(true, Relaxed),
        STOP => STOPPING.store(true, Relaxed),
        WM_SETTINGCHANGE if wide.0 as u32 == SPI_SETDESKWALLPAPER.0 && store::is_replaced() => {
            store::turn_off();
            STOPPING.store(true, Relaxed);
        }
        WM_WTSSESSION_CHANGE if wide.0 as u32 == WTS_SESSION_LOCK => LOCKED.store(true, Relaxed),
        WM_WTSSESSION_CHANGE if wide.0 as u32 == WTS_SESSION_UNLOCK => LOCKED.store(false, Relaxed),
        WM_POWERBROADCAST if wide.0 as u32 == PBT_POWERSETTINGCHANGE => {
            let what = &*(long.0 as *const POWERBROADCAST_SETTING);
            if what.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                DARK.store(what.Data[0] == 0, Relaxed);
            }
        }
        WM_ERASEBKGND => return LRESULT(1),
        _ => return DefWindowProcW(window, message, wide, long),
    }
    LRESULT(0)
}
