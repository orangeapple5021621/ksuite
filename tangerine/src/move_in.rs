//! Brings everything along from a Chromium that was used before: bookmarks, passwords, sign-ins,
//! extensions. It happens once, before the first start, and the old browser keeps its own copy.

use crate::{home_folder, loading};
use kit::Dialog;
use std::io::{Error, ErrorKind, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const PROFILE: &str = "Default";
/// Tells which keys the passwords and cookies are locked with.
const STATE: &str = "Local State";
/// These fill themselves again, or only serve what Tangerine leaves out.
const LEFT_BEHIND: [&str; 18] = [
    "Cache",
    "Code Cache",
    "GPUCache",
    "DawnGraphiteCache",
    "DawnWebGPUCache",
    "Shared Dictionary",
    "JumpListIconsMostVisited",
    "JumpListIconsRecentClosed",
    "HistoryEmbeddings",
    "HistoryEmbeddings-journal",
    "annotated_page_contents_db",
    "annotated_page_contents_db-journal",
    "optimization_guide_hint_cache_store",
    "Segmentation Platform",
    "Safe Browsing Network",
    "Feature Engagement Tracker",
    "LOCK",
    "Profile.lock",
];
const HANDS: usize = 8;

/// The note that names the folder to move in from.
fn note() -> PathBuf {
    home_folder().join("Move in from.txt")
}

pub fn is_due() -> bool {
    note().exists() && !home_folder().join("User Data").join(PROFILE).exists()
}

/// Moves in, and tells whether Tangerine may start.
pub fn run() -> bool {
    let Ok(from) = std::fs::read_to_string(note()) else { return true };
    let from = PathBuf::from(from.trim());
    while is_in_use(&from) {
        let text = "Chromium is still open\n\nClose it completely, then choose Try again, and your bookmarks, passwords, sign-ins and extensions come along.";
        if !ask(text, &["Try again", "Cancel"]) {
            return false;
        }
    }
    let to = home_folder().join("User Data");
    match copy(&from, &to) {
        Ok(()) => {
            let _ = std::fs::remove_file(note());
            true
        }
        // Nothing is half there, so the next start tries again.
        Err(error) => {
            ask(&format!("Your things from Chromium could not be brought along\n\n{error}\nThey are still where they were. Tangerine tries again when it is opened the next time."), &["OK"]);
            false
        }
    }
}

/// Whether the first of two buttons was pressed.
fn ask(text: &str, buttons: &[&str]) -> bool {
    loading::step_aside(true);
    let (title, text) = text.split_once("\n\n").unwrap_or((text, ""));
    let answer = Dialog::new(title, text).buttons(buttons).ask(None).button;
    loading::step_aside(false);
    buttons.len() > 1 && answer == 0
}

/// A running Chromium holds this file and lets nobody else open it.
fn is_in_use(from: &Path) -> bool {
    let lock = std::fs::OpenOptions::new().write(true).share_mode(0).open(from.join("lockfile"));
    lock.is_err_and(|error| error.kind() != ErrorKind::NotFound)
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    if !from.join(PROFILE).is_dir() {
        return Err(Error::new(ErrorKind::NotFound, format!("there is no profile in {}", from.display())));
    }
    let halfway = to.with_file_name("Moving in");
    let _ = std::fs::remove_dir_all(&halfway);
    std::fs::create_dir_all(&halfway)?;
    let mut files = Vec::new();
    gather(&from.join(PROFILE), &halfway.join(PROFILE), true, &mut files)?;
    files.push((from.join(STATE), halfway.join(STATE)));
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        let hands: Vec<_> = (0..HANDS)
            .map(|_| {
                scope.spawn(|| {
                    while let Some((from, to)) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        std::fs::copy(from, to).map_err(|error| Error::new(error.kind(), format!("{}: {error}", from.display())))?;
                    }
                    Ok::<_, Error>(())
                })
            })
            .collect();
        hands.into_iter().try_for_each(|hand| hand.join().unwrap_or_else(|_| Err(ErrorKind::Other.into())))
    })?;
    if to.exists() {
        // Only what an earlier start without a profile left there.
        for entry in std::fs::read_dir(&halfway)? {
            let entry = entry?;
            let place = to.join(entry.file_name());
            let _ = std::fs::remove_file(&place);
            std::fs::rename(entry.path(), place)?;
        }
        return std::fs::remove_dir_all(&halfway);
    }
    std::fs::rename(&halfway, to)
}

/// Makes the folders and lists the files.
fn gather(from: &Path, to: &Path, is_top: bool, files: &mut Vec<(PathBuf, PathBuf)>) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if is_top && LEFT_BEHIND.iter().any(|left| name.eq_ignore_ascii_case(left)) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            gather(&entry.path(), &to.join(name), false, files)?;
        } else {
            files.push((entry.path(), to.join(name)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_but_the_caches_comes_along() {
        let all = std::env::temp_dir().join(format!("tangerine moves {}", std::process::id()));
        let (from, to) = (all.join("old"), all.join("new/User Data"));
        for file in ["Default/Login Data", "Default/Cache/1", "Default/Extensions/a/Cache/x", "Local State", "Crashpad/dump"] {
            let file = from.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "content").unwrap();
        }
        assert!(!is_in_use(&from));
        std::fs::write(from.join("lockfile"), "").unwrap();
        let held = std::fs::OpenOptions::new().write(true).share_mode(0).open(from.join("lockfile"));
        assert!(is_in_use(&from));
        drop(held);
        copy(&from, &to).unwrap();
        let has = |file: &str| to.join(file).exists();
        assert!(has("Default/Login Data") && has("Default/Extensions/a/Cache/x") && has("Local State"));
        assert!(!has("Default/Cache") && !has("Crashpad") && !all.join("new/Moving in").exists());
        assert!(from.join("Default/Login Data").exists());
        assert!(copy(&all.join("nowhere"), &to).is_err());
        std::fs::remove_dir_all(all).unwrap();
    }
}
