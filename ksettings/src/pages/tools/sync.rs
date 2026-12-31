//! Folders of other PCs that one also has without them, instead of the Control Panel's "Sync Center".

use super::{ask, complain, List};
use crate::rows::{Group, Row};
use crate::wmi::{words, Directory, Thing};
use crate::{picker, worker};
use crate::pages::Page;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::Variant::VARIANT;

const PLACE: &str = r"root\cimv2";
/// Everything below a folder too, and what waits on either side.
const PIN: u32 = 0x100 | 0x10;
const BOTH: u32 = 0x1 | 0x2 | 0x100 | 0x200;

static LIST: List = List::new();
/// Something was changed that only counts after a restart.
static WAITS: AtomicBool = AtomicBool::new(false);
static WORK: Mutex<&str> = Mutex::new("");

pub fn read() -> Vec<Group> {
    let Some((directory, cache)) = cache() else {
        return vec![Group::new("", vec![Row::value("\u{E895}", "This Windows has no files from the network", "").note("Offline files are only in Windows Pro, Enterprise and Education")])];
    };
    let (is_on, runs) = (cache.is("Enabled"), cache.is("Active"));
    let mut rows = Vec::new();
    if WAITS.load(Relaxed) || is_on != runs {
        rows.push(Row::value("\u{E777}", "Restart the PC to finish", ""));
    }
    rows.push(Row::switch("\u{E895}", "Have files of other PCs also without them", is_on, |on| {
        ask(&["files from the network", if on { "on" } else { "off" }]);
        WAITS.store(true, Relaxed);
    }).note("What you choose is copied to this PC, and both sides are made alike once the other PC is there again"));
    let mut groups = vec![Group::new("", rows)];
    if runs {
        groups.push(Group::new("Folders", folders(&directory)));
        let work = *WORK.lock().unwrap();
        let all = Row::button("\u{E72C}", "Make both sides alike", "Start", || start(kept_paths()));
        groups.push(Group::new("Now", vec![if work.ends_with('\u{2026}') { Row::value("\u{E72C}", "Make both sides alike", work) } else { all.note(work) }]));
    }
    groups
}

fn cache() -> Option<(Directory, Thing)> {
    let directory = Directory::open(PLACE).ok()?;
    let cache = directory.find("SELECT * FROM Win32_OfflineFilesCache").ok()?.into_iter().next()?;
    Some((directory, cache))
}

fn kept(directory: &Directory) -> Vec<Thing> {
    // Windows gives the pinned state as a thing inside a thing, which a question cannot reach.
    let all = directory.find("SELECT * FROM Win32_OfflineFilesItem").unwrap_or_default();
    all.into_iter().filter(|item| item.inside("PinInfo").is_some_and(|pin| pin.is("PinnedForUser")) && item.number("ItemType") != 0).collect()
}

fn kept_paths() -> Vec<String> {
    cache().map(|(directory, _)| top(kept(&directory).iter().map(|item| item.text("ItemPath")).collect())).unwrap_or_default()
}

/// Without those that lie in another one of them.
fn top(mut paths: Vec<String>) -> Vec<String> {
    paths.sort();
    let all = paths.clone();
    paths.retain(|path| !all.iter().any(|other| path.len() > other.len() && path.starts_with(&format!("{other}\\"))));
    paths
}

fn folders(directory: &Directory) -> Vec<Row> {
    let mut rows: Vec<Row> = top(kept(directory).iter().map(|item| item.text("ItemPath")).collect()).into_iter().flat_map(|path| {
        let name = path.rsplit('\\').next().unwrap_or_default().to_string();
        LIST.entry(&path, "\u{E8B7}", name, path.clone(), || {
            let (alike, gone) = (path.clone(), path.clone());
            vec![
                Row::link("", "Open it", path.clone()),
                Row::button("", "Make both sides alike", "Start", move || start(vec![alike.clone()])),
                Row::careful("", "Have it only over there", "Stop", move || if have("Unpin", &gone, PIN).is_err() {
                    complain("Windows did not do that");
                }).note("Its copy on this PC goes, the files themselves stay"),
            ]
        })
    }).collect();
    rows.push(Row::button("\u{E710}", "One more folder", "Choose", || if let Some(folder) = picker::folder() {
        add(&folder);
    }).note("One that another PC shares, such as \\\\PC\\Pictures"));
    rows
}

fn add(folder: &str) {
    if !folder.starts_with(r"\\") {
        return complain("That folder is on this PC already");
    }
    match have("Pin", folder, PIN) {
        Ok(()) => start(vec![folder.into()]),
        Err(_) => complain("The other PC does not allow copies of it, or is not there"),
    }
}

fn have(does: &str, path: &str, how: u32) -> Result<()> {
    let (directory, cache) = cache().ok_or_else(Error::empty)?;
    directory.have(&cache, does, &[("Paths", words(&[path])?), ("Flags", VARIANT::from(how as i32))]).map(drop)
}

fn start(paths: Vec<String>) {
    *WORK.lock().unwrap() = "Works on it\u{2026}";
    std::thread::spawn(move || {
        worker::prepare();
        let is_done = paths.iter().all(|path| have("Synchronize", path, BOTH).is_ok());
        *WORK.lock().unwrap() = if is_done { "Both sides are alike" } else { "Not everything could be made alike. Is the other PC there?" };
        worker::load(Page::Sync);
    });
}

/// This runs with administrator rights.
pub fn set(on: bool) -> Result<()> {
    let (directory, cache) = cache().ok_or_else(Error::empty)?;
    directory.have(&cache, "Enable", &[("Enable", VARIANT::from(on))]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_outermost_folders_are_listed() {
        let paths = [r"\\pc\a\b", r"\\pc\a", r"\\pc\ab", r"\\pc\a\b\c.txt"].map(String::from).to_vec();
        assert_eq!(top(paths), [r"\\pc\a", r"\\pc\ab"]);
    }
}
