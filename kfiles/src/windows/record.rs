//! How what was done is kept in a file.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::System::SystemInformation::GetTickCount64;

/// Opens a file that nobody else has open, and keeps it from them.
pub fn open_alone(path: &Path) -> Option<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0).open(path).ok()
}

/// How long the PC has been on.
pub fn running_for() -> Duration {
    Duration::from_millis(unsafe { GetTickCount64() })
}

/// No name on Windows can have a tab or a new line in it.
pub fn written(path: &Path) -> String {
    path.display().to_string()
}

pub fn named(text: &str) -> PathBuf {
    text.into()
}
