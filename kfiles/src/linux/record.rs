//! How what was done is kept in a file.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Opens a file that nobody else has open, and keeps it from them.
pub fn open_alone(path: &Path) -> Option<File> {
    let file = File::options().read(true).write(true).create(true).truncate(false).open(path).ok()?;
    file.try_lock().is_ok().then_some(file)
}

/// How long the PC has been on.
pub fn running_for() -> Duration {
    let text = std::fs::read_to_string("/proc/uptime").unwrap_or_default();
    let seconds = text.split(' ').next().and_then(|seconds| seconds.parse().ok());
    Duration::from_secs_f64(seconds.unwrap_or(0.0))
}

/// Names may have tabs and new lines in them here, which links write in another way.
pub fn written(path: &Path) -> String {
    kit::uri::of_path(path)
}

pub fn named(text: &str) -> PathBuf {
    kit::uri::to_path(text).unwrap_or_default()
}
