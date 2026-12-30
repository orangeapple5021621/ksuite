//! What programs leave behind when they go: entries that start, list or stand in for a file that is not there anymore.
//! Nothing is guessed at. An entry counts only if it names a file on a drive of this PC and that file is gone.

use super::{ask, complain, registry, tasks};
use crate::dates;
use crate::regfile::{self, Step};
use crate::rows::{Group, Row};
use kit::registry::{number, subkeys, text, values, MACHINE, USER};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, WIN32_FIND_DATAW};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

const CURRENT: &str = r"Software\Microsoft\Windows\CurrentVersion";
const CURRENT_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
const STAND_INS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const OPENERS: &str = r"Software\Classes\Applications";

const STARTS: &str = "Would start with Windows";
const WORKS: &str = "Would work in the background";
const LISTED: &str = "Still in a list";
const BLOCKS: &str = "Keeps a program from starting";

#[derive(Clone)]
enum How {
    Registry(Vec<Step>),
    Task(String, String),
    Shortcut(PathBuf),
}

#[derive(Clone)]
struct Left {
    group: &'static str,
    title: String,
    /// The file that is gone.
    file: String,
    how: How,
}

pub fn read() -> Vec<Group> {
    let all = find();
    let has_copies = std::fs::read_dir(folder()).is_ok_and(|mut files| files.next().is_some());
    let copies = has_copies.then(|| Row::link("\u{E8B7}", "Copies of what was removed", folder().to_string_lossy()).note("Open one to bring it back"));
    if all.is_empty() {
        return vec![Group::new("", std::iter::once(Row::value("\u{E73E}", "Nothing is left over", "").note("Every entry leads to a program that is there")).chain(copies).collect())];
    }
    let (count, together) = (all.len(), all.clone());
    let title = if count == 1 { "1 entry leads nowhere".into() } else { format!("{count} entries lead nowhere") };
    let button = Row::careful("\u{E74D}", title, "Remove all", move || remove(&together)).note("Their programs are gone. A copy of each entry is kept");
    let mut groups = vec![Group::new("", std::iter::once(button).chain(copies).collect())];
    for group in [BLOCKS, STARTS, WORKS, LISTED] {
        let rows = all.iter().filter(|left| left.group == group).map(|left| {
            let one = [left.clone()];
            Row::careful("\u{E7BA}", left.title.clone(), "Remove", move || remove(&one)).note(format!("{} is gone", left.file))
        });
        groups.push(Group::new(group, rows.collect()));
    }
    groups
}

fn find() -> Vec<Left> {
    let mut all = [starts(), shortcuts(), services(), planned(), installed(), listed(), stand_ins()].concat();
    all.sort_by_key(|left| left.title.to_lowercase());
    all
}

fn path(root: HKEY, key: &str) -> String {
    format!(r"{}\{key}", regfile::ROOTS[(root == MACHINE) as usize].0)
}

fn starts() -> Vec<Left> {
    let lists = [(USER, CURRENT), (MACHINE, CURRENT), (MACHINE, CURRENT_32)].into_iter().flat_map(|(root, list)| ["Run", "RunOnce"].map(|name| (root, format!(r"{list}\{name}"))));
    let mut all: Vec<Left> = lists.flat_map(|(root, key)| {
        values(root, &key).into_iter().filter_map(move |name| {
            let file = gone(&text(root, &key, &name)?)?;
            Some(Left { group: STARTS, title: name.clone(), file, how: How::Registry(vec![Step::ValueGone(path(root, &key), name)]) })
        })
    }).collect();
    const SCRIPT: &str = "UserInitMprLogonScript";
    if let Some(file) = text(USER, "Environment", SCRIPT).and_then(|command| gone(&command)) {
        all.push(Left { group: STARTS, title: "A script at every sign-in".into(), file, how: How::Registry(vec![Step::ValueGone(path(USER, "Environment"), SCRIPT.into())]) });
    }
    all
}

fn shortcuts() -> Vec<Left> {
    let folder = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter_map(|link| {
        let file = gone(&target(&link).ok()?)?;
        Some(Left { group: STARTS, title: link.file_stem()?.to_string_lossy().into(), file, how: How::Shortcut(link) })
    }).collect()
}

fn target(link: &Path) -> Result<String> {
    unsafe {
        let shortcut: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        shortcut.cast::<IPersistFile>()?.Load(&HSTRING::from(link), STGM_READ)?;
        let mut file = [0u16; 1024];
        shortcut.GetPath(&mut file, &mut WIN32_FIND_DATAW::default(), 0)?;
        Ok(format!("\"{}\"", String::from_utf16_lossy(&file).trim_end_matches('\0')))
    }
}

