//! Tray icon and menu. Runs on its own thread so an open menu never freezes the trail.

use crate::settings::{self, ENABLED, LENGTH_MS, STRENGTH};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::core::{w, Result, HSTRING, PCSTR, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Set when monitors change, so the surface is rebuilt at the new size.
pub static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
/// Set when the cursor theme may have changed behind an unchanged handle.
pub static CURSOR_CHANGED: AtomicBool = AtomicBool::new(false);
pub static QUIT: AtomicBool = AtomicBool::new(false);

const TRAY_MESSAGE: u32 = WM_APP + 1;
const ID_TOGGLE: usize = 1;
const ID_STARTUP: usize = 2;
const ID_EXIT: usize = 3;
const ID_LENGTH: usize = 100;
const ID_STRENGTH: usize = 200;

const LENGTHS: [(PCWSTR, u32); 4] =
    [(w!("Short"), 40), (w!("Normal"), 70), (w!("Long"), 120), (w!("Extra long"), 200)];
const STRENGTHS: [(PCWSTR, u32); 4] =
    [(w!("Faint"), 30), (w!("Normal"), 60), (w!("Strong"), 80), (w!("Solid"), 100)];

/// Resource numbers from assets/kblur.rc.
const ICON_ON: u16 = 1;
const ICON_OFF: u16 = 2;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

pub fn run() -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            lpszClassName: w!("kblurTray"),
            ..Default::default()
        };
        RegisterClassW(&class);
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Relaxed);
        let window = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.lpszClassName,
            w!("kblur"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        show_icon(window, NIM_ADD);

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        show_icon(window, NIM_DELETE);
    }
    QUIT.store(true, Relaxed);
    Ok(())
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        TRAY_MESSAGE => match l.0 as u32 {
            WM_LBUTTONUP => toggle(window),
            WM_RBUTTONUP => open_menu(window),
            _ => {}
        },
        WM_DISPLAYCHANGE => DISPLAY_CHANGED.store(true, Relaxed),
        WM_SETTINGCHANGE => CURSOR_CHANGED.store(true, Relaxed),
        WM_CLOSE => PostQuitMessage(0),
        _ if message == TASKBAR_CREATED.load(Relaxed) => show_icon(window, NIM_ADD),
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}

unsafe fn toggle(window: HWND) {
    ENABLED.set(1 - ENABLED.get());
    show_icon(window, NIM_MODIFY);
}

/// Light or dark like the K Suite, or like Windows' apps where there is none.
fn is_dark() -> bool {
    let file = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ksuite\\settings.txt");
    let mode = |text: String| text.lines().filter_map(|line| line.split_once('=')).filter(|(name, _)| name.trim() == "mode").last().map(|(_, mode)| mode.trim() == "dark");
    std::fs::read_to_string(file).ok().and_then(mode).unwrap_or_else(settings::apps_are_dark)
}

/// Windows knows dark menus, but only tells by number how to get them.
unsafe fn darken_menus(on: bool) {
    const SET_PREFERRED_APP_MODE: usize = 135;
    const FLUSH_MENU_THEMES: usize = 136;
    const FORCE_DARK: i32 = 2;
    let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else { return };
    let find = |number: usize| GetProcAddress(uxtheme, PCSTR(number as *const u8));
    let (Some(set), Some(flush)) = (find(SET_PREFERRED_APP_MODE), find(FLUSH_MENU_THEMES)) else { return };
    let set: extern "system" fn(i32) -> i32 = std::mem::transmute(set);
    let flush: extern "system" fn() = std::mem::transmute(flush);
    set(if on { FORCE_DARK } else { 0 });
    flush();
}

unsafe fn open_menu(window: HWND) {
    darken_menus(is_dark());
    let Ok(menu) = CreatePopupMenu() else { return };
    let checked = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let submenu = |title: PCWSTR, base: usize, items: &[(PCWSTR, u32)], current: u32| {
        let Ok(sub) = CreatePopupMenu() else { return };
        for (i, (label, value)) in items.iter().enumerate() {
            let _ = AppendMenuW(sub, checked(*value == current), base + i, *label);
        }
        let _ = AppendMenuW(menu, MF_POPUP, sub.0 as usize, title);
    };
    let _ = AppendMenuW(menu, checked(ENABLED.get() == 1), ID_TOGGLE, w!("Motion blur on"));
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    submenu(w!("Trail length"), ID_LENGTH, &LENGTHS, LENGTH_MS.get());
    submenu(w!("Strength"), ID_STRENGTH, &STRENGTHS, STRENGTH.get());
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
    let _ = AppendMenuW(menu, checked(settings::starts_with_windows()), ID_STARTUP, w!("Start with Windows"));
    let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Exit"));

    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    let _ = SetForegroundWindow(window);
    let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON;
    let choice = TrackPopupMenu(menu, flags, at.x, at.y, None, window, None).0 as usize;
    let _ = DestroyMenu(menu);
    match choice {
        ID_TOGGLE => toggle(window),
        ID_STARTUP => settings::set_starts_with_windows(!settings::starts_with_windows()),
        ID_EXIT => PostQuitMessage(0),
        ID_LENGTH..ID_STRENGTH => LENGTH_MS.set(LENGTHS[choice - ID_LENGTH].1),
        ID_STRENGTH.. => STRENGTH.set(STRENGTHS[choice - ID_STRENGTH].1),
        _ => {}
    }
}

unsafe fn show_icon(window: HWND, action: NOTIFY_ICON_MESSAGE) {
    let on = ENABLED.get() == 1;
    let icon = load_icon(if on { ICON_ON } else { ICON_OFF });
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: TRAY_MESSAGE,
        hIcon: icon,
        ..Default::default()
    };
    let tip = HSTRING::from(if on { "kblur: on" } else { "kblur: off" });
    data.szTip[..tip.len()].copy_from_slice(&tip);
    let _ = Shell_NotifyIconW(action, &data);
}

/// Shared icons are cached by Windows, so there is nothing to free.
unsafe fn load_icon(resource: u16) -> HICON {
    let size = GetSystemMetrics(SM_CXSMICON);
    let name = PCWSTR(resource as usize as *const u16);
    GetModuleHandleW(None)
        .and_then(|module| LoadImageW(Some(module.into()), name, IMAGE_ICON, size, size, LR_SHARED))
        .map_or(HICON::default(), |image| HICON(image.0))
}
