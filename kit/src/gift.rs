//! Files that somebody else gives: with a harmless name, never over another file, and marked as coming from outside.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

pub fn downloads() -> Option<PathBuf> {
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Downloads, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let folder = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0.cast()));
        folder
    }
}

/// A name that somebody else chose, without anything that leads elsewhere.
pub fn tame(name: &str) -> String {
    let safe: String = name.chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|\u{202A}\u{202B}\u{202D}\u{202E}\u{2066}\u{2067}\u{2068}".contains(*c)).take(120).collect();
    let safe = safe.trim_matches(['.', ' ']);
    let base = safe.split('.').next().unwrap_or_default().to_uppercase();
    let is_device = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL") || base.len() == 4 && (base.starts_with("COM") || base.starts_with("LPT"));
    if safe.is_empty() || is_device { format!("File {safe}").trim_end().into() } else { safe.into() }
}

/// A new file in `folder` that is called as much like `name` as possible.
pub fn create(folder: &Path, name: &str) -> io::Result<(PathBuf, File)> {
    let name = tame(name);
    let (stem, end) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(stem, end)| (stem, format!(".{end}")));
    let names = std::iter::once(name.clone()).chain((2..1000).map(|i| format!("{stem} ({i}){end}")));
    for path in names.map(|name| folder.join(name)) {
        match File::create_new(&path) {
            Err(problem) if problem.kind() == io::ErrorKind::AlreadyExists => {}
            made => return made.map(|file| (path, file)),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Windows warns before it starts something that came from outside.
pub fn mark(path: &Path) {
    let _ = std::fs::write(format!("{}:Zone.Identifier", path.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_where_they_belong() {
        assert_eq!(tame("..\\..\\a.txt"), "a.txt");
        assert_eq!(tame("photo\u{202E}gpj.exe"), "photogpj.exe");
        assert_eq!(tame("nul.txt"), "File nul.txt");
        assert_eq!(tame("  ..  "), "File");
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = std::env::temp_dir().join(format!("kit gift {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let names: Vec<_> = (0..3).map(|_| create(&folder, "../a.b.txt").unwrap().0.file_name().unwrap().to_os_string()).collect();
        assert_eq!(names, ["a.b.txt", "a.b (2).txt", "a.b (3).txt"]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
