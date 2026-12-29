//! Lets the bar answer right-clicks on the desktop. This library sits in Explorer, which draws the desktop, and
//! does as little there as possible: it passes on where the click was. Without the bar, Explorer's own menu opens.

use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// What the desktop answers once it is ours.
const OURS: LRESULT = LRESULT(0x6B73);
/// Lets any program come to the front next.
const ANYBODY: u32 = u32::MAX;

static BEFORE: AtomicIsize = AtomicIsize::new(0);
static ACTIVE: AtomicBool = AtomicBool::new(false);

fn message() -> u32 {
    unsafe { RegisterWindowMessageW(w!("ksuite desktop menu")) }
}

/// Sees the messages that are sent in the desktop's thread, for the moment until the bar's own one comes by.
///
/// # Safety
/// Only for `SetWindowsHookExW` with `WH_CALLWNDPROC`.
#[no_mangle]
pub unsafe extern "system" fn watch(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let sent = &*(l.0 as *const CWPSTRUCT);
        if sent.message == message() && sent.wParam.0 == 1 && BEFORE.load(Relaxed) == 0 {
            // Explorer calls this library from now on, so it must stay.
            let mut own = HMODULE::default();
            let flags = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
            if GetModuleHandleExW(flags, PCWSTR(watch as *const u16), &mut own).is_ok() {
                BEFORE.store(GetWindowLongPtrW(sent.hwnd, GWLP_WNDPROC), Relaxed);
                SetWindowLongPtrW(sent.hwnd, GWLP_WNDPROC, desktop as *const () as isize);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

unsafe extern "system" fn desktop(window: HWND, kind: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if kind == WM_CONTEXTMENU && ACTIVE.load(Relaxed) {
        if let Ok(bar) = FindWindowW(w!("ksuite"), w!("kshell start")) {
            let _ = AllowSetForegroundWindow(ANYBODY);
            if PostMessageW(Some(bar), message(), WPARAM(1), l).is_ok() {
                return LRESULT(0);
            }
        }
    }
    if kind == message() {
        ACTIVE.store(w.0 == 1, Relaxed);
        return OURS;
    }
    let before: WNDPROC = std::mem::transmute(BEFORE.load(Relaxed));
    CallWindowProcW(before, window, kind, w, l)
}
