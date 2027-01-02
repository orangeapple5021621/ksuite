//! How files and folders are called here.

use crate::native::bin;
use std::path::{Path, PathBuf};

pub const ROOT: &str = "/";
pub const FORBIDDEN: [char; 2] = ['/', '\0'];
pub const FORBIDDEN_TEXT: &str = "A name cannot have a  /  in it";
/// Nobody can mean these where a name with folders before it is typed.
pub const FORBIDDEN_IN_PATHS: &str = "\0";

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| ROOT.into(), PathBuf::from)
}

pub fn name_of(folder: &Path) -> String {
    folder.file_name().map_or_else(|| "System".into(), |name| name.to_string_lossy().into_owned())
}

/// What somebody means who types this.
pub fn place_named(text: &str) -> PathBuf {
    kit::uri::to_path(text).unwrap_or_else(|| text.into())
}

/// How a path goes on that begins with what was typed, if it is the beginning of one.
pub fn begins_a_place(typed: &str) -> Option<String> {
    matches!(typed, "/" | "~").then(|| typed.into())
}

/// The path without what means nothing in it.
pub fn tidy(path: &Path) -> PathBuf {
    if bin::is(path) { bin::PLACE.into() } else { path.components().collect() }
}

/// Fills in the user's own folder for a wave, and names such as $HOME.
pub fn expand(text: &str) -> String {
    if let Some(rest) = text.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with('/')) {
        return format!("{}{}", home().display(), expand(rest));
    }
    let mut parts = text.split('$');
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let plain = part.strip_prefix('{').and_then(|inner| inner.split_once('}'));
        let end = part.find(|letter: char| !letter.is_ascii_alphanumeric() && letter != '_').unwrap_or(part.len());
        let (name, rest) = plain.unwrap_or_else(|| part.split_at(end));
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => out += &(value + rest),
            _ => out += &format!("${part}"),
        }
    }
    out
}

/// The folder that another program names.
pub fn folder_named(text: &str) -> PathBuf {
    let place = tidy(&place_named(text));
    if bin::is(&place) { place } else { std::path::absolute(&place).unwrap_or(place) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_ways_of_writing_a_path_are_filled_in() {
        let home = home().display().to_string();
        assert_eq!((expand("~/a b"), expand("$HOME/x"), expand("${HOME}x")), (format!("{home}/a b"), format!("{home}/x"), format!("{home}x")));
        assert_eq!((expand("a~"), expand("~a"), expand("5$"), expand("$no such/$")), ("a~".into(), "~a".into(), "5$".into(), "$no such/$".into()));
    }

    #[test]
    fn folders_are_known_however_they_are_named() {
        assert_eq!((folder_named("file:///a%20b/"), folder_named("/a//b/./"), folder_named("trash:///")), ("/a b".into(), "/a/b".into(), bin::PLACE.into()));
        assert_eq!((name_of("/".as_ref()), name_of("/a/b.c".as_ref())), ("System".into(), "b.c".into()));
    }
}
