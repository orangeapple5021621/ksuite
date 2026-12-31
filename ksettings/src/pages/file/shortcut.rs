//! Where a shortcut leads, for shortcuts to programs and to websites.

use super::{complain, ending};
use crate::picker;
use crate::rows::{Group, Row};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ, STGM_READWRITE};
use windows::Win32::System::WindowsProgramming::{GetPrivateProfileStringW, WritePrivateProfileStringW};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{SHOW_WINDOW_CMD, SW_SHOWMAXIMIZED, SW_SHOWMINNOACTIVE, SW_SHOWNORMAL};

const LINK: &str = "\u{E71B}";
const SIZES: [(&str, SHOW_WINDOW_CMD); 3] = [("As usual", SW_SHOWNORMAL), ("Filling the screen", SW_SHOWMAXIMIZED), ("Out of sight", SW_SHOWMINNOACTIVE)];

pub fn group(path: &Path) -> Option<Group> {
    let rows = match ending(path)?.as_str() {
        ".lnk" => program(path).ok()?,
        ".url" => website(path),
        _ => return None,
    };
    Some(Group::new("Shortcut", rows))
}

fn website(path: &Path) -> Vec<Row> {
    let (file, mut units) = (HSTRING::from(path), [0; 2048]);
    let long = unsafe { GetPrivateProfileStringW(w!("InternetShortcut"), w!("URL"), None, Some(&mut units), &file) };
    vec![Row::field(LINK, "Leads to", String::from_utf16_lossy(&units[..long as usize]), "An address", move |address| {
        if unsafe { WritePrivateProfileStringW(w!("InternetShortcut"), w!("URL"), &HSTRING::from(address), &file) }.is_err() {
            complain("The shortcut could not be changed");
        }
    })]
}

fn program(path: &Path) -> Result<Vec<Row>> {
    let (target, words, folder, size, flags);
    unsafe {
        let link = Link::open(path, false)?;
        target = read(|units| link.shortcut.GetPath(units, &mut WIN32_FIND_DATAW::default(), SLGP_RAWPATH.0 as u32));
        words = read(|units| link.shortcut.GetArguments(units));
        folder = read(|units| link.shortcut.GetWorkingDirectory(units));
        size = link.shortcut.GetShowCmd()?;
        flags = link.shortcut.cast::<IShellLinkDataList>()?.GetFlags()?;
    }
    let field = |glyph, title: &str, text: String, hint: &'static str, set: fn(&IShellLinkW, &HSTRING) -> Result<()>| {
        let path = path.to_path_buf();
        Row::field(glyph, title, text, hint, move |text| change(&path, |shortcut| set(shortcut, &HSTRING::from(text))))
    };
    let at = path.to_path_buf();
    // Apps from the Store have no file that one could name.
    let mut rows = match target.is_empty() {
        true => vec![Row::value(LINK, "Leads to", "An app or a place of Windows")],
        false => {
            let file = PathBuf::from(opened(&target));
            vec![
                field(LINK, "Leads to", target, "A file or a folder", |shortcut, to| unsafe { shortcut.SetPath(&HSTRING::from(to.to_string_lossy().trim_matches('"'))) }),
                Row::button("\u{E8B7}", "Where that is", "Show", move || kit::show_in_folder(&file)),
                field("\u{E756}", "It is told", words, "Nothing", |shortcut, words| unsafe { shortcut.SetArguments(words) }),
                field("\u{E8B7}", "Works in the folder", folder, "Its own", |shortcut, folder| unsafe { shortcut.SetWorkingDirectory(folder) }),
            ]
        }
    };
    let chosen = SIZES.iter().position(|(_, how)| *how == size).unwrap_or(0);
    rows.push(Row::pick("\u{E737}", "Its window opens", SIZES.iter().map(|(name, _)| name.to_string()).collect(), chosen, {
        let at = at.clone();
        move |i| change(&at, |shortcut| unsafe { shortcut.SetShowCmd(SIZES[i].1) })
    }));
    if rows.len() > 2 {
        rows.push(Row::switch("\u{EA18}", "As an administrator", flags & SLDF_RUNAS_USER.0 as u32 != 0, {
            let at = at.clone();
            move |on| change(&at, |shortcut| unsafe {
                let list: IShellLinkDataList = shortcut.cast()?;
                let flags = list.GetFlags()? & !(SLDF_RUNAS_USER.0 as u32);
                list.SetFlags(flags | if on { SLDF_RUNAS_USER.0 as u32 } else { 0 })
            })
        }).note("Only when it is opened with this shortcut"));
    }
    rows.push(Row::button("\u{E8B9}", "A picture of its own", "Choose\u{2026}", move || if let Some(file) = picker::ask(picker::ICONS) {
        change(&at, |shortcut| unsafe { shortcut.SetIconLocation(&HSTRING::from(&file), 0) });
    }));
    Ok(rows)
}

