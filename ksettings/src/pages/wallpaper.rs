//! The picture behind the desktop's icons, still or moving.

use crate::picker;
use crate::rows::{Group, Row};
use kit::registry::{set_text, text, USER};
use kit::slides::{self, Slides};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

pub const DESKTOP: &str = r"Control Panel\Desktop";
/// How a picture of another shape fills the screen, in the words Windows keeps.
const POSITIONS: [(&str, &str, &str); 5] = [
    ("Cutting its edges", "10", "0"),
    ("Leaving bars", "6", "0"),
    ("Stretching", "2", "0"),
    ("Repeating", "0", "1"),
    ("One across all screens", "22", "0"),
];

/// How often the background can change, in minutes.
const TIMES: [(&str, u32); 8] = [("Never", 0), ("Every minute", 1), ("Every 10 minutes", 10), ("Every half hour", 30), ("Every hour", 60), ("Every 3 hours", 180), ("Every 6 hours", 360), ("Every day", 1440)];
const COLOURS: [u32; 10] = [0x000000, 0x3A3A3C, 0x8E8E93, 0xF2F2F7, 0x1F3A5F, 0x2F6FED, 0x12A5B8, 0x2B6E4F, 0x9B51E0, 0xB4552D];

/// The wallpaper that could not be shown, and why.
static REFUSED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

pub fn read() -> Vec<Group> {
    let mut picture = vec![
        Row::button("\u{E91B}", "Background", "Choose", || if let Some(file) = picker::ask(picker::PICTURES) {
            set_background(&file);
        }).note("The picture behind your icons"),
        Row::colours("\u{E790}", "One colour instead", COLOURS.to_vec(), plain().and_then(|now| COLOURS.iter().position(|colour| *colour == now)).unwrap_or(usize::MAX), |i| {
            set_background(&format!("#{:06X}", COLOURS[i]));
        }),
        Row::pick("\u{E740}", "Background fills the screen by", POSITIONS.map(|(name, ..)| name.into()).to_vec(), position(), |i| {
            let (_, style, tile) = POSITIONS[i];
            set_text(DESKTOP, "WallpaperStyle", style);
            set_text(DESKTOP, "TileWallpaper", tile);
            // Windows only looks at it when a picture is set.
            if let Some(file) = text(USER, DESKTOP, "WallPaper").filter(|file| !file.is_empty() && chosen().is_none()) {
                let slides = slides::wish();
                set_background(&file);
                slides.iter().for_each(slides::keep);
            }
        }),
    ];
    picture.extend(changing());
    picture.extend(gallery().map(|folder| {
        Row::link("\u{E8B9}", "Your wallpapers", folder.to_string_lossy()).note("Pictures in this folder show up in the bar")
    }));
    vec![Group::new("Your wallpaper", picture), Group::new("Moving wallpapers", moving())]
}

fn changing() -> Vec<Row> {
    let now = slides::wish();
    let every = now.as_ref().map_or(0, |now| now.every);
    let mut times: Vec<(String, u32)> = TIMES.map(|(name, every)| (name.into(), every)).to_vec();
    if !times.iter().any(|(_, known)| *known == every) {
        times.push((format!("Every {every} minutes"), every));
    }
    let start = now.clone().or_else(|| Some(Slides { folder: gallery()?, every: 0, is_shuffled: true }));
    let names = times.iter().map(|(name, _)| name.clone()).collect();
    let at = times.iter().position(|(_, known)| *known == every).unwrap_or(0);
    let mut rows = vec![Row::pick("\u{E8B1}", "Changes by itself", names, at, move |i| match &start {
        Some(start) if times[i].1 > 0 => change(Slides { every: times[i].1, ..start.clone() }, every == 0),
        _ => slides::stop(),
    })];
    if let Some(now) = now {
        let (other, mixed) = (now.clone(), now.clone());
        rows.extend([
            Row::button("", "Pictures from", "Change\u{2026}", move || if let Some(folder) = picker::folder() {
                change(Slides { folder: folder.into(), ..other.clone() }, true);
            }).note(now.folder.to_string_lossy()),
            Row::switch("", "In random order", now.is_shuffled, move |on| change(Slides { is_shuffled: on, ..mixed.clone() }, false)),
            Row::button("", "Another one right now", "Next", || set_background("next")),
        ]);
    }
    rows
}

