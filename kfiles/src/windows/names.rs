//! How files and folders are called in Windows.

use std::path::{Path, PathBuf};

pub const ROOT: &str = "C:\\";
pub const FORBIDDEN: [char; 9] = ['\\', '/', ':', '*', '?', '"', '<', '>', '|'];
pub const FORBIDDEN_TEXT: &str = "A name cannot have any of these in it:  \\  /  :  *  ?  \"  <  >  |";
/// Nobody can mean these where a name with folders before it is typed.
pub const FORBIDDEN_IN_PATHS: &str = "/*?\"<>|";

pub fn home() -> PathBuf {
    std::env::var("USERPROFILE").unwrap_or_default().into()
}

/// The name of a folder, or the letter of a drive.
pub fn name_of(folder: &Path) -> String {
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().trim_end_matches('\\').to_string()
}

/// What somebody means who types this. Without its backslash the letter of a drive is the folder that was open there last.
pub fn place_named(text: &str) -> PathBuf {
    if text.ends_with(':') { format!("{text}\\").into() } else { text.into() }
}

/// How a path goes on that begins with what was typed, if it is the beginning of one.
pub fn begins_a_place(typed: &str) -> Option<String> {
    let is_drive = typed.len() == 2 && typed.ends_with(':') && typed.starts_with(|c: char| c.is_ascii_alphabetic());
    (is_drive || typed == r"\\").then(|| typed.to_uppercase())
}

/// The path with backslashes only; Windows finds no icons under names typed with a slash.
pub fn tidy(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().replace('/', "\\")).components().collect()
}

/// Fills in names such as %appdata%.
pub fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.next()) {
            (Ok(value), Some(rest)) => out += &(value + rest),
            (_, rest) => out += &format!("%{name}{}", rest.map_or(String::new(), |r| format!("%{r}"))),
        }
    }
    out
}

/// Windows passes a drive as `"C:\"`, whose last quote mark counts as part of the name.
pub fn folder_named(text: &str) -> PathBuf {
    let text = text.trim_matches('"');
    if text.ends_with(':') { format!("{text}\\").into() } else { tidy(text.as_ref()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slashes_are_turned_the_way_windows_needs_them() {
        for (typed, wanted) in [("C:/Windows/Fonts/", "C:\\Windows\\Fonts"), ("C:\\", "C:\\"), ("//server/share/a", "\\\\server\\share\\a")] {
            assert_eq!(tidy(Path::new(typed)).as_os_str(), wanted);
        }
    }

    #[test]
    fn typed_paths_understand_variables() {
        std::env::set_var("KFILES_TEST", "C:\\x");
        assert_eq!(expand("%KFILES_TEST%\\y"), "C:\\x\\y");
        assert_eq!(expand("100% sure"), "100% sure");
    }
}
