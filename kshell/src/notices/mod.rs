//! The suite's own notifications.

mod desk;
mod kept;
#[cfg(not(windows))]
#[path = "linux.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
mod toast;

pub use desk::shot;
pub use native::*;

use kit::Win;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::Arc;
use toast::Toast;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Carries all notifications there are, whenever they change.
const NEWS: u32 = WM_APP + 17;
const TOGGLE: u32 = WM_APP + 19;
/// The same for what programs say with their icons in the background.
const SAID: u32 = WM_APP + 42;

static DESK: AtomicIsize = AtomicIsize::new(0);
/// How many came since somebody last looked at the list.
static UNSEEN: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, PartialEq)]
pub struct Notice {
    pub id: i64,
    /// The id of the app that sent it.
    pub from: String,
    /// What the app is called, and where its icon is.
    pub name: String,
    pub icon: String,
    /// What the app calls it. A later one with the same tag takes its place.
    pub tag: String,
    pub arrived: u64,
    pub toast: Toast,
}

pub type Notices = Vec<Arc<Notice>>;

/// In steps of 100 ns since 1601.
pub fn now() -> u64 {
    const FROM_1601: u64 = 11_644_473_600_000;
    (kit::clock::now() + FROM_1601) * 10_000
}

pub fn unseen() -> u32 {
    UNSEEN.load(Relaxed)
}

fn tell(unseen: u32) {
    UNSEEN.store(unseen, Relaxed);
}

fn desk() -> Win {
    Win { hwnd: HWND(DESK.load(Relaxed) as *mut _) }
}

/// Hands all of them to the window that shows them.
fn bring(all: Notices, kind: u32) {
    desk().post(kind, Box::into_raw(Box::new(all)) as usize, 0);
}

pub fn are_ours() -> bool {
    DESK.load(Relaxed) != 0
}

/// Opens or closes the list on the screen that `at` is on.
pub fn toggle(at: POINT) {
    desk().post(TOGGLE, 0, (at.y as isize) << 32 | at.x as u32 as isize);
}
