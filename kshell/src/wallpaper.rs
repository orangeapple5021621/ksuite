//! Wallpaper gallery. Decoding happens in a child process; the bar reads raw thumbnails.

use crate::apps;
use kit::{slides, Sprite};
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(not(windows))]
#[path = "linux/wallpaper.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/wallpaper.rs"]
mod native;

pub use native::*;

const SIZE: usize = 168;
#[cfg(windows)]
const KINDS: [&str; 5] = ["jpg", "jpeg", "png", "bmp", "webp"];
#[cfg(not(windows))]
const KINDS: [&str; 7] = ["jpg", "jpeg", "png", "bmp", "webp", "svg", "svgz"];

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

/// The user's own pictures, or else those that the system brings along.
fn pictures() -> Vec<String> {
    let own = pictures_in(&[own_folder()]);
    if own.is_empty() { theirs() } else { own }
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
    if slides::is_due() && !is_busy() {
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
}
