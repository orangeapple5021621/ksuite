//! Wallpaper gallery: pictures, and moving wallpapers that `kwall` keeps. Decoding happens in a
//! child process; the bar reads raw thumbnails.

use crate::apps;
use kit::registry::{set_text, text, USER};
use kit::{slides, Sprite};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::HSTRING;
use windows::Win32::Foundation::COLORREF;
use windows::Win32::Graphics::Gdi::{SetSysColors, COLOR_DESKTOP};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIZE: usize = 168;
/// Where Windows keeps the colour behind everything, and its name there.
const COLOURS: (&str, &str) = (r"Control Panel\Colors", "Background");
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

/// The one after `now`, or any other one.
fn following<'a>(all: &'a [String], now: &str, is_shuffled: bool, chance: usize) -> Option<&'a String> {
    let at = all.iter().position(|picture| picture.eq_ignore_ascii_case(now));
    let count = all.len();
    match at {
        Some(_) if count < 2 => None,
        Some(at) => all.get((at + if is_shuffled { 1 + chance % (count - 1) } else { 1 }) % count),
        None => all.get(if is_shuffled { chance % count.max(1) } else { 0 }),
    }
}

fn chance() -> usize {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| (time.as_nanos() / 100) as usize)
}

/// Has the background change if it is time for that.
pub fn see_to_slides() {
    if slides::is_due() && !kit::talk::is_on() {
        crate::spawn(&["--wallpaper", "next"]);
    }
}

/// `--wallpaper PATH|#RRGGBB|random|next`: only the last one leaves the background changing by itself.
pub fn apply(choice: &str) {
    let now = now().unwrap_or_default();
    if choice == "next" {
        let Some(slides) = slides::wish() else { return };
        // Also when there is nothing else to show, or it would be tried again and again.
        slides::has_changed();
        let folders: Vec<PathBuf> = std::iter::once(slides.folder.clone()).chain(entries(&slides.folder)).collect();
        if let Some(next) = following(&pictures_in(&folders), &now, slides.is_shuffled, chance()) {
            show(next);
        }
        return;
    }
    slides::stop();
    match choice {
        "random" => _ = following(&pictures(), &now, true, chance()).map(|picked| show(picked)),
        _ => show(choice),
    }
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
    fn one_picture_follows_another() {
        let all = ["a", "b", "c"].map(String::from);
        let next = |now, is_shuffled, chance| following(&all, now, is_shuffled, chance).map(String::as_str);
        assert_eq!([next("a", false, 0), next("C", false, 0), next("else", false, 0)], [Some("b"), Some("a"), Some("a")]);
        assert!((0..9).all(|chance| next("b", true, chance).is_some_and(|picked| picked != "b")));
        assert_eq!((following(&all[..1], "a", true, 5), following(&[], "a", true, 5)), (None, None));
    }

    #[test]
    fn only_kept_wallpapers_count_as_moving() {
        assert!(moving().iter().all(|preview| Path::new(preview).parent().and_then(Path::parent) == Some(kept().as_path())));
        assert!(!pictures_in(&entries(&windows_folder())).is_empty());
        assert!(pictures().iter().all(|picture| !Path::new(picture).starts_with(kept())));
    }
}
