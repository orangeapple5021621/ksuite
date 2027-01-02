//! The wallpapers that a distribution brings along, and how the desktop is told.

use super::{entries, pictures_in};
use kit::looks;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::FOLDERID_Pictures;

/// The first of the places where people keep them that has any.
pub fn own_folder() -> PathBuf {
    let pictures = kit::folder::known(&FOLDERID_Pictures).unwrap_or_default();
    let places = [pictures.join("Wallpapers"), pictures.join("wallpapers"), kit::homes::config().join("hypr/wallpapers")];
    places.iter().find(|place| !pictures_in(&[place.to_path_buf()]).is_empty()).unwrap_or(&places[0]).clone()
}

/// Those that came with the system. Plasma keeps every one in several sizes, each in a folder of its own.
pub fn theirs() -> Vec<String> {
    let all = kit::homes::data();
    let sets = all.iter().flat_map(|data| entries(&data.join("wallpapers"))).filter_map(|set| {
        let pictures: Vec<PathBuf> = pictures_in(&[set.join("contents/images")]).into_iter().map(PathBuf::from).collect();
        looks::fitting(&pictures).map(|picture| picture.to_string_lossy().into_owned())
    });
    let backgrounds: Vec<PathBuf> = all.iter().map(|data| data.join("backgrounds")).collect();
    let deeper: Vec<PathBuf> = backgrounds.iter().flat_map(|folder| entries(folder)).collect();
    let mut found: Vec<String> = sets.chain(pictures_in(&backgrounds)).chain(pictures_in(&deeper)).collect();
    found.sort();
    found.dedup();
    found
}

/// Moving ones need the graphics card of Windows.
pub fn moving() -> Vec<String> {
    Vec::new()
}

pub fn is_busy() -> bool {
    false
}

/// What the desktop shows.
pub fn now() -> Option<String> {
    looks::wallpaper().map(|path| path.to_string_lossy().into_owned())
}

/// Has the desktop show a picture. Where nobody draws one, the bar does.
pub fn show(path: &str) {
    let path = Path::new(path);
    if !path.is_file() {
        return;
    }
    let own = looks::own_wallpaper();
    if looks::set_wallpaper(path) {
        let _ = std::fs::remove_file(own);
    } else {
        let _ = std::fs::create_dir_all(kit::settings::folder());
        let _ = std::fs::write(own, path.to_string_lossy().as_bytes());
    }
    crate::entry::tell("background");
}
