//! The bin that the desktops share: what is in it, putting it back and throwing it away.

use crate::folder::Entry;
use crate::native::engine::weigh;
use crate::native::watch::Watch;
use crate::progress::Progress;
use crate::work;
use kit::bin::{all, folders, Gone};
use kit::{Dialog, Win};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::SYSTEMTIME;

/// What it is called.
pub const NAME: &str = "Trash";

pub const NOTHING: &str = "The Trash is empty";

/// Stands for the bin wherever a folder is expected.
pub const PLACE: &str = "trash:/";

pub fn is(folder: &Path) -> bool {
    folder.to_string_lossy().trim_end_matches('/') == "trash:"
}

/// Whether something lies in the bin of any drive.
pub fn holds(path: &Path) -> bool {
    let is_bin = |folder: &Path| folder.file_name().is_some_and(|name| {
        let (name, above) = (name.to_string_lossy(), folder.parent().and_then(Path::file_name).unwrap_or_default());
        name == "Trash" || name.starts_with(".Trash-") || above == ".Trash"
    });
    path.ancestors().skip(1).any(|above| above.file_name().is_some_and(|name| name == "files") && above.parent().is_some_and(is_bin))
}

/// As Windows counts, from a note such as "2027-01-01T20:15:00".
fn moment(when: &str) -> u64 {
    let mut numbers = when.split(['-', 'T', ':']).map(|number| number.parse().unwrap_or(0));
    let mut next = || numbers.next().unwrap_or(0);
    let time = SYSTEMTIME { wYear: next(), wMonth: next(), wDay: next(), wHour: next(), wMinute: next(), wSecond: next(), ..Default::default() };
    kit::hours::at(&time).filter(|_| time.wYear > 0).map_or(0, |at| (at / 1000 + crate::folder::EPOCH) * 10_000_000)
}

/// For a thread of its own.
pub fn read() -> std::io::Result<Vec<Entry>> {
    Ok(all().iter().filter_map(entry).collect())
}

fn entry(gone: &Gone) -> Option<Entry> {
    let about = gone.file.symlink_metadata().ok()?;
    let from = gone.was.parent().map(|from| from.file_name().unwrap_or(from.as_os_str()).to_string_lossy().into_owned());
    Some(Entry {
        name: gone.was.file_name()?.to_string_lossy().into_owned(),
        path: gone.file.clone(),
        folder: about.is_dir(),
        size: about.len(),
        modified: moment(&gone.when),
        attributes: 0,
        within: from,
    })
}

/// Puts things back, or throws them away for good.
pub fn command(win: Win, paths: &[PathBuf], verb: &str) {
    let known = all().into_iter().filter(|gone| paths.contains(&gone.file)).map(|gone| (gone.file, gone.was));
    match verb {
        "undelete" => work::restore(win, known.collect()),
        "delete" => {
            let (paths, names) = known.unzip();
            work::erase(win, paths, names);
        }
        _ => {}
    }
}

/// Asks, and then throws everything in it away for good.
pub fn empty() {
    let gone = all();
    if gone.is_empty() {
        return;
    }
    let size = kit::amount(gone.iter().map(|gone| weigh(&gone.file, &mut || true).0).sum());
    let much = if gone.len() == 1 { "One item".into() } else { format!("{} items", gone.len()) };
    let text = format!("{much} with {size} go away. Nobody can bring them back after that.");
    if Dialog::new("Empty the Trash?", text).buttons(&["Empty", "Cancel"]).warns().ask(None).button != 0 {
        return;
    }
    work::aside(move || {
        let progress = Progress::start("Emptying the Trash");
        for (at, one) in gone.iter().enumerate() {
            progress.name(&one.was.file_name().unwrap_or_default().to_string_lossy());
            progress.set((0, 0), (at as u64, gone.len() as u64));
            let _ = one.delete();
            if !progress.goes_on() {
                return;
            }
        }
    });
}

/// Everything fits in as long as it stays on its drive.
pub fn has_room(_: &Path) -> bool {
    true
}

/// Posts a message to the window whenever the bin changes.
pub fn watch(win: Win, message: u32) -> Vec<Watch> {
    folders().iter().filter_map(|folder| Watch::new(folder, win, message)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_in_a_bin_is_known() {
        let of = |path: &str| holds(Path::new(path));
        assert!(of("/home/me/.local/share/Trash/files/a") && of("/run/media/me/stick/.Trash-1000/files/a/b") && of("/mnt/.Trash/1000/files/a"));
        assert!(!of("/home/me/files/a") && !of("/home/me/.local/share/Trash/info/a") && !of("/home/me/.local/share/Trash/files"));
    }

    #[test]
    fn a_note_says_when() {
        let now = moment("2027-01-01T20:15:00");
        assert_eq!((now - moment("2027-01-01T20:14:30"), moment("nonsense")), (300_000_000, 0));
    }
}
