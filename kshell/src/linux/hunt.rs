//! Drives beside the one with the system on it. What belongs to the system itself is not looked through.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

/// A point before the name says it all here.
pub fn is_hidden(_: &Metadata) -> bool {
    false
}

pub fn left_out() -> Vec<PathBuf> {
    Vec::new()
}

/// Sticks and other drives, where a desktop or the user put them. Each with how far away it counts as.
pub fn farther() -> Vec<(PathBuf, u8)> {
    let user = std::env::var("USER").unwrap_or_default();
    let places = [Path::new("/run/media").join(&user), Path::new("/media").join(&user), "/mnt".into()];
    let all = places.iter().filter(|place| !user.is_empty() || place.ends_with("mnt")).flat_map(std::fs::read_dir).flatten().flatten();
    all.map(|drive| (drive.path(), 3)).collect()
}
