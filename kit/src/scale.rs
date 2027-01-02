//! How large Windows is set to show things, from screen to screen.
//!
//! Programs count as if it were 100 % everywhere. The canvas, the text and the windows turn that into
//! real pixels, so everything stays sharp at any size.

use std::cell::Cell;
use std::sync::OnceLock;
#[cfg(windows)]
use windows::{core::BOOL, Win32::Foundation::*, Win32::Graphics::Gdi::*, Win32::UI::HiDpi::*};

#[cfg(windows)]
const USUAL_DPI: f32 = 96.0;

thread_local! {
    static NOW: Cell<f32> = Cell::new(forced().unwrap_or(1.0));
}

/// `KSUITE_SCALE=1.5` shows how it looks on another screen than the ones that are there.
fn forced() -> Option<f32> {
    static FORCED: OnceLock<Option<f32>> = OnceLock::new();
    *FORCED.get_or_init(|| std::env::var("KSUITE_SCALE").ok()?.parse().ok().filter(|scale| (0.5..=5.0).contains(scale)))
}

/// The scale of the window whose turn it is.
pub fn now() -> f32 {
    NOW.get()
}

/// Lets `job` work for a window of this scale.
pub fn at<T>(scale: f32, job: impl FnOnce() -> T) -> T {
    let before = NOW.replace(scale);
    let result = job();
    NOW.set(before);
    result
}

#[cfg(windows)]
pub(crate) fn of_dpi(dpi: u32) -> f32 {
    forced().unwrap_or(if dpi == 0 { 1.0 } else { dpi as f32 / USUAL_DPI })
}

#[cfg(windows)]
pub fn of_window(window: HWND) -> f32 {
    of_dpi(unsafe { GetDpiForWindow(window) })
}

#[cfg(windows)]
pub fn of_monitor(monitor: HMONITOR) -> f32 {
    let (mut across, mut down) = (0, 0);
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut across, &mut down) };
    of_dpi(across)
}

/// The scale of the screen that the mouse is on.
pub fn at_pointer() -> f32 {
    crate::window::screen_at(crate::window::pointer(), true).1
}

/// The largest scale of all screens, for pictures that are made once and shown on any of them.
#[cfg(not(windows))]
pub fn largest() -> f32 {
    crate::window::largest_scale()
}

/// The largest scale of all screens, for pictures that are made once and shown on any of them.
#[cfg(windows)]
pub fn largest() -> f32 {
    unsafe extern "system" fn look(monitor: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> BOOL {
        let found = &mut *(found.0 as *mut f32);
        *found = found.max(of_monitor(monitor));
        true.into()
    }
    let mut found = now();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(look), LPARAM(&mut found as *mut f32 as isize)) };
    found
}