/// Drivers too, as long as they are not Windows' own.
fn services() -> Vec<Left> {
    const DRIVERS_AND_PROGRAMS: u32 = 0x33;
    subkeys(MACHINE, SERVICES).into_iter().filter_map(|name| {
        let key = format!(r"{SERVICES}\{name}");
        number(MACHINE, &key, "Type").filter(|kind| kind & DRIVERS_AND_PROGRAMS != 0)?;
        let file = gone(text(MACHINE, &key, "ImagePath")?.trim_start_matches(r"\??\"))?;
        // Names like `@oem3.inf,%Name%;Good Name` end with the readable one.
        let title = text(MACHINE, &key, "DisplayName").map(|title| title.rsplit(';').next().unwrap_or_default().to_string()).filter(|title| !title.starts_with('@'));
        Some(Left { group: WORKS, title: title.unwrap_or(name), file, how: How::Registry(vec![Step::KeyGone(path(MACHINE, &key))]) })
    }).collect()
}

fn planned() -> Vec<Left> {
    tasks::with_programs().into_iter().filter(|(path, ..)| !path.starts_with(r"\Microsoft\Windows\")).filter_map(|(path, program, words)| {
        let file = gone(&format!("\"{}\"", program.trim().trim_matches('"')))?;
        Some(Left { group: WORKS, title: path.rsplit('\\').next()?.into(), file, how: How::Task(path, words) })
    }).collect()
}

/// Windows' list of installed programs, where the program that would remove one is gone, and all else that is named.
fn installed() -> Vec<Left> {
    [(USER, CURRENT), (MACHINE, CURRENT), (MACHINE, CURRENT_32)].into_iter().flat_map(|(root, list)| {
        let list = format!(r"{list}\Uninstall");
        subkeys(root, &list).into_iter().filter_map(move |name| {
            let key = format!(r"{list}\{name}");
            if number(root, &key, "WindowsInstaller") == Some(1) {
                return None;
            }
            let title = text(root, &key, "DisplayName")?;
            let file = gone(&text(root, &key, "UninstallString")?)?;
            let is_there = |name| text(root, &key, name).is_some_and(|at| gone(&format!("\"{}\"", at.split(',').next().unwrap_or_default().trim_matches('"').trim_end_matches('\\'))).is_none());
            let left = Left { group: LISTED, title, file, how: How::Registry(vec![Step::KeyGone(path(root, &key))]) };
            (!is_there("InstallLocation") && !is_there("DisplayIcon")).then_some(left)
        })
    }).collect()
}

/// Names that Win+R knows, and what "Open with" offers.
fn listed() -> Vec<Left> {
    let names = [(USER, CURRENT), (MACHINE, CURRENT), (MACHINE, CURRENT_32)].map(|(root, list)| (root, format!(r"{list}\App Paths"), ""));
    let openers = [USER, MACHINE].map(|root| (root, OPENERS.to_string(), r"\shell\open\command"));
    names.into_iter().chain(openers).flat_map(|(root, list, below)| {
        subkeys(root, &list).into_iter().filter_map(move |name| {
            let key = format!(r"{list}\{name}");
            let command = text(root, &format!("{key}{below}"), "")?;
            let file = gone(&if below.is_empty() { format!("\"{}\"", command.trim_matches('"')) } else { command })?;
            Some(Left { group: LISTED, title: name, file, how: How::Registry(vec![Step::KeyGone(path(root, &key))]) })
        })
    }).collect()
}

/// Windows starts these in place of a program. Without them, the program does not start at all.
fn stand_ins() -> Vec<Left> {
    subkeys(MACHINE, STAND_INS).into_iter().filter_map(|name| {
        let key = format!(r"{STAND_INS}\{name}");
        let file = gone(&text(MACHINE, &key, "Debugger")?)?;
        Some(Left { group: BLOCKS, title: name, file, how: How::Registry(vec![Step::ValueGone(path(MACHINE, &key), "Debugger".into())]) })
    }).collect()
}

/// The program of a command, if it has to be on a drive of this PC and is not.
fn gone(command: &str) -> Option<String> {
    const FIXED: u32 = 3;
    let file = program(&expanded(command))?;
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()).to_lowercase();
    let (drive, _) = file.split_once(":\\").filter(|(drive, _)| drive.len() == 1)?;
    // Windows shows older programs other folders under the names of its own.
    if file.to_lowercase().starts_with(&windows) || unsafe { GetDriveTypeW(&HSTRING::from(format!("{drive}:\\"))) } != FIXED {
        return None;
    }
    // What may not be looked at is there.
    let is_missing = |file: &str| std::fs::metadata(file).is_err_and(|error| matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory));
    (is_missing(&file) && is_missing(&format!("{file}.exe"))).then_some(file)
}

