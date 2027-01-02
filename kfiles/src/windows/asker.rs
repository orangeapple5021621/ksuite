//! The program and the window that wait for an answer.

use std::fs::File;
use std::os::windows::io::FromRawHandle;
use windows::Win32::Foundation::{SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT, HWND, WAIT_TIMEOUT};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_OUTPUT_HANDLE};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where a window of this size sits in the middle of the one that asks, in real pixels.
pub fn place(owner: isize, w: i32, h: i32) -> Option<[i32; 4]> {
    let (owner, mut area) = (HWND(owner as *mut _), Default::default());
    unsafe {
        if !IsWindowVisible(owner).as_bool() || IsIconic(owner).as_bool() {
            return None;
        }
        GetWindowRect(owner, &mut area).ok()?;
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        let (screen, scale) = (kit::window::monitor_area(monitor, true), kit::scale::of_monitor(monitor));
        let [w, h] = [w, h].map(|long| (long as f32 * scale) as i32);
        let within = |at: i32, low: f32, long: f32, own: i32| at.min((low + long) as i32 - own).max(low as i32);
        let (x, y) = ((area.left + area.right - w) / 2, (area.top + area.bottom - h) / 2);
        Some([within(x, screen.x, screen.w, w), within(y, screen.y, screen.h, h), w, h])
    }
}

pub fn belong(owner: isize, win: kit::Win) {
    unsafe { SetWindowLongPtrW(win.hwnd, GWLP_HWNDPARENT, owner) };
}

/// Waits until the program or the window that asks is gone. False if nobody knows which one that is.
pub fn outlive(owner: isize, process: u32) -> bool {
    unsafe {
        let Ok(program) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) else { return false };
        let has_owner = || owner == 0 || IsWindow(Some(HWND(owner as *mut _))).as_bool();
        while WaitForSingleObject(program, 500) == WAIT_TIMEOUT && has_owner() {}
    }
    true
}

/// Gives the keyboard back to the window that asked.
pub fn go_back(owner: isize) {
    unsafe {
        let _ = EnableWindow(HWND(owner as *mut _), true);
        let _ = SetForegroundWindow(HWND(owner as *mut _));
    }
}

/// The line for the answer, which nothing that is started from here gets any more.
pub fn take_line() -> Option<File> {
    unsafe {
        let line = GetStdHandle(STD_OUTPUT_HANDLE).ok().filter(|line| !line.is_invalid())?;
        let _ = SetHandleInformation(line, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
        let _ = SetStdHandle(STD_OUTPUT_HANDLE, HANDLE::default());
        Some(File::from_raw_handle(line.0))
    }
}
