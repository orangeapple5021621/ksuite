//! The picture behind the desktop's icons, still or moving.

use crate::picker;
use crate::rows::{Group, Row};
use kit::registry::{set_text, text, USER};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

const DESKTOP: &str = r"Control Panel\Desktop";
/// How a picture of another shape fills the screen, in the words Windows keeps.
const POSITIONS: [(&str, &str, &str); 5] = [
    ("Cutting its edges", "10", "0"),
    ("Leaving bars", "6", "0"),
    ("Stretching", "2", "0"),
    ("Repeating", "0", "1"),
    ("One across all screens", "22", "0"),
];

/// The wallpaper that could not be shown, and why.
static REFUSED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);

pub fn read() -> Vec<Group> {
    let mut picture = vec![
        Row::button("\u{E91B}", "Background", "Choose", || if let Some(file) = picker::ask(picker::PICTURES) {
            set_background(&file);
        }).note("The picture behind your icons"),
        Row::pick("\u{E740}", "Background fills the screen by", POSITIONS.map(|(name, ..)| name.into()).to_vec(), position(), |i| {
            let (_, style, tile) = POSITIONS[i];
            set_text(DESKTOP, "WallpaperStyle", style);
            set_text(DESKTOP, "TileWallpaper", tile);
            if let Some(file) = text(USER, DESKTOP, "WallPaper").filter(|_| chosen().is_none()) {
                set_background(&file);
            }
        }),
    ];
    picture.extend(gallery().map(|folder| {
        Row::link("\u{E8B9}", "Your wallpapers", folder.to_string_lossy()).note("Pictures in this folder show up in the bar")
    }));
    vec![Group::new("Your wallpaper", picture), Group::new("Moving wallpapers", moving())]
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
fn chosen() -> Option<PathBuf> {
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

/// The bar also puts a moving wallpaper away.
fn set_background(file: &str) {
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
