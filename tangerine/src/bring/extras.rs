//! Extensions of other browsers. They can't be moved as they are, but the store has most of them.

use super::find::{Kind, Profile};
use super::parsed;
use std::path::Path;

/// These would do once more what Tangerine does by itself.
const SHIELDS: [&str; 12] = ["adblock", "ad block", "adguard", "ublock", "ghostery", "privacy badger", "duckduckgo", "disconnect", "trackers", "fair ads", "poper blocker", "total adblock"];

#[derive(Debug, PartialEq)]
pub struct Extra {
    pub id: String,
    pub name: String,
    pub is_shield: bool,
}

/// Those from the store that `own` doesn't have.
pub fn missing(from: &Profile, own: &Path) -> Vec<Extra> {
    if from.kind != Kind::Chromium {
        return Vec::new();
    }
    let all = std::fs::read_dir(from.folder.join("Extensions")).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
    let is_id = |id: &String| id.len() == 32 && id.bytes().all(|letter| (b'a'..=b'p').contains(&letter));
    let mut all: Vec<Extra> = all.filter(is_id).filter(|id| !own.join("Extensions").join(id).exists()).filter_map(|id| about(&from.folder.join("Extensions").join(&id), id)).collect();
    all.sort_by_key(|extra| (extra.is_shield, extra.name.to_lowercase()));
    all
}

fn about(folder: &Path, id: String) -> Option<Extra> {
    let version = std::fs::read_dir(folder).ok()?.flatten().map(|entry| entry.path()).filter(|path| path.join("manifest.json").exists()).max()?;
    let about = parsed(&version.join("manifest.json"))?;
    let is_ours = about["update_url"].as_str().is_some_and(|address| address.contains("clients2.google.com")) && about["theme"].is_null() && about["app"].is_null();
    let name = about["name"].as_str().filter(|_| is_ours)?;
    let name = match name.strip_prefix("__MSG_").and_then(|key| key.strip_suffix("__")) {
        Some(key) => translated(&version, about["default_locale"].as_str()?, key)?,
        None => name.to_string(),
    };
    let small = name.to_lowercase();
    Some(Extra { id, is_shield: SHIELDS.iter().any(|word| small.contains(word)), name })
}

fn translated(version: &Path, language: &str, key: &str) -> Option<String> {
    let words = ["en", "en_US", language].iter().find_map(|language| parsed(&version.join("_locales").join(language).join("messages.json")))?;
    let (_, words) = words.as_object()?.iter().find(|(name, _)| name.eq_ignore_ascii_case(key))?;
    words["message"].as_str().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_are_named_and_shields_come_last() {
        let base = std::env::temp_dir().join(format!("tangerine extras {}", std::process::id()));
        let (theirs, own) = (base.join("theirs"), base.join("own"));
        let made = |id: &str, about: &str| {
            let folder = theirs.join("Extensions").join(id).join("1.0_0");
            std::fs::create_dir_all(folder.join("_locales/en")).unwrap();
            std::fs::write(folder.join("manifest.json"), about).unwrap();
            std::fs::write(folder.join("_locales/en/messages.json"), r#"{"AppName":{"message":"Zoom out"}}"#).unwrap();
        };
        let store = r#""update_url":"https://clients2.google.com/service/update2/crx""#;
        let [a, b, c, d] = ["a", "b", "c", "d"].map(|letter| letter.repeat(32));
        made(&a, &format!(r#"{{"name":"AdBlock","default_locale":"en",{store}}}"#));
        made(&b, &format!(r#"{{"name":"__MSG_appName__","default_locale":"en",{store}}}"#));
        made(&c, r#"{"name":"From elsewhere"}"#);
        made(&d, &format!(r#"{{"name":"Already here",{store}}}"#));
        made("Temp", "{}");
        std::fs::create_dir_all(own.join("Extensions").join(&d)).unwrap();
        let from = Profile { browser: "Brave", name: String::new(), folder: theirs, kind: Kind::Chromium };
        assert_eq!(missing(&from, &own), [Extra { id: b, name: "Zoom out".into(), is_shield: false }, Extra { id: a, name: "AdBlock".into(), is_shield: true }]);
        std::fs::remove_dir_all(base).unwrap();
    }
}
