//! The wallpapers that Windows brings along, the moving ones that `kwall` keeps, and how the desktop is told.

use super::{entries, pictures_in};
use kit::registry::{set_text, text, USER};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::HSTRING;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{SetSysColors, COLOR_DESKTOP};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Where Windows keeps the colour behind everything, and its name there.
const COLOURS: (&str, &str) = (r"Control Panel\Colors", "Background");

pub fn own_folder() -> PathBuf {
    let pictures = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Pictures");
    let small = pictures.join(".yasb_wallpaper_cache");
    if small.is_dir() { small } else { pictures.join("Wallpapers") }
}

/// Those that Windows brings along.
pub fn theirs() -> Vec<String> {
    pictures_in(&entries(&windows_folder()))
}

fn windows_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default()).join(r"Web\Wallpaper")
}

/// Somebody is giving a talk, and the background is black for that.
pub fn is_busy() -> bool {
    kit::talk::is_on()
}

fn kept() -> PathBuf {
    kit::settings::folder().join("wallpapers")
}

/// The preview pictures of the moving wallpapers.
pub fn moving() -> Vec<String> {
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

/// What the desktop shows, as `show` takes it.
pub fn now() -> Option<String> {
    if let Ok(name) = std::fs::read_to_string(kept().join("now.txt")) {
        return Some(kept().join(name.trim()).join("preview").to_string_lossy().into_owned());
    }
    let mut path = [0u16; 260];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, path.len() as u32, Some(path.as_mut_ptr().cast()), Default::default()) }.ok()?;
    let path = String::from_utf16_lossy(&path).trim_end_matches('\0').to_string();
    Some(if path.is_empty() { format!("#{:06X}", colour()) } else { path })
}

/// The one behind the picture.
fn colour() -> u32 {
    let parts = text(USER, COLOURS.0, COLOURS.1).unwrap_or_default();
    parts.split(' ').filter_map(|part| part.parse::<u8>().ok()).fold(0, |all, part| all << 8 | part as u32)
}

/// A picture, or a colour such as `#204060`.
pub fn show(path: &str) {
    if let Some(folder) = Path::new(path).parent().filter(|folder| folder.parent() == Some(kept().as_path())) {
        let _ = mover(&["--use", &folder.to_string_lossy()]).map(|mut command| command.spawn());
        return;
    }
    if kept().join("now.txt").exists() {
        let _ = mover(&["--stop"]).map(|mut command| command.status());
    }
    let mut path = path;
    if let Some(colour) = path.strip_prefix('#').and_then(|colour| u32::from_str_radix(colour, 16).ok()) {
        let [_, red, green, blue] = colour.to_be_bytes();
        let _ = unsafe { SetSysColors(1, &(COLOR_DESKTOP.0), &COLORREF(u32::from_le_bytes([red, green, blue, 0]))) };
        set_text(COLOURS.0, COLOURS.1, &format!("{red} {green} {blue}"));
        path = "";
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
        assert!(!theirs().is_empty() && theirs().iter().all(|picture| !Path::new(picture).starts_with(kept())));
    }
}