/// The program in a command line. Without quotation marks it may have spaces in its path, and goes on until its ending.
fn program(command: &str) -> Option<String> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split('"').next().filter(|file| !file.is_empty()).map(String::from);
    }
    let lower = command.to_ascii_lowercase();
    let is_end = |at: &usize| lower[*at..].chars().next().is_none_or(|next| next == ' ' || next == ',');
    let ends = [".exe", ".sys", ".bat", ".cmd", ".com", ".dll", ".vbs", ".ps1"].into_iter().flat_map(|ending| lower.match_indices(ending));
    let ending = ends.map(|(at, ending)| at + ending.len()).filter(is_end).min()?;
    Some(command[..ending].to_string())
}

fn expanded(text: &str) -> String {
    let mut units = [0u16; 2048];
    let length = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut units)) } as usize;
    if (1..=units.len()).contains(&length) { String::from_utf16_lossy(&units[..length - 1]) } else { text.into() }
}

fn folder() -> PathBuf {
    let folder = kit::settings::folder().join("leftovers");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

fn remove(all: &[Left]) {
    let (folder, time) = (folder(), dates::here(dates::now()));
    let now = format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute, time.wSecond);
    let steps: Vec<Step> = all.iter().filter_map(|left| if let How::Registry(steps) = &left.how { Some(steps.clone()) } else { None }).flatten().collect();
    if !steps.is_empty() {
        let kept = regfile::undo(&steps).is_some_and(|back| registry::save(&folder.join(format!("{now}.reg")), &back).is_ok());
        if !kept {
            return complain("Nothing was removed, because no copy could be made");
        }
        registry::change(steps);
    }
    let mut paths = vec!["remove tasks"];
    for left in all {
        match &left.how {
            How::Task(path, words) => {
                let name: String = left.title.chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
                let _ = std::fs::write(folder.join(format!("{now} {name}.xml")), words);
                paths.push(path);
            }
            How::Shortcut(link) => _ = std::fs::rename(link, folder.join(link.file_name().unwrap_or_default())),
            How::Registry(_) => {}
        }
    }
    // Tasks of one's own need no administrator.
    if paths.len() > 1 && !tasks::remove(&paths[1..]) {
        paths.retain(|path| *path == "remove tasks" || tasks::exists(path));
        ask(&paths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_of_a_command_is_found() {
        for (command, file) in [
            (r#""C:\a b\c.exe" --quiet"#, Some(r"C:\a b\c.exe")),
            (r"C:\a b\c.exe -k x.exe", Some(r"C:\a b\c.exe")),
            (r"C:\some.executables\c.exe", Some(r"C:\some.executables\c.exe")),
            (r"C:\a b\c.sys", Some(r"C:\a b\c.sys")),
            ("rundll32 something", None),
            ("", None),
        ] {
            assert_eq!(program(command).as_deref(), file, "{command}");
        }
    }

    #[test]
    fn only_files_that_are_surely_gone_count() {
        let own = std::env::current_exe().unwrap();
        assert_eq!(gone(&format!("\"{}\"", own.display())), None);
        assert_eq!(gone(r"C:\no such folder\x.exe /a").as_deref(), Some(r"C:\no such folder\x.exe"));
        assert_eq!(gone(r"%SystemDrive%\no such folder\x.exe").map(|file| file.to_lowercase()).as_deref(), Some(r"c:\no such folder\x.exe"));
        for elsewhere in [r"C:\Windows\no such.exe", r"\\server\x.exe", r"B:\x.exe", "x.exe", "rundll32.exe x.dll,Start"] {
            assert_eq!(gone(elsewhere), None, "{elsewhere}");
        }
    }

    #[test]
    fn an_entry_goes_and_comes_back() {
        crate::worker::prepare();
        const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths\ksuite test.exe";
        kit::registry::set_text(KEY, "", r"C:\no such folder\ksuite test.exe");
        let found: Vec<Left> = find().into_iter().filter(|left| left.title == "ksuite test.exe").collect();
        assert_eq!(found.len(), 1);
        remove(&found);
        assert_eq!(text(USER, KEY, ""), None);
        let copy = std::fs::read_dir(folder()).unwrap().flatten().map(|entry| entry.path()).max_by_key(|file| file.metadata().and_then(|about| about.modified()).ok()).unwrap();
        let words: Vec<u16> = std::fs::read(&copy).unwrap().chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        regfile::apply(&regfile::read(&String::from_utf16(&words).unwrap()).unwrap()).unwrap();
        assert_eq!(text(USER, KEY, "").as_deref(), Some(r"C:\no such folder\ksuite test.exe"));
        kit::registry::forget(KEY, "");
        std::fs::remove_file(copy).unwrap();
    }
}
