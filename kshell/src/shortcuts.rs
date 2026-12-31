//! The programs in the Start menu's folders. Windows only takes new ones into its own list while Explorer runs.

use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;

const ID: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xB9B4B3FC_2B51_4A42_B5D8_324146AFCF25), pid: 2 };
const ARGUMENTS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x436F2667_14E2_4FEB_B30A_146C53B5B674), pid: 100 };
const PROGRAMS: [&str; 5] = ["exe", "bat", "cmd", "com", "msc"];
/// Folders that Windows writes as a number in the ids it gives to programs. Longer ones come first.
const FOLDERS: [(&str, &str, &str); 5] = [
    ("SystemRoot", r"\System32", "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}"),
    ("SystemRoot", r"\SysWOW64", "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}"),
    ("SystemRoot", "", "{F38BF404-1D43-42F2-9305-67DE0B28FC23}"),
    ("ProgramFiles(x86)", "", "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}"),
    ("ProgramFiles", "", "{6D809377-6AF0-444B-8957-A3773F02200E}"),
];

#[derive(Debug, PartialEq)]
pub struct Shortcut {
    pub name: String,
    /// What Windows would call it in its list.
    pub id: String,
    /// What starts it: the program itself, or the shortcut if that says more than which one.
    pub start: String,
}

pub fn all() -> Vec<Shortcut> {
    let mut found = Vec::new();
    for folder in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
        let place = unsafe { SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) }.map(|place| unsafe { taken(place) });
        place.iter().for_each(|place| gather(Path::new(place), &mut found));
    }
    found
}

/// Where the program of an entry in Windows' list is, if that is a file.
pub fn target(item: &IShellItem) -> Option<PathBuf> {
    let target = text(&item.cast().ok()?, &TARGET)?;
    (target.get(1..3) == Some(":\\")).then(|| target.into())
}

fn gather(folder: &Path, found: &mut Vec<Shortcut>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            // What is in there starts with Windows and is no program to look for.
            if !path.ends_with("Startup") {
                gather(&path, found);
            }
            continue;
        }
        let kind = path.extension().unwrap_or_default().to_ascii_lowercase();
        found.extend(if kind == "lnk" { program(&path) } else if kind == "url" { link(&path) } else { None });
    }
}

fn program(path: &Path) -> Option<Shortcut> {
    let item: IShellItem2 = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    let target = PathBuf::from(text(&item, &TARGET)?);
    let is_program = target.extension().is_some_and(|kind| PROGRAMS.iter().any(|program| kind.eq_ignore_ascii_case(program)));
    if !is_program || !target.is_file() {
        return None;
    }
    let says_more = text(&item, &ARGUMENTS).is_some_and(|arguments| !arguments.trim().is_empty());
    let target = target.to_string_lossy().into_owned();
    let id = text(&item, &ID).filter(|id| !id.is_empty()).unwrap_or_else(|| id_of(&target, |name| std::env::var(name).ok()));
    Some(Shortcut { name: name(path), id, start: if says_more { path.to_string_lossy().into_owned() } else { target } })
}

/// Games of some stores are links to that store.
fn link(path: &Path) -> Option<Shortcut> {
    let text = std::fs::read(path).ok()?;
    let text = String::from_utf8_lossy(&text);
    let address = text.lines().find_map(|line| line.strip_prefix("URL="))?.trim();
    Some(Shortcut { name: name(path), id: address.into(), start: path.to_string_lossy().into_owned() })
}

fn name(path: &Path) -> String {
    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

fn id_of(target: &str, variable: impl Fn(&str) -> Option<String>) -> String {
    let inside = |(name, below, id): &(&str, &str, &str)| {
        let folder = variable(name)? + below;
        let rest = target.get(folder.len()..).filter(|rest| rest.starts_with('\\') && target[..folder.len()].eq_ignore_ascii_case(&folder))?;
        Some(format!("{id}{rest}"))
    };
    FOLDERS.iter().find_map(inside).unwrap_or_else(|| target.into())
}

fn text(item: &IShellItem2, key: &PROPERTYKEY) -> Option<String> {
    unsafe { item.GetString(key).ok().map(|text| taken(text)) }
}

unsafe fn taken(text: PWSTR) -> String {
    let own = text.to_string().unwrap_or_default();
    CoTaskMemFree(Some(text.0.cast()));
    own
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_look_like_those_of_windows() {
        let id = |target: &str| id_of(target, |name| Some(match name { "SystemRoot" => r"C:\Windows", "ProgramFiles" => r"C:\Program Files", _ => r"C:\Program Files (x86)" }.into()));
        assert_eq!(id(r"C:\Program Files\A b\c.exe"), r"{6D809377-6AF0-444B-8957-A3773F02200E}\A b\c.exe");
        assert_eq!(id(r"C:\Program Files (x86)\A\c.exe"), r"{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}\A\c.exe");
        assert_eq!(id(r"c:\windows\system32\cmd.exe"), r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\cmd.exe");
        assert_eq!((id(r"C:\Windows\regedit.exe"), id(r"D:\g.exe")), (r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\regedit.exe".into(), r"D:\g.exe".into()));
    }

    #[test]
    fn links_of_stores_are_read() {
        let folder = std::env::temp_dir().join(format!("kshell links {}", std::process::id()));
        std::fs::create_dir_all(folder.join("Store")).unwrap();
        std::fs::write(folder.join("Store").join("A game.url"), "[InternetShortcut]\r\nIDList=\r\nURL=steam://rungameid/4\r\n").unwrap();
        std::fs::write(folder.join("readme.txt"), "").unwrap();
        let mut found = Vec::new();
        gather(&folder, &mut found);
        assert_eq!(found.iter().map(|one| (one.name.as_str(), one.id.as_str())).collect::<Vec<_>>(), [("A game", "steam://rungameid/4")]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
