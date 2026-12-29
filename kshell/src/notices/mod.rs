//! The suite's own notifications. Windows goes on collecting them from all apps; these show them.

mod answer;
mod desk;
mod sqlite;
mod store;
mod toast;

pub use answer::{answer, forget, play};
pub use desk::shot;

use crate::bar::Shared;
use kit::Win;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Carries all notifications there are, whenever they change.
const NEWS: u32 = WM_APP + 17;
const TOGGLE: u32 = WM_APP + 19;

static DESK: AtomicIsize = AtomicIsize::new(0);
/// How many came since somebody last looked at the list.
static UNSEEN: AtomicU32 = AtomicU32::new(0);

pub fn unseen() -> u32 {
    UNSEEN.load(Relaxed)
}

fn tell(unseen: u32) {
    UNSEEN.store(unseen, Relaxed);
}

/// Takes over from Windows, once Windows was told to leave notifications alone.
pub fn start(hub: &Shared) -> Result<()> {
    let desk = Win::overlay("kshell notices", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(desk::Desk::new(kit::notices::KEY)))?;
    desk.post(desk::ATTACH, Box::into_raw(Box::new(hub.clone())) as usize, 0);
    DESK.store(desk.hwnd.0 as isize, Relaxed);
    let window = desk.hwnd.0 as isize;
    store::watch(move |all| Win { hwnd: HWND(window as *mut _) }.post(NEWS, Box::into_raw(Box::new(all)) as usize, 0));
    Ok(())
}

pub fn are_ours() -> bool {
    DESK.load(Relaxed) != 0
}

/// Opens or closes the list on the screen that `at` is on.
pub fn toggle(at: POINT) {
    let desk = Win { hwnd: HWND(DESK.load(Relaxed) as *mut _) };
    desk.post(TOGGLE, 0, (at.y as isize) << 32 | at.x as u32 as isize);
}
