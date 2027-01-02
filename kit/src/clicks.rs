//! Clicks anywhere on the screen, for menus that close when one goes beside them.

use crate::popup::may_have_press;
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub(crate) struct Watch(Option<HHOOK>);

impl Watch {
    pub fn new() -> Self {
        Self(unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0) }.ok())
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(hook) = self.0 {
            let _ = unsafe { UnhookWindowsHookEx(hook) };
        }
    }
}

/// The window that has the keyboard.
pub(crate) fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}

unsafe extern "system" fn on_mouse(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let is_press = matches!(w.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    if code == HC_ACTION as i32 && is_press {
        let under = WindowFromPoint((*(l.0 as *const MSLLHOOKSTRUCT)).pt);
        let may = may_have_press(under, GetAncestor(under, GA_ROOT), w.0 as u32 == WM_LBUTTONDOWN);
        let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
        if !may {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, w, l)
}
