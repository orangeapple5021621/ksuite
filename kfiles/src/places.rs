//! The sidebar: the usual folders, folders the user pinned, and drives.

use crate::native::shell::drives;
use crate::native::{bin, phone};
use kit::folder::known;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::*;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Folder,
    Pinned,
    Bin,
    Phone,
    /// How full the drive is, 0 to 1.
    Drive(f32),
}

pub struct Place {
    pub name: String,
    pub path: PathBuf,
    pub glyph: &'static str,
    pub kind: Kind,
    pub note: String,
}

fn file() -> PathBuf {
    kit::settings::folder().join("places.txt")
}

fn pins() -> Vec<PathBuf> {
    std::fs::read_to_string(file()).unwrap_or_default().lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// Adds the folder to the sidebar, or takes it out if it is there.
pub fn toggle_pin(folder: &Path) {
    let mut all = pins();
    match all.iter().position(|p| p == folder) {
        Some(at) => _ = all.remove(at),
        None => all.push(folder.into()),
    }
    let lines: String = all.iter().map(|p| format!("{}\n", p.display())).collect();
    let _ = std::fs::write(file(), lines);
}

pub fn all() -> Vec<Place> {
    let usual = [
        (FOLDERID_Profile, "Home", "\u{E80F}"),
        (FOLDERID_Desktop, "Desktop", "\u{E7F4}"),
        (FOLDERID_Documents, "Documents", "\u{E8A5}"),
        (FOLDERID_Downloads, "Downloads", "\u{E896}"),
        (FOLDERID_Pictures, "Pictures", "\u{E8B9}"),
        (FOLDERID_Music, "Music", "\u{E8D6}"),
        (FOLDERID_Videos, "Videos", "\u{E714}"),
    ];
    let place = |name: String, path, glyph, kind| Place { name, path, glyph, kind, note: String::new() };
    let mut places: Vec<Place> = usual
        .iter()
        .filter_map(|(id, name, glyph)| Some(place(name.to_string(), known(id)?, glyph, Kind::Folder)))
        .collect();
    for path in pins() {
        let name = path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        places.push(place(name, path, "\u{E8B7}", Kind::Pinned));
    }
    places.push(place(bin::NAME.into(), bin::PLACE.into(), "\u{E74D}", Kind::Bin));
    places.extend(phone::names().into_iter().map(|(name, path)| place(name, path, "\u{E8EA}", Kind::Phone)));
    for drive in drives() {
        let (full, note) = match drive.total {
            _ if drive.is_asleep => (0.0, "Click to open it".into()),
            0 => (0.0, "Does not answer".into()),
            total => (1.0 - drive.free as f32 / total as f32, format!("{} free", kit::amount(drive.free))),
        };
        places.push(Place { name: drive.name, path: drive.path, glyph: "\u{EDA2}", kind: Kind::Drive(full), note });
    }
    places
}
