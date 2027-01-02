//! Signs on windows that say which file they show.

use crate::paper::number_of;
use crate::Win;
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetPropW, SetPropW};

/// Writes on a window which file it shows. `mark` is the program's own word for that.
pub fn shows(win: Win, mark: PCWSTR, path: Option<&Path>) {
    let _ = unsafe { SetPropW(win.hwnd, mark, Some(HANDLE(path.map_or(0, number_of) as *mut _))) };
}

/// Brings a window to the front that shows this file already.
pub fn go_to(mark: PCWSTR, path: &Path) -> bool {
    let (number, mut last) = (number_of(path), None);
    while let Ok(window) = unsafe { FindWindowExW(None, last, w!("ksuite"), None) } {
        if unsafe { GetPropW(window, mark) }.0 as usize == number {
            crate::window::switch_to(window);
            return true;
        }
        last = Some(window);
    }
    false
}
