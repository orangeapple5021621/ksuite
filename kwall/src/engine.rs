//! Finds the wallpapers that Wallpaper Engine has put on this PC.

use crate::package::Package;
use crate::scene::Scene;
use kit::registry::{string, USER};
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Data::Json::JsonObject;

const WORKSHOP: &str = r"steamapps\workshop\content\431960";

/// The folders of those that can be shown here and that move, with their titles.
pub fn wallpapers() -> Vec<(PathBuf, String)> {
    let Some(steam) = string(USER, r"Software\Valve\Steam", "SteamPath").map(PathBuf::from) else { return Vec::new() };
    let list = std::fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")).unwrap_or_default();
    let mut libraries = libraries(&list);
    if libraries.is_empty() {
        libraries.push(steam);
    }
    let folders = libraries.iter().flat_map(|library| std::fs::read_dir(library.join(WORKSHOP)).into_iter().flatten().flatten());
    let mut found: Vec<_> = folders.map(|folder| folder.path()).filter(|folder| moves(folder)).map(|folder| {
        let title = title(&folder);
        (folder, title)
    }).collect();
    found.sort_by_cached_key(|(_, title)| title.to_lowercase());
    found
}

fn moves(folder: &Path) -> bool {
    let scene = Package::open(&folder.join("scene.pkg")).and_then(|package| Scene::read(&package));
    scene.is_ok_and(|scene| scene.shake.is_some() || scene.flow.is_some())
}

fn title(folder: &Path) -> String {
    let about = std::fs::read_to_string(folder.join("project.json")).unwrap_or_default();
    let title = JsonObject::Parse(&HSTRING::from(about.trim_start_matches('\u{FEFF}'))).and_then(|about| about.GetNamedString(&"title".into()));
    let title = title.map(|title| title.to_string().split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
    if title.is_empty() { "No name".into() } else { title }
}

/// The folders of Steam's own list, which writes `"path"  "D:\\Games"`.
fn libraries(list: &str) -> Vec<PathBuf> {
    let path = |line: &str| Some(line.trim().strip_prefix("\"path\"")?.trim().trim_matches('"').replace(r"\\", r"\").into());
    list.lines().filter_map(path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_tells_its_folders() {
        let list = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\Games\"\n\t}\n}";
        assert_eq!(libraries(list), [PathBuf::from(r"C:\Program Files (x86)\Steam"), PathBuf::from(r"D:\Games")]);
        assert!(libraries("").is_empty());
    }

    #[test]
    fn titles_are_one_line() {
        let folder = std::env::temp_dir().join(format!("kwall title {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        assert_eq!(title(&folder), "No name");
        std::fs::write(folder.join("project.json"), "\u{FEFF}{\"general\": {\"title\": \"no\"}, \"title\": \" Snow\\n in  May\"}").unwrap();
        assert_eq!(title(&folder), "Snow in May");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// `cargo test -p kwall time_to_look -- --ignored --nocapture`: only reads.
    #[test]
    #[ignore = "looks through this PC's own wallpapers"]
    fn time_to_look() {
        let start = std::time::Instant::now();
        println!("{} in {:?}", wallpapers().len(), start.elapsed());
    }
}
