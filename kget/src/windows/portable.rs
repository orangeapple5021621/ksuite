//! Programs that have no installer: they get a folder, a place in Start or a command, and an entry by which they are
//! removed again.

use super::offer::{Installer, Offer};
use super::there::MARK;
use kit::installed::LIST;
use kit::registry::{forget, set_number, set_text, text, values, USER};
use kit::{folder, link};
use std::collections::BTreeSet;
use std::io::{Error, Result};
use std::os::windows::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

/// What removing one of them means.
pub const GOES: &str = "Its folder goes into the Recycle Bin, with everything that it kept in there.";
const WITHOUT_WINDOW: u32 = 0x0800_0000;
/// What an entry remembers beside what Windows wants to know.
const LINKS: &str = "KSuiteLinks";
const COMMANDS: &str = "KSuiteCommands";
const PARTS: &str = "KSuiteParts";

fn home(id: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs").join(id)
}

fn entry(id: &str) -> String {
    format!(r"{LIST}\{id}")
}

/// Whether a path from the catalogue stays in the folder it belongs to.
pub fn stays(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

fn archive(what: &[&std::ffi::OsStr]) -> Result<String> {
    let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("System32");
    let done = Command::new(system.join("tar.exe")).args(what).creation_flags(WITHOUT_WINDOW).output()?;
    if done.status.success() { Ok(String::from_utf8_lossy(&done.stdout).into_owned()) } else { Err(Error::other(String::from_utf8_lossy(&done.stderr).trim().to_string())) }
}

/// Unpacks an archive over what is in a folder. Paths that lead out of it are refused by the unpacking itself.
pub fn unpack(file: &Path, into: &Path) -> Result<()> {
    std::fs::create_dir_all(into)?;
    archive(&["-xf".as_ref(), file.as_ref(), "-C".as_ref(), into.as_ref()]).map(|_| ())
}

/// The files and folders that an archive has at its top.
fn parts(file: &Path) -> Result<BTreeSet<String>> {
    let all = archive(&["-tf".as_ref(), file.as_ref()])?;
    Ok(all.lines().filter_map(|line| line.trim_start_matches("./").split(['/', '\\']).next()).filter(|name| !name.is_empty()).map(String::from).collect())
}

/// Puts a program in its place, over an older version of itself.
pub fn put(offer: &Offer, one: &Installer, file: &Path, is_archive: bool) -> Result<()> {
    let home = home(&offer.id);
    let last = offer.id.rsplit('.').next().unwrap_or(&offer.id);
    std::fs::create_dir_all(&home)?;
    let is_open = |error: Error| if error.to_string().contains("ermission denied") || error.raw_os_error() == Some(32) { Error::other("It is open. Close it and try again.") } else { error };
    let (programs, new): (Vec<(PathBuf, String)>, BTreeSet<String>) = if is_archive {
        let new = parts(file)?;
        unpack(file, &home).map_err(is_open)?;
        (one.files.iter().filter(|(path, _)| stays(path)).map(|(path, command)| (home.join(path), command.clone())).filter(|(path, _)| path.is_file()).collect(), new)
    } else {
        let given = one.files.first().map(|(_, command)| command.clone()).unwrap_or_default();
        let named = one.address.split(['?', '#']).next().and_then(|address| address.rsplit('/').next()).filter(|name| name.to_lowercase().ends_with(".exe") && stays(name) && !name.contains('%'));
        let name = if given.is_empty() { named.map_or_else(|| format!("{last}.exe"), String::from) } else { format!("{}.exe", given.trim_end_matches(".exe")) };
        std::fs::copy(file, home.join(&name)).map_err(is_open)?;
        (vec![(home.join(&name), String::new())], BTreeSet::from([name]))
    };
    if programs.is_empty() {
        return Err(Error::other("The archive does not hold the program that the list promises"));
    }
    let key = entry(&offer.id);
    // Folders of older versions, which have their number in their name.
    for old in text(USER, &key, PARTS).unwrap_or_default().split('|').filter(|old| !new.contains(*old) && stays(old)) {
        let _ = folder::to_bin(None, &home.join(old));
    }
    let _ = forget_entry(&offer.id);
    let (mut links, mut commands) = (Vec::new(), BTreeSet::new());
    for (path, command) in &programs {
        if has_window(path) {
            let name = if programs.len() == 1 { offer.name.clone() } else { path.file_stem().unwrap_or_default().to_string_lossy().into_owned() };
            let at = link::start_menu().join(format!("{}.lnk", name.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "")));
            link::write(&at, path)?;
            links.push(at.to_string_lossy().into_owned());
            continue;
        }
        let beside = path.parent().unwrap_or(&home);
        commands.insert(beside.to_string_lossy().into_owned());
        let is_other = !command.is_empty() && !path.file_stem().is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(command.trim_end_matches(".exe")));
        if is_other && stays(command) {
            std::fs::write(beside.join(format!("{}.cmd", command.trim_end_matches(".exe"))), format!("@\"%~dp0{}\" %*\r\n", path.file_name().unwrap_or_default().to_string_lossy()))?;
        }
    }
    for folder in &commands {
        change_path(folder, true)?;
    }
    let own = std::env::current_exe()?;
    let remove = format!("\"{}\" --remove \"{}\"", own.display(), offer.id);
    let first = programs[0].0.to_string_lossy();
    for (name, value) in [
        ("DisplayName", offer.name.as_str()),
        ("DisplayVersion", &offer.version),
        ("Publisher", &offer.maker),
        ("DisplayIcon", &first),
        ("InstallLocation", &home.to_string_lossy()),
        ("UninstallString", &remove),
        ("QuietUninstallString", &format!("{remove} --quietly")),
        (MARK, &offer.id),
        (LINKS, &links.join("|")),
        (COMMANDS, &commands.into_iter().collect::<Vec<_>>().join("|")),
        (PARTS, &new.into_iter().collect::<Vec<_>>().join("|")),
    ] {
        set_text(&key, name, value);
    }
    set_number(&key, "NoModify", 1);
    set_number(&key, "NoRepair", 1);
    set_number(&key, "EstimatedSize", (size_of_all(&home) >> 10) as u32);
    Ok(())
}