struct Link {
    shortcut: IShellLinkW,
    file: IPersistFile,
}

impl Link {
    unsafe fn open(path: &Path, to_change: bool) -> Result<Self> {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = shortcut.cast()?;
        file.Load(&HSTRING::from(path), if to_change { STGM_READWRITE } else { STGM_READ })?;
        Ok(Self { shortcut, file })
    }
}

fn change(path: &Path, act: impl FnOnce(&IShellLinkW) -> Result<()>) {
    let done = unsafe { Link::open(path, true) }.and_then(|link| {
        act(&link.shortcut)?;
        unsafe { link.file.Save(PCWSTR::null(), true) }
    });
    if done.is_err() {
        complain("The shortcut could not be changed");
    }
}

fn read(what: impl FnOnce(&mut [u16]) -> Result<()>) -> String {
    let mut units = [0; 2048];
    let read = what(&mut units);
    let long = units.iter().position(|unit| *unit == 0).filter(|_| read.is_ok()).unwrap_or(0);
    String::from_utf16_lossy(&units[..long])
}

/// With names such as `%windir%` filled in.
fn opened(path: &str) -> String {
    let mut units = [0; 2048];
    let long = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(&HSTRING::from(path), Some(&mut units)) };
    String::from_utf16_lossy(&units[..(long as usize).saturating_sub(1).min(units.len())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{Change, Control};

    #[test]
    fn a_shortcut_is_read_and_changed() {
        crate::worker::prepare();
        let file = std::env::temp_dir().join(format!("ksettings link {}.lnk", std::process::id()));
        unsafe {
            let new: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            new.SetPath(w!(r"%windir%\System32\where.exe")).unwrap();
            new.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(file.as_path()), true).unwrap();
        }
        let row = |title: &str| group(&file).unwrap().rows.into_iter().find(|row| row.title == title).unwrap();
        let text = |title: &str| if let Control::Field { text, .. } = row(title).control { text } else { panic!() };
        assert!(text("Leads to").to_lowercase().ends_with(r"\system32\where.exe") && text("It is told").is_empty());
        row("It is told").act.unwrap()(Change::Text("/?".into()));
        row("Works in the folder").act.unwrap()(Change::Text(r"C:\Windows".into()));
        row("Its window opens").act.unwrap()(Change::Pick(1));
        row("As an administrator").act.unwrap()(Change::On(true));
        assert_eq!((text("It is told").as_str(), text("Works in the folder").as_str()), ("/?", r"C:\Windows"));
        assert!(matches!(row("Its window opens").control, Control::Pick { chosen: 1, .. }) && matches!(row("As an administrator").control, Control::Switch(true)));
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_website_is_read_and_changed() {
        let file = std::env::temp_dir().join(format!("ksettings site {}.url", std::process::id()));
        std::fs::write(&file, "[InternetShortcut]\r\nURL=https://example.com/\r\n").unwrap();
        let row = || group(&file).unwrap().rows.remove(0);
        assert!(matches!(row().control, Control::Field { text, .. } if text == "https://example.com/"));
        row().act.unwrap()(Change::Text("https://example.org/".into()));
        assert!(matches!(row().control, Control::Field { text, .. } if text == "https://example.org/"));
        std::fs::remove_file(&file).unwrap();
    }
}
