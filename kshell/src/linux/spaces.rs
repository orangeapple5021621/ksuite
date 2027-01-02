//! The workspaces of Hyprland, which has no panel of its own that could show them.

use kit::hypr::{self, Space};
use kit::Win;
use std::sync::Mutex;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const CHANGED: u32 = WM_APP + 90;

static ALL: Mutex<Vec<Space>> = Mutex::new(Vec::new());

/// Follows them from now on, and tells every bar what has changed.
pub fn watch(bars: &[Win]) {
    if !hypr::is_here() {
        return;
    }
    let bars: Vec<isize> = bars.iter().map(|bar| bar.hwnd.0 as isize).collect();
    std::thread::spawn(move || {
        let look = || {
            *ALL.lock().unwrap() = Space::all();
            bars.iter().for_each(|bar| Win { hwnd: HWND(*bar as *mut _) }.post(CHANGED, 0, 0));
        };
        look();
        hypr::follow(&Space::EVENTS, look);
    });
}

/// Those of a screen, or all of them if it has no name.
pub fn on(screen: &str) -> Vec<Space> {
    ALL.lock().unwrap().iter().filter(|space| screen.is_empty() || space.is_on(screen)).cloned().collect()
}
