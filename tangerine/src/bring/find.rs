//! Which other browsers there are on this PC, and who uses them.

use super::parsed;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Chromium,
    Firefox,
}

#[derive(Clone, Debug)]
pub struct Profile {
    pub browser: &'static str,
    /// What the user calls this profile. Nothing if the browser has only one.
    pub name: String,
    pub folder: PathBuf,
    pub kind: Kind,
}

const LOCAL: &str = "LOCALAPPDATA";
const ROAMING: &str = "APPDATA";
const BROWSERS: [(&str, &str, &str, Kind); 13] = [
    ("Brave", LOCAL, r"BraveSoftware\Brave-Browser\User Data", Kind::Chromium),
    ("Opera", ROAMING, r"Opera Software\Opera Stable", Kind::Chromium),
    ("Opera GX", ROAMING, r"Opera Software\Opera GX Stable", Kind::Chromium),
    ("Chrome", LOCAL, r"Google\Chrome\User Data", Kind::Chromium),
    ("Edge", LOCAL, r"Microsoft\Edge\User Data", Kind::Chromium),
    ("Firefox", ROAMING, r"Mozilla\Firefox\Profiles", Kind::Firefox),
    ("Vivaldi", LOCAL, r"Vivaldi\User Data", Kind::Chromium),
    ("Arc", LOCAL, r"Packages\TheBrowserCompany.Arc_ttt1ap7aakyb4\LocalCache\Local\Arc\User Data", Kind::Chromium),
    ("Chromium", LOCAL, r"Chromium\User Data", Kind::Chromium),
    ("Yandex", LOCAL, r"Yandex\YandexBrowser\User Data", Kind::Chromium),
    ("Zen", ROAMING, r"zen\Profiles", Kind::Firefox),
    ("LibreWolf", ROAMING, r"librewolf\Profiles", Kind::Firefox),
    ("Waterfox", ROAMING, r"Waterfox\Profiles", Kind::Firefox),
];
/// Opera keeps the profiles of its side bar here.
const ASIDE: &str = "_side_profiles";
/// These hold nothing of anybody.
const NOBODYS: [&str; 2] = ["Guest Profile", "System Profile"];

pub fn all() -> Vec<Profile> {
    BROWSERS.iter().flat_map(|(browser, root, path, kind)| std::env::var_os(root).map(|root| of(browser, &PathBuf::from(root).join(path), *kind))).flatten().collect()
}

fn of(browser: &'static str, base: &Path, kind: Kind) -> Vec<Profile> {
    let mut folders = match kind {
        Kind::Chromium => [vec![base.to_path_buf()], inside(base), inside(&base.join(ASIDE)).iter().flat_map(|side| [vec![side.clone()], inside(side)].concat()).collect()].concat(),
        Kind::Firefox => inside(base),
    };
    folders.retain(|folder| has_something(folder, kind) && !NOBODYS.iter().any(|name| folder.ends_with(name)));
    let is_alone = folders.len() == 1;
    let known = parsed(&base.join("Local State")).unwrap_or_default();
    let named = |folder: &Path| {
        let own = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match kind {
            Kind::Chromium => known["profile"]["info_cache"][&own]["name"].as_str().map_or(own, String::from),
            // Such as `x4fn2kq1.default-release`.
            Kind::Firefox => own.split_once('.').map_or(own.clone(), |(_, name)| name.into()),
        }
    };
    folders.into_iter().map(|folder| Profile { browser, name: if is_alone { String::new() } else { named(&folder) }, folder, kind }).collect()
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect();
    all.sort_by_key(|folder| (!folder.ends_with("Default"), folder.as_os_str().len(), folder.clone()));
    all
}

fn has_something(folder: &Path, kind: Kind) -> bool {
    match kind {
        Kind::Chromium => folder.join("Bookmarks").exists() || folder.join("History").exists(),
        Kind::Firefox => folder.join("places.sqlite").exists(),
    }
}

impl Profile {
    pub fn title(&self) -> String {
        if self.name.is_empty() { self.browser.into() } else { format!("{} \u{2013} {}", self.browser, self.name) }
    }

    /// Tells it from all others.
    pub fn key(&self) -> String {
        let folder = self.folder.to_string_lossy();
        let sum = folder.bytes().fold(0xcbf2_9ce4_8422_2325u64, |sum, byte| (sum ^ byte as u64).wrapping_mul(0x100_0000_01b3));
        format!("{sum:016x}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_have_their_names() {
        let base = std::env::temp_dir().join(format!("tangerine finds {}", std::process::id()));
        for folder in ["Default", "Profile 2", "Guest Profile", "Crashpad"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        assert!(of("Brave", &base, Kind::Chromium).is_empty() && of("Brave", &base.join("nothing"), Kind::Chromium).is_empty());
        std::fs::write(base.join("Default/History"), "").unwrap();
        std::fs::write(base.join("Guest Profile/History"), "").unwrap();
        assert_eq!(of("Brave", &base, Kind::Chromium)[0].title(), "Brave");
        std::fs::write(base.join("Profile 2/Bookmarks"), "").unwrap();
        std::fs::write(base.join("Local State"), r#"{"profile":{"info_cache":{"Default":{"name":"Home"}}}}"#).unwrap();
        let all = of("Brave", &base, Kind::Chromium);
        assert_eq!(all.iter().map(Profile::title).collect::<Vec<_>>(), ["Brave \u{2013} Home", "Brave \u{2013} Profile 2"]);
        assert!(all[0].key() != all[1].key() && all[0].key().len() == 16);
        std::fs::remove_dir_all(base).unwrap();
    }
}
