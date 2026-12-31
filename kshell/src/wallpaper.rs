//! Wallpaper gallery: pictures, and moving wallpapers that `kwall` keeps. Decoding happens in a
//! child process; the bar reads raw thumbnails.

use crate::apps;
use kit::Sprite;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::HSTRING;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: usize = 168;
const KINDS: [&str; 5] = ["jpg", "jpeg", "png", "bmp", "webp"];

fn folder() -> PathBuf {
    let pictures = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Pictures");
    let small = pictures.join(".yasb_wallpaper_cache");
    if small.is_dir() { small } else { pictures.join("Wallpapers") }
}

/// The user's own pictures, or else those that Windows brings along.
fn pictures() -> Vec<String> {
    let own = pictures_in(&[folder()]);
    if own.is_empty() { pictures_in(&entries(&windows_folder())) } else { own }
}

fn windows_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"Web\Wallpaper")
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

fn pictures_in(folders: &[PathBuf]) -> Vec<String> {
    let files = folders.iter().flat_map(|folder| entries(folder));
    let is_picture = |path: &PathBuf| path.extension().is_some_and(|e| KINDS.iter().any(|kind| e.eq_ignore_ascii_case(kind)));
    let mut found: Vec<String> = files.filter(is_picture).map(|path| path.to_string_lossy().into_owned()).collect();
    found.sort();
    found
}

fn kept() -> PathBuf {
    kit::settings::folder().join("wallpapers")
}

/// The preview pictures of the moving wallpapers.
fn moving() -> Vec<String> {
    let folders = std::fs::read_dir(kept()).into_iter().flatten().flatten();
    let previews = folders.map(|folder| folder.path().join("preview.jpg")).filter(|preview| preview.exists());
    previews.map(|preview| preview.to_string_lossy().into_owned()).collect()
}

fn mover(arguments: &[&str]) -> Option<Command> {
    let mut command = Command::new(kit::sibling("kwall.exe")?);
    command.args(arguments).creation_flags(CREATE_NO_WINDOW.0);
    Some(command)
}

/// Starts the moving wallpaper. It closes by itself if none is chosen or it already runs.
pub fn start_moving() {
    let _ = mover(&["--run"]).map(|mut command| command.spawn());
}

/// `--thumbnails`: refreshes the thumbnail file.
pub fn build() -> std::io::Result<()> {
    let (path, fresh) = (apps::file("walls.idx"), apps::file("walls.new"));
    let mut file = std::fs::File::create(&fresh)?;
    for picture in moving().into_iter().chain(pictures()) {
        let Some(image) = kit::icon::thumbnail(&picture, SIZE as i32) else { continue };
        file.write_all(&(picture.len() as u32).to_le_bytes())?;
        file.write_all(picture.as_bytes())?;
        file.write_all(&kit::icon::fill_square(&image, SIZE).px.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<_>>())?;
    }
    drop(file);
    std::fs::rename(fresh, path)
}

pub fn thumbnails() -> Vec<(String, Sprite)> {
    let bytes = std::fs::read(apps::file("walls.idx")).unwrap_or_default();
    let (mut rest, mut found) = (bytes.as_slice(), Vec::new());
    while let Some((length, tail)) = rest.split_at_checked(4) {
        let length = u32::from_le_bytes(length.try_into().unwrap()) as usize;
        let Some((path, tail)) = tail.split_at_checked(length) else { break };
        let Some((px, tail)) = tail.split_at_checked(SIZE * SIZE * 4) else { break };
        let px = px.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        found.push((String::from_utf8_lossy(path).into_owned(), Sprite::new(SIZE, px)));
        rest = tail;
    }
    found
}

/// What the desktop shows, as `apply` takes it.
pub fn now() -> Option<String> {
    if let Ok(name) = std::fs::read_to_string(kept().join("now.txt")) {
        return Some(kept().join(name.trim()).join("preview").to_string_lossy().into_owned());
    }
    let mut path = [0u16; 260];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()) }.ok()?;
    Some(String::from_utf16_lossy(&path).trim_end_matches('\0').to_string())
}

/// `--wallpaper PATH|random`
pub fn apply(choice: &str) {
    let mut path = choice.to_string();
    if choice == "random" {
        let all = pictures();
        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
        let Some(picked) = all.get((clock / 100) as usize % all.len().max(1)) else { return };
        path = picked.clone();
    }
    if let Some(folder) = Path::new(&path).parent().filter(|folder| folder.parent() == Some(kept().as_path())) {
        let _ = mover(&["--use", &folder.to_string_lossy()]).map(|mut command| command.spawn());
        return;
    }
    if kept().join("now.txt").exists() {
        let _ = mover(&["--stop"]).map(|mut command| command.status());
    }
    let path = HSTRING::from(path);
    let flags = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    let _ = unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, Some(path.as_ptr() as *mut _), flags) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_kept_wallpapers_count_as_moving() {
        assert!(moving().iter().all(|preview| Path::new(preview).parent().and_then(Path::parent) == Some(kept().as_path())));
        assert!(!pictures_in(&entries(&windows_folder())).is_empty());
        assert!(pictures().iter().all(|picture| !Path::new(picture).starts_with(kept())));
    }
}
