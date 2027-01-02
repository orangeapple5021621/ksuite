//! What programs remember besides the settings: small files with one `name = value` in a line.

use crate::settings::folder;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn path(file: &str) -> PathBuf {
    folder().join(file).with_extension("txt")
}

fn all(file: &str) -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(path(file)).unwrap_or_default();
    text.lines().filter_map(|line| line.split_once(" = ")).map(|(name, value)| (name.into(), value.into())).collect()
}

pub fn get(file: &str, name: &str) -> Option<String> {
    all(file).remove(name)
}

/// Nothing is as good as never having been set.
pub fn set(file: &str, name: &str, value: Option<&str>) {
    let (mut all, plain) = (all(file), |text: &str| text.replace('\n', " "));
    match value {
        Some(value) => _ = all.insert(plain(name).replace(" = ", " "), plain(value)),
        None => _ = all.remove(name),
    }
    let lines: String = all.iter().map(|(name, value)| format!("{name} = {value}\n")).collect();
    let _ = std::fs::write(path(file), lines);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_is_found_again() {
        let file = format!("kit keep {}", std::process::id());
        set(&file, "folder", Some("/home/a b/c = d"));
        set(&file, "every", Some("30"));
        assert_eq!((get(&file, "folder").as_deref(), get(&file, "every").as_deref()), (Some("/home/a b/c = d"), Some("30")));
        set(&file, "every", None);
        assert_eq!((get(&file, "every"), get(&file, "folder").is_some()), (None, true));
        std::fs::remove_file(path(&file)).unwrap();
    }
}