fn change(slides: Slides, at_once: bool) {
    slides::keep(&slides);
    if at_once {
        set_background("next");
    }
}

/// The colour that the desktop shows instead of a picture.
pub fn plain() -> Option<u32> {
    let has_picture = chosen().is_some() || text(USER, DESKTOP, "WallPaper").is_some_and(|file| !file.is_empty());
    let parts = text(USER, r"Control Panel\Colors", "Background").filter(|_| !has_picture)?;
    Some(parts.split(' ').filter_map(|part| part.parse::<u8>().ok()).fold(0, |all, part| all << 8 | part as u32))
}

fn moving() -> Vec<Row> {
    let Some(player) = kit::sibling("kwall.exe") else { return Vec::new() };
    let (now, refused) = (chosen(), REFUSED.lock().unwrap().clone());
    let mut rows = Vec::new();
    if now.is_some() {
        let player = player.clone();
        rows.push(Row::switch("\u{E768}", "Moving wallpaper", true, move |_| _ = command(&player, &["--stop"]).status()).note("Off brings back your picture from before"));
    }
    let listed = command(&player, &["--list"]).output().map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let found = found(&listed);
    if found.is_empty() {
        rows.push(Row::value("\u{E946}", "Nothing to choose from yet", "").note("Shows what you have from Wallpaper Engine: single pictures that sway or flow"));
    }
    rows.extend(found.into_iter().map(|(folder, title)| {
        if folder.file_name() == now.as_deref().map(Path::as_os_str) {
            return Row::value("\u{E91B}", title, "In use");
        }
        let why = refused.as_ref().filter(|(which, _)| *which == folder).map(|(_, why)| why.clone()).unwrap_or_default();
        let player = player.clone();
        Row::button("\u{E91B}", title, "Use", move || show(&player, &folder)).note(why)
    }));
    rows
}

fn show(player: &str, folder: &Path) {
    let shown = command(player, &["--use", &folder.to_string_lossy()]).status().is_ok_and(|status| status.success());
    let why = || std::fs::read_to_string(kit::settings::folder().join("wallpaper problem.txt")).unwrap_or("It could not be shown".into());
    *REFUSED.lock().unwrap() = (!shown).then(|| (folder.to_path_buf(), why()));
}

/// Folder and title, one wallpaper per line.
fn found(listed: &str) -> Vec<(PathBuf, String)> {
    listed.lines().filter_map(|line| line.split_once('\t')).map(|(folder, title)| (folder.into(), title.into())).collect()
}

fn command(program: &str, arguments: &[&str]) -> Command {
    let mut command = Command::new(program);
    command.args(arguments).creation_flags(CREATE_NO_WINDOW.0);
    command
}

/// The name of the moving wallpaper that is on.
pub fn chosen() -> Option<PathBuf> {
    let name = std::fs::read_to_string(kit::settings::folder().join(r"wallpapers\now.txt")).ok()?;
    Some(name.trim().into())
}

/// The folder that the bar shows pictures from.
fn gallery() -> Option<PathBuf> {
    let folder = PathBuf::from(std::env::var_os("USERPROFILE")?).join(r"Pictures\Wallpapers");
    std::fs::create_dir_all(&folder).ok().map(|_| folder)
}

fn position() -> usize {
    let now = (text(USER, DESKTOP, "WallpaperStyle").unwrap_or_default(), text(USER, DESKTOP, "TileWallpaper").unwrap_or_default());
    POSITIONS.iter().position(|(_, style, tile)| (*style, *tile) == (now.0.as_str(), now.1.as_str())).unwrap_or(0)
}

/// A picture, a colour such as `#204060`, or `next`. The bar also puts a moving wallpaper away.
pub fn set_background(file: &str) {
    if let Some(bar) = kit::sibling("kshell.exe") {
        let _ = command(&bar, &["--wallpaper", file]).status();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_becomes_wallpapers() {
        let listed = "C:\\a b\\1\tSnow\tand rain\nnonsense\nD:\\2\tNo name\n";
        assert_eq!(found(listed), [(r"C:\a b\1".into(), "Snow\tand rain".to_string()), (r"D:\2".into(), "No name".to_string())]);
    }
}
