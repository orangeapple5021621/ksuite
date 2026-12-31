//! What other programs have added to the Control Panel, such as Java or the driver of a graphics card.

use crate::rows::Row;
use kit::registry::{string, subkeys, values, MACHINE, USER};
use std::path::{Path, PathBuf};
use windows::Win32::System::Registry::HKEY;

const NAMES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\ControlPanel\NameSpace";
const FILES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cpls";

pub fn read(colour: u32) -> Vec<Row> {
    let mut all: Vec<Row> = Vec::new();
    for row in with_a_command().into_iter().chain(as_files()) {
        if !all.iter().any(|known| known.title.eq_ignore_ascii_case(&row.title)) {
            all.push(row.colour(colour));
        }
    }
    if all.is_empty() {
        all.push(Row::value("\u{E74C}", "Nothing yet", "").note("Items that programs add to the Control Panel come here").colour(colour));
    }
    all.sort_by_key(|row| row.title.to_lowercase());
    all
}

/// Those that say which program to start.
fn with_a_command() -> Vec<Row> {
    let places: [(HKEY, &str, &str); 3] = [(MACHINE, "", r"SOFTWARE\Classes\CLSID"), (MACHINE, r"WOW6432Node\", r"SOFTWARE\Classes\WOW6432Node\CLSID"), (USER, "", r"Software\Classes\CLSID")];
    places.iter().flat_map(|(root, node, classes)| {
        let names = NAMES.replacen(r"SOFTWARE\", &format!(r"SOFTWARE\{node}"), 1);
        subkeys(*root, &names).into_iter().filter_map(|id| {
            let class = format!(r"{classes}\{id}");
            let line = string(*root, &format!(r"{class}\Shell\Open\Command"), "")?;
            let (program, words) = split(&line);
            let name = string(*root, &class, "").filter(|name| !name.is_empty() && !name.starts_with('@'))?;
            if !Path::new(&program).exists() || kit::program::maker(&program).is_some_and(|maker| has_an_item(&maker)) {
                return None;
            }
            let note = string(*root, &class, "InfoTip").filter(|note| !note.starts_with('@')).unwrap_or_default();
            Some(Row::program("\u{E74C}", name, program.clone(), words).note(note).icon(program))
        }).collect::<Vec<_>>()
    }).collect()
}

/// Libraries of the old kind, beside those of Windows or somewhere of their own.
fn as_files() -> Vec<Row> {
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()));
    let mut files: Vec<PathBuf> = ["System32", "SysWOW64"].iter().flat_map(|folder| std::fs::read_dir(windows.join(folder)).into_iter().flatten().flatten())
        .map(|entry| entry.path()).filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("cpl"))).collect();
    for (root, key) in [(MACHINE, FILES.to_string()), (MACHINE, FILES.replacen(r"SOFTWARE\", r"SOFTWARE\WOW6432Node\", 1)), (USER, FILES.replacen("SOFTWARE", "Software", 1))] {
        files.extend(values(root, &key).iter().filter_map(|name| string(root, &key, name)).map(|path| PathBuf::from(path.trim_matches('"'))));
    }
    files.into_iter().filter(|file| file.exists()).filter_map(|file| {
        let path = file.to_string_lossy().into_owned();
        let (name, maker) = (kit::program::description(&path)?, kit::program::maker(&path).unwrap_or_default());
        if has_an_item(&maker) {
            return None;
        }
        let folder = if path.to_lowercase().contains("syswow64") { "SysWOW64" } else { "System32" };
        let host = windows.join(folder).join("rundll32.exe").to_string_lossy().into_owned();
        Some(Row::program("\u{E74C}", name, host, format!("shell32.dll,Control_RunDLL \"{path}\"")).note(maker).icon(path))
    }).collect()
}

/// Those of Windows have items of our own already, and those of the suite stand in for them.
fn has_an_item(maker: &str) -> bool {
    maker.starts_with("Microsoft") || maker == "K Suite"
}

/// A line of a command as the program and what it is told.
fn split(line: &str) -> (String, String) {
    let line = line.trim();
    if let Some((program, words)) = line.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        return (program.into(), words.trim().into());
    }
    let end = line.to_lowercase().find(".exe").map_or(line.len(), |at| at + 4);
    (line[..end].into(), line[end..].trim().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_program_and_its_words() {
        assert_eq!(split(r#""C:\Program Files\Java\javacpl.exe" -x 1"#), (r"C:\Program Files\Java\javacpl.exe".into(), "-x 1".into()));
        assert_eq!(split(r"C:\Program Files\Java\javacpl.exe"), (r"C:\Program Files\Java\javacpl.exe".into(), String::new()));
        assert_eq!(split(r"C:\a.EXE /b"), (r"C:\a.EXE".into(), "/b".into()));
    }
}
