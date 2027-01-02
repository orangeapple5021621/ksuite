//! Which programs open a kind of file, and which one does it if nobody says more.

use super::apps::{self, App};
use super::{ini, kinds, places};
use std::io::Result;
use std::path::PathBuf;

const NAME: &str = "mimeapps.list";
const CHOSEN: &str = "Default Applications";
const ADDED: &str = "Added Associations";
const REMOVED: &str = "Removed Associations";

/// The lists in which choices are kept, those that count most first.
fn lists() -> Vec<String> {
    let desktops: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':').filter(|name| !name.is_empty()).map(|name| format!("{}-{NAME}", name.to_lowercase())).collect();
    let shared = std::env::var("XDG_CONFIG_DIRS").ok().filter(|all| !all.is_empty()).unwrap_or_else(|| "/etc/xdg".into());
    let folders = [places::config()].into_iter().chain(shared.split(':').map(PathBuf::from)).chain(places::data().into_iter().map(|folder| folder.join("applications")));
    let files = folders.flat_map(|folder| desktops.iter().map(String::as_str).chain([NAME]).map(|name| folder.join(name)).collect::<Vec<_>>());
    files.filter_map(|file| std::fs::read_to_string(file).ok()).collect()
}

fn named(lists: &[String], part: &str, kind: &str) -> Vec<String> {
    let all = lists.iter().filter_map(|text| ini::parts(text).get(part)?.get(kind).map(|ids| ids.to_string()));
    all.flat_map(|ids| ids.split(';').map(|id| id.trim().trim_end_matches(".desktop").to_string()).collect::<Vec<_>>()).filter(|id| !id.is_empty()).collect()
}

/// All programs that open a kind, the one that does it now first. Addresses are kinds as well: "x-scheme-handler/mailto".
pub fn of(kind: &str) -> Vec<App> {
    let (lists, apps) = (lists(), apps::all());
    let mut all: Vec<App> = Vec::new();
    for kind in kinds::wider(kind) {
        let (mut ids, gone) = (named(&lists, CHOSEN, &kind), named(&lists, REMOVED, &kind));
        ids.extend(named(&lists, ADDED, &kind));
        let those = apps.iter().filter(|app| app.kinds.contains(&kind) && app.is_shown && !gone.contains(&app.id));
        let found: Vec<App> = ids.iter().filter_map(|id| apps.iter().find(|app| app.id == *id)).chain(those).cloned().collect();
        for app in found {
            if !all.iter().any(|known| known.id == app.id) {
                all.push(app);
            }
        }
    }
    all
}

/// Has a program open everything of a kind from now on.
pub fn choose(kind: &str, app: &str) -> Result<()> {
    let file = places::config().join(NAME);
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    std::fs::create_dir_all(places::config())?;
    std::fs::write(file, ini::with(&before, CHOSEN, kind, Some(&format!("{app}.desktop;"))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_read_in_their_order() {
        let lists = ["[Default Applications]\na/b=one.desktop;two.desktop\n".to_string(), "[Default Applications]\na/b=three.desktop;\n[Added Associations]\na/b=four.desktop;\n".to_string()];
        assert_eq!(named(&lists, CHOSEN, "a/b"), ["one", "two", "three"]);
        assert_eq!((named(&lists, ADDED, "a/b"), named(&lists, CHOSEN, "a/c")), (vec!["four".to_string()], Vec::new()));
    }
}
