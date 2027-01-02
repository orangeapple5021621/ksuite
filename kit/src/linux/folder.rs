//! What is different about folders without Windows.

use std::cmp::Ordering;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows::core::GUID;
use windows::Win32::UI::Shell::*;

/// A name by its place in a list, where numbers in it count as numbers: "page 9" comes before "page 10".
#[derive(PartialEq, Eq)]
pub struct Sorted(String);

impl Sorted {
    pub fn new(name: &OsStr) -> Self {
        Self(name.to_string_lossy().to_lowercase())
    }
}

impl Ord for Sorted {
    fn cmp(&self, other: &Self) -> Ordering {
        let (mut left, mut right) = (self.0.chars().peekable(), other.0.chars().peekable());
        let number = |text: &mut std::iter::Peekable<std::str::Chars>| {
            let digits: String = std::iter::from_fn(|| text.next_if(char::is_ascii_digit)).collect();
            let plain = digits.trim_start_matches('0').to_string();
            (plain.len(), plain)
        };
        loop {
            let order = match (left.peek(), right.peek()) {
                (None, None) => return self.0.cmp(&other.0),
                (Some(one), Some(other)) if one.is_ascii_digit() && other.is_ascii_digit() => number(&mut left).cmp(&number(&mut right)),
                _ => left.next().cmp(&right.next()),
            };
            if order != Ordering::Equal {
                return order;
            }
        }
    }
}

impl PartialOrd for Sorted {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// One of the folders that the desktop keeps for the user, in whichever language they are called.
#[allow(non_upper_case_globals)]
pub fn known(which: &GUID) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let (word, usual) = match *which {
        FOLDERID_Desktop => ("DESKTOP", "Desktop"),
        FOLDERID_Documents => ("DOCUMENTS", "Documents"),
        FOLDERID_Downloads => ("DOWNLOAD", "Downloads"),
        FOLDERID_Music => ("MUSIC", "Music"),
        FOLDERID_Pictures => ("PICTURES", "Pictures"),
        FOLDERID_Videos => ("VIDEOS", "Videos"),
        FOLDERID_Screenshots => return Some(known(&FOLDERID_Pictures)?.join("Screenshots")),
        FOLDERID_CameraRoll => return Some(known(&FOLDERID_Pictures)?.join("Camera")),
        FOLDERID_Profile => return Some(home),
        _ => return None,
    };
    let list = std::fs::read_to_string(super::places::config().join("user-dirs.dirs")).unwrap_or_default();
    let named = list.lines().find_map(|line| line.trim().strip_prefix(&format!("XDG_{word}_DIR="))).map(|path| path.trim_matches('"'));
    Some(match named {
        Some(path) => path.strip_prefix("$HOME").map_or_else(|| path.into(), |rest| home.join(rest.trim_start_matches('/'))),
        None => home.join(usual),
    })
}

pub fn to_bin(path: &Path) -> bool {
    super::bin::put(path).is_ok()
}

/// Whether something does not belong into a list of the user's files: hidden, or a link that may lead in circles.
pub fn is_apart(path: &Path, about: &std::fs::Metadata) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) || (about.is_symlink() && path.is_dir())
}

/// When a file was last changed, in steps of 100 ns since 1601, as Windows counts.
pub fn changed(about: &std::fs::Metadata) -> u64 {
    const FROM_1601: i64 = 11_644_473_600;
    ((about.mtime() + FROM_1601) * 10_000_000 + about.mtime_nsec() / 100).max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_count() {
        let mut names = ["p10.png", "P9.png", "p010.png", "a", "p9 b.png", "p"].map(OsStr::new);
        names.sort_by_key(|name| Sorted::new(name));
        assert_eq!(names, ["a", "p", "p9 b.png", "P9.png", "p010.png", "p10.png"]);
    }
}