pub fn name(id: &str) -> Option<String> {
    text(USER, &entry(id), MARK)?;
    text(USER, &entry(id), "DisplayName")
}

/// Takes it away again. What it has kept in its folder goes into the bin with it.
/// Asks whether it shall go, as no window is there to do that.
pub fn take_away(id: &str) {
    let Some(name) = name(id) else { return };
    kit::window::init();
    kit::settings::Settings::load();
    let asked = kit::Dialog::new(format!("Remove {name}?"), GOES).buttons(&["Remove", "Cancel"]).warns();
    if asked.ask(None).button == 0 {
        if let Err(error) = remove(id) {
            kit::Dialog::say(format!("{name} is still there"), error.to_string());
        }
    }
}

pub fn remove(id: &str) -> Result<()> {
    if name(id).is_none() || !stays(id) {
        return Err(Error::other("It is not there any more"));
    }
    let home = home(id);
    if home.exists() && !folder::to_bin(None, &home) {
        return Err(Error::other("It is open. Close it and try again."));
    }
    forget_entry(id)
}

fn forget_entry(id: &str) -> Result<()> {
    let key = entry(id);
    let all = |name: &str| text(USER, &key, name).unwrap_or_default().split('|').filter(|part| !part.is_empty()).map(String::from).collect::<Vec<_>>();
    all(LINKS).iter().for_each(|link| _ = std::fs::remove_file(link));
    for folder in all(COMMANDS) {
        change_path(&folder, false)?;
    }
    values(USER, &key).iter().for_each(|name| forget(&key, name));
    Ok(())
}

/// Whether a program opens windows. The others are for those who type commands.
fn has_window(program: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let read = || {
        let mut file = std::fs::File::open(program).ok()?;
        let mut four = [0; 4];
        file.seek(SeekFrom::Start(0x3C)).ok()?;
        file.read_exact(&mut four).ok()?;
        file.seek(SeekFrom::Start(u32::from_le_bytes(four) as u64 + 24 + 68)).ok()?;
        file.read_exact(&mut four[..2]).ok()?;
        Some(u16::from_le_bytes([four[0], four[1]]))
    };
    read() == Some(2)
}

fn size_of_all(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| if entry.file_type().is_ok_and(|kind| kind.is_dir()) { size_of_all(&entry.path()) } else { entry.metadata().map_or(0, |about| about.len()) }).sum()
}

/// The folders in which commands are looked for, with one more or one less.
fn changed(path: &str, folder: &str, on: bool) -> Option<String> {
    let mut all: Vec<&str> = path.split(';').filter(|part| !part.trim().is_empty()).collect();
    let before = all.len();
    all.retain(|part| !part.trim().trim_end_matches('\\').eq_ignore_ascii_case(folder.trim_end_matches('\\')));
    if on && all.len() < before {
        return None;
    }
    if on {
        all.push(folder);
    }
    (on || all.len() < before).then(|| all.join(";"))
}

fn change_path(folder: &str, on: bool) -> Result<()> {
    let (key, name) = (w!("Environment"), w!("Path"));
    // Names of variables in it have to stay names.
    let how = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    let mut size = 0;
    let mut units: Vec<u16> = Vec::new();
    unsafe {
        let mut status = RegGetValueW(HKEY_CURRENT_USER, key, name, how, None, None, Some(&mut size));
        if status == ERROR_SUCCESS {
            units.resize(size as usize / 2 + 1, 0);
            size = units.len() as u32 * 2;
            status = RegGetValueW(HKEY_CURRENT_USER, key, name, how, None, Some(units.as_mut_ptr().cast()), Some(&mut size));
        }
        // Whoever cannot read what is there must not write over it.
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            status.ok()?;
        }
        let path = String::from_utf16_lossy(&units);
        let Some(new) = changed(path.trim_end_matches('\0'), folder, on) else { return Ok(()) };
        let new: Vec<u16> = HSTRING::from(new).iter().copied().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, key, name, REG_EXPAND_SZ.0, Some(new.as_ptr().cast()), new.len() as u32 * 2).ok()?;
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(key.0 as isize), SMTO_ABORTIFHUNG, 200, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaves_its_folder() {
        assert!(stays("a/b.exe") && stays("a.exe") && stays(r".\a\b.exe"));
        assert!(!stays("../a.exe") && !stays(r"C:\a.exe") && !stays("/a.exe") && !stays("") && !stays(r"a\..\..\b"));
    }

    #[test]
    fn folders_for_commands_come_and_go() {
        assert_eq!(changed(r"%USERPROFILE%\bin;C:\a", r"C:\b", true).as_deref(), Some(r"%USERPROFILE%\bin;C:\a;C:\b"));
        assert_eq!(changed(r"C:\a;C:\B\", r"C:\b", true), None);
        assert_eq!(changed(r"C:\a;C:\B\;C:\c", r"C:\b", false).as_deref(), Some(r"C:\a;C:\c"));
        assert_eq!((changed(r"C:\a", r"C:\b", false), changed("", r"C:\b", true).as_deref()), (None, Some(r"C:\b")));
    }

    #[test]
    fn windows_are_told_from_commands() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(has_window(&system.join("dwm.exe")) && !has_window(&system.join("where.exe")) && !has_window(Path::new("C:/nothing")));
    }
}
