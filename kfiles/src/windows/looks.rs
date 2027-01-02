//! What files and folders look like in Windows.

use crate::folder::Entry;
pub use crate::icons::bleach as whiten;
use crate::native::board;
use kit::Sprite;
use std::path::Path;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM};

/// Files whose icon is their own, not that of their type.
pub const UNIQUE: &[&str] = &["exe", "lnk", "url", "ico", "cur", "ani", "scr", "appref-ms"];

/// Only folders with a look of their own carry one of these marks.
pub fn has_own(folder: &Entry) -> bool {
    folder.attributes & (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_SYSTEM).0 != 0
}

/// What Windows puts on the desktop wears the highlight colour.
pub fn wears_accent(path: &Path) -> bool {
    board::is_special(path)
}

/// Links to websites, and programs without an icon, look like every other of their kind.
pub fn shows_a_type(path: &str) -> bool {
    let path = path.to_lowercase();
    path.ends_with(".url") || path.ends_with(".exe") && kit::icon::of_program(&path, 32).is_none()
}

/// What every folder without a look of its own gets from Windows.
pub fn usual_folder(size: i32) -> Option<Sprite> {
    kit::icon::load(&std::env::var("SystemRoot").ok()?, size)
}

/// The white one.
pub fn own_folder(size: i32) -> Option<Sprite> {
    /// In the program itself; the first one is that of Files.
    const FOLDER: u16 = 2;
    kit::icon::in_file(&std::env::current_exe().ok()?.to_string_lossy(), FOLDER, size)
}
