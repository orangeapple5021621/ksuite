//! Simple menus, and files that were dropped on a window.

use crate::popup::{self, Item, Mark};
use crate::window::Win;
#[cfg(windows)]
use std::path::PathBuf;
use windows::Win32::Foundation::POINT;
#[cfg(windows)]
use windows::Win32::UI::Shell::*;

/// An entry of a menu: its name with the keys after a tab, and whether it has a tick. No name draws a line.
pub type Entry<'a> = (&'a str, bool);

/// Shows a menu and returns the number of what was picked.
pub fn menu(win: Win, at: POINT, entries: &[Entry]) -> Option<usize> {
    let items = entries.iter().zip(1..).map(|((name, ticked), id)| {
        let (name, keys) = name.split_once('\t').unwrap_or((name, ""));
        Item::new(id, name).keys(keys).mark(Mark::Tick, *ticked)
    });
    popup::show(win, at, items.collect()).map(|id| id as usize - 1)
}

#[cfg(not(windows))]
pub use crate::linux::window::dropped;

/// The files that were dropped on the window.
#[cfg(windows)]
pub fn dropped(handle: usize) -> Vec<PathBuf> {
    unsafe {
        let drop = HDROP(handle as *mut _);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let files = (0..count).map(|i| {
            let mut name = vec![0; DragQueryFileW(drop, i, None) as usize + 1];
            let long = DragQueryFileW(drop, i, Some(&mut name)) as usize;
            PathBuf::from(String::from_utf16_lossy(&name[..long]))
        });
        let files = files.collect();
        DragFinish(drop);
        files
    }
}
