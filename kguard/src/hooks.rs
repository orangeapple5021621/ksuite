//! Where programs hang themselves in to be started by Windows or by other programs. What is new there is told.

use crate::process;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects};

#[derive(Clone, PartialEq, Debug)]
pub struct Hook {
    /// What it does there, in words.
    pub how: &'static str,
    pub name: String,
    /// What is started, as it is written there.
    pub command: String,
    /// Where it is written: a registry key and the value in it, or a file.
    pub place: String,
}

impl Hook {
    /// The file that is started. Where Windows' own program is in the list too, it is the stranger beside it.
    pub fn target(&self) -> Option<PathBuf> {
        let is_here = |(path, name, _): &&(&str, &str, &str)| self.place == format!("HKLM\\{path}{BETWEEN}{name}");
        let usual = FIXED.iter().find(is_here).and_then(|(_, _, usual)| target(usual));
        let is_usual = |path: &PathBuf| usual.as_ref().is_some_and(|usual| path.as_os_str().eq_ignore_ascii_case(usual));
        let stranger = usual.is_some().then(|| self.command.split(',').filter_map(target).find(|path| !is_usual(path))).flatten();
        stranger.or_else(|| target(&self.command))
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_OLD: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const WINLOGON: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon";
const WINDOWS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Windows";
const INSTEAD: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
const LSA: &str = r"SYSTEM\CurrentControlSet\Control\Lsa";
const SESSIONS: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager";

/// Between a registry key and the value in it. No key has two of them in a row.
const BETWEEN: &str = r"\\";

/// Values that are the same on every PC, and what they should be.
const FIXED: [(&str, &str, &str); 4] = [
    (WINLOGON, "Shell", "explorer.exe"),
    (WINLOGON, "Userinit", r"c:\windows\system32\userinit.exe,"),
    (WINDOWS, "AppInit_DLLs", ""),
    (LSA, "Notification Packages", "scecli"),
];

const BEFORE_START: (&str, &str, &str) = (SESSIONS, "BootExecute", "autocheck autochk *");
const DRIVER: &str = "Runs as a driver";
pub const INSTEAD_OF: &str = "Starts instead of another program";

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: HKEY, path: &str) -> Option<Self> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | KEY_WOW64_64KEY, &mut key) }.is_ok().then_some(Self(key))
    }

    fn keys(&self) -> Vec<String> {
        let mut names = Vec::new();
        loop {
            let (mut name, mut length) = ([0u16; 256], 256);
            let got = unsafe { RegEnumKeyExW(self.0, names.len() as u32, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) };
            if got.is_err() {
                return names;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
    }

    fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        loop {
            let (mut name, mut length) = ([0u16; 1024], 1024);
            let got = unsafe { RegEnumValueW(self.0, names.len() as u32, Some(PWSTR(name.as_mut_ptr())), &mut length, None, None, None, None) };
            if got.is_err() {
                return names;
            }
            names.push(String::from_utf16_lossy(&name[..length as usize]));
        }
    }

    /// Several lines become one with commas.
    fn text(&self, name: &str) -> Option<String> {
        let (mut value, mut size) = (vec![0u16; 4096], 8192u32);
        unsafe { RegGetValueW(self.0, None, &HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_RT_REG_MULTI_SZ | RRF_NOEXPAND, None, Some(value.as_mut_ptr().cast()), Some(&mut size)) }.ok().ok()?;
        value.truncate(size as usize / 2);
        Some(String::from_utf16_lossy(&value).trim_end_matches('\0').replace('\0', ","))
    }

    fn number(&self, name: &str) -> Option<u32> {
        let (mut value, mut size) = (0u32, 4u32);
        unsafe { RegGetValueW(self.0, None, &HSTRING::from(name), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size)) }.ok().ok().map(|_| value)
    }
}

/// All texts in a key of this PC.
pub fn texts(path: &str) -> Vec<String> {
    Key::open(HKEY_LOCAL_MACHINE, path).map(|key| key.names().iter().filter_map(|name| key.text(name)).collect()).unwrap_or_default()
}

/// The people whose settings are loaded, as names of keys.
fn users() -> Vec<String> {
    let all = Key::open(HKEY_USERS, "").map(|key| key.keys()).unwrap_or_default();
    all.into_iter().filter(|name| name.starts_with("S-1-5-21-") && !name.ends_with("_Classes")).collect()
}

pub fn homes() -> Vec<PathBuf> {
    let drive = std::env::var_os("SystemDrive").unwrap_or("C:".into());
    std::fs::read_dir(PathBuf::from(drive).join(r"\Users")).into_iter().flatten().flatten().map(|user| user.path()).collect()
}

fn start_folders() -> Vec<PathBuf> {
    let inner = r"Microsoft\Windows\Start Menu\Programs\Startup";
    let common = PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default()).join(inner);
    homes().into_iter().map(|home| home.join(r"AppData\Roaming").join(inner)).chain([common]).filter(|folder| folder.is_dir()).collect()
}

fn tasks() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join(r"System32\Tasks")
}

pub fn all() -> Vec<Hook> {
    let mut all = Vec::new();
    let mut values = |root: HKEY, before: &str, title: &str, path: &str, how: &'static str| {
        let Some(key) = Key::open(root, &format!("{before}{path}")) else { return };
        for name in key.names() {
            if let Some(command) = key.text(&name).filter(|command| !command.is_empty()) {
                all.push(Hook { how, place: format!("{title}\\{path}{BETWEEN}{name}"), name, command });
            }
        }
    };
    for path in [RUN, RUN_ONCE, RUN_OLD] {
        values(HKEY_LOCAL_MACHINE, "", "HKLM", path, "Starts when somebody signs in");
        for user in users() {
            values(HKEY_USERS, &format!("{user}\\"), &format!("HKU\\{user}"), path, "Starts when you sign in");
        }
    }
    for (path, name, usual) in FIXED {
        let now = Key::open(HKEY_LOCAL_MACHINE, path).and_then(|key| key.text(name)).unwrap_or_default();
        if !now.eq_ignore_ascii_case(usual) {
            all.push(Hook { how: "Runs inside Windows' sign-in", name: name.into(), command: now, place: format!("HKLM\\{path}{BETWEEN}{name}") });
        }
    }
    if let Some(key) = Key::open(HKEY_LOCAL_MACHINE, INSTEAD) {
        for name in key.keys() {
            let path = format!("{INSTEAD}\\{name}");
            if let Some(command) = Key::open(HKEY_LOCAL_MACHINE, &path).and_then(|key| key.text("Debugger")) {
                all.push(Hook { how: INSTEAD_OF, name, command, place: format!("HKLM\\{path}{BETWEEN}Debugger") });
            }
        }
    }
    if let Some(key) = Key::open(HKEY_LOCAL_MACHINE, SESSIONS) {
        let command = key.text("BootExecute").unwrap_or_default();
        if !command.is_empty() && !command.starts_with("autocheck autochk") {
            all.push(Hook { how: "Runs before Windows starts", name: "BootExecute".into(), command, place: format!("HKLM\\{SESSIONS}{BETWEEN}BootExecute") });
        }
    }
    all.extend(services());
    for folder in start_folders() {
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if !name.eq_ignore_ascii_case("desktop.ini") {
                all.push(Hook { how: "Starts when you sign in", name, command: file.to_string_lossy().into_owned(), place: file.to_string_lossy().into_owned() });
            }
        }
    }
    timed(&tasks(), "", &mut all);
    all
}

fn services() -> Vec<Hook> {
    const AUTOMATIC: [u32; 3] = [0, 1, 2];
    let Some(key) = Key::open(HKEY_LOCAL_MACHINE, SERVICES) else { return Vec::new() };
    key.keys().into_iter().filter_map(|name| {
        let path = format!("{SERVICES}\\{name}");
        let service = Key::open(HKEY_LOCAL_MACHINE, &path)?;
        let kind = service.number("Type")?;
        // Copies for each user come and go with a number at the end.
        if !AUTOMATIC.contains(&service.number("Start")?) || kind & 0x80 != 0 {
            return None;
        }
        let library = Key::open(HKEY_LOCAL_MACHINE, &format!("{path}\\Parameters")).and_then(|key| key.text("ServiceDll"));
        let command = library.or_else(|| service.text("ImagePath"))?;
        let how = if kind & 3 != 0 { DRIVER } else { "Runs as a service" };
        Some(Hook { how, name, command, place: format!("HKLM\\{path}{BETWEEN}ImagePath") })
    }).collect()
}

/// Tasks are files with the same name as the task.
fn timed(folder: &Path, before: &str, all: &mut Vec<Hook>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), format!("{before}\\{}", entry.file_name().to_string_lossy()));
        if path.is_dir() {
            timed(&path, &name, all);
        } else if let Some(command) = std::fs::read(&path).ok().and_then(|bytes| action(&bytes)) {
            all.push(Hook { how: "Starts at certain times", name, command, place: path.to_string_lossy().into_owned() });
        }
    }
}

/// None for tasks that call a part of Windows instead of a program, and for those that are off.
fn action(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
    let text = if bytes.starts_with(&[0xFF, 0xFE]) { String::from_utf16_lossy(&units) } else { String::from_utf8_lossy(bytes).into_owned() };
    let between = |name: &str| {
        let start = text.find(&format!("<{name}>"))? + name.len() + 2;
        Some(text[start..start + text[start..].find(&format!("</{name}>"))?].trim().replace("&quot;", "\"").replace("&amp;", "&"))
    };
    if text.contains("<Settings>") && between("Settings").is_some_and(|settings| settings.contains("<Enabled>false</Enabled>")) {
        return None;
    }
    let command = between("Command")?;
    Some(between("Arguments").map_or(command.clone(), |words| format!("{command} {words}")))
}

/// The file that a command starts, if one can be told.
fn target(command: &str) -> Option<PathBuf> {
    let command = expand(command.trim());
    if command.is_empty() {
        return None;
    }
    let command = command.strip_prefix(r"\??\").unwrap_or(&command).to_string();
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()));
    let whole = |text: &str| {
        let lower = text.to_lowercase();
        let path = match () {
            _ if lower.starts_with(r"\systemroot\") => windows.join(&text[12..]),
            _ if lower.starts_with(r"system32\") => windows.join(text),
            _ if !text.contains('\\') => windows.join("System32").join(text),
            _ => PathBuf::from(text),
        };
        [path.clone(), PathBuf::from(format!("{}.exe", path.display()))].into_iter().find(|path| path.is_file())
    };
    if let Some(rest) = command.strip_prefix('"') {
        return whole(rest.split('"').next()?);
    }
    // Without quotes, blanks may belong to the name.
    let ends = command.match_indices([' ', ',']).map(|(at, _)| at).chain([command.len()]);
    ends.filter_map(|end| whole(&command[..end])).next()
}

pub fn expand(text: &str) -> String {
    let mut room = vec![0u16; 4096];
    let length = unsafe { windows::Win32::System::Environment::ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut room)) } as usize;
    if length == 0 || length > room.len() { text.into() } else { String::from_utf16_lossy(&room[..length - 1]) }
}

/// Everything that is started by itself, for the quick scan.
pub fn programs() -> Vec<PathBuf> {
    all().iter().filter_map(Hook::target).collect()
}

pub type Seen = BTreeMap<String, String>;

pub fn seen(hooks: &[Hook]) -> Seen {
    hooks.iter().map(|hook| (hook.place.clone(), hook.command.clone())).collect()
}

pub fn write(seen: &Seen) -> String {
    seen.iter().map(|(place, command)| format!("{}\u{1}{}\n", place, command.replace(['\r', '\n'], " "))).collect()
}

pub fn read(text: &str) -> Seen {
    text.lines().filter_map(|line| line.split_once('\u{1}')).map(|(place, command)| (place.into(), command.into())).collect()
}

/// In case something changed while nobody was waiting.
const AN_HOUR: u32 = 3_600_000;

/// Waits until something changes in one of the places.
pub fn wait() {
    unsafe {
        let mut keys = Vec::new();
        let mut watch = |root: HKEY, path: &str, below: bool| {
            let Some(key) = Key::open(root, path) else { return };
            let Ok(event) = CreateEventW(None, true, false, None).map(|event| Owned::new(event)) else { return };
            if RegNotifyChangeKeyValue(key.0, below, REG_NOTIFY_CHANGE_LAST_SET | REG_NOTIFY_CHANGE_NAME, Some(*event), true).is_ok() {
                keys.push((key, event));
            }
        };
        for path in [RUN, RUN_ONCE, RUN_OLD, WINLOGON, WINDOWS, LSA] {
            watch(HKEY_LOCAL_MACHINE, path, false);
        }
        watch(HKEY_LOCAL_MACHINE, INSTEAD, true);
        watch(HKEY_LOCAL_MACHINE, SERVICES, true);
        for user in users() {
            [RUN, RUN_ONCE].iter().for_each(|path| watch(HKEY_USERS, &format!("{user}\\{path}"), false));
        }
        let mut folders = Vec::new();
        for (folder, below) in start_folders().into_iter().map(|folder| (folder, false)).chain([(tasks(), true)]) {
            folders.extend(FindFirstChangeNotificationW(&HSTRING::from(folder.as_os_str()), below, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE));
        }
        let handles: Vec<HANDLE> = keys.iter().map(|(_, event)| **event).chain(folders.iter().copied()).take(64).collect();
        WaitForMultipleObjects(&handles, false, AN_HOUR);
        folders.iter().for_each(|folder| _ = FindCloseChangeNotification(*folder));
    }
}

/// Writes what every PC has there, as the kind of text that is there now.
unsafe fn put_back(path: &str, name: &str, usual: &str) -> Result<()> {
    let mut kind = REG_SZ;
    RegGetValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &HSTRING::from(name), RRF_RT_ANY, Some(&mut kind), None, None).ok()?;
    let ends = if kind == REG_MULTI_SZ { 2 } else { 1 };
    let units: Vec<u16> = usual.encode_utf16().chain(std::iter::repeat_n(0, ends)).collect();
    RegSetKeyValueW(HKEY_LOCAL_MACHINE, &HSTRING::from(path), &HSTRING::from(name), kind.0, Some(units.as_ptr().cast()), size_of_val(&units[..]) as u32).ok()
}

/// Takes one out again, and ends what it started. Drivers stay: some of them are what the PC starts with.
pub fn cut(place: &str) -> Result<()> {
    let Some(hook) = all().into_iter().find(|hook| hook.place == place && hook.how != DRIVER) else { return Err(ERROR_NOT_FOUND.into()) };
    match place.split_once(BETWEEN).filter(|(key, _)| key.starts_with("HK")) {
        Some((path, name)) => {
            let (root, path) = path.split_once('\\').ok_or(Error::empty())?;
            let root = if root == "HKLM" { HKEY_LOCAL_MACHINE } else { HKEY_USERS };
            unsafe {
                if path.starts_with(SERVICES) {
                    // Without starting it still is there, for whoever wants it back.
                    let off = 4u32;
                    RegSetKeyValueW(root, &HSTRING::from(path), w!("Start"), REG_DWORD.0, Some((&raw const off).cast()), 4).ok()?;
                } else if let Some((_, _, usual)) = FIXED.iter().chain([&BEFORE_START]).find(|fixed| root == HKEY_LOCAL_MACHINE && path == fixed.0 && name == fixed.1) {
                    // Nobody could sign in without these.
                    put_back(path, name, usual)?;
                } else {
                    RegDeleteKeyValueW(root, &HSTRING::from(path), &HSTRING::from(name)).ok()?;
                }
            }
        }
        None if Path::new(place).starts_with(tasks()) => {
            let name = place[tasks().to_string_lossy().len()..].to_string();
            use std::os::windows::process::CommandExt;
            let done = std::process::Command::new("schtasks.exe").args(["/change", "/disable", "/tn", &name]).creation_flags(0x0800_0000).status()?;
            if !done.success() {
                return Err(ERROR_ACCESS_DENIED.into());
            }
        }
        None => std::fs::remove_file(place)?,
    }
    if let Some(program) = hook.target().filter(|program| !program.starts_with(std::env::var_os("SystemRoot").unwrap_or_default())) {
        process::end(&program);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_lead_to_files() {
        for command in [r#""C:\Windows\System32\cmd.exe" /c x"#, r"C:\Windows\System32\cmd.exe /c x", r"%SystemRoot%\system32\cmd.exe -k y", r"\SystemRoot\System32\cmd.exe", r"system32\cmd.exe", "cmd", r"\??\C:\Windows\System32\cmd.exe"] {
            let found = target(command).map(|path| path.to_string_lossy().to_lowercase());
            assert_eq!(found.as_deref(), Some(r"c:\windows\system32\cmd.exe"), "{command}");
        }
        assert_eq!(target(r"C:\nothing here\a.exe"), None);
    }

    #[test]
    fn strangers_beside_windows_are_named() {
        let named = |command: &str| {
            let place = format!("HKLM\\{WINLOGON}{BETWEEN}Userinit");
            Hook { how: "", name: "Userinit".into(), command: command.into(), place }.target().map(|path| path.to_string_lossy().to_lowercase())
        };
        assert_eq!(named(r"C:\WINDOWS\system32\userinit.exe,,C:\Windows\System32\cmd.exe").as_deref(), Some(r"c:\windows\system32\cmd.exe"));
        assert_eq!(named(r"C:\Windows\System32\cmd.exe,").as_deref(), Some(r"c:\windows\system32\cmd.exe"));
        assert_eq!(named(r"C:\Windows\System32\userinit.exe").as_deref(), Some(r"c:\windows\system32\userinit.exe"));
    }

    #[test]
    fn tasks_tell_what_they_start() {
        let task = "<Task><Settings><Enabled>true</Enabled></Settings><Actions><Exec><Command>\"C:\\a b.exe\"</Command><Arguments>-x &amp; y</Arguments></Exec></Actions></Task>";
        assert_eq!(action(task.as_bytes()).as_deref(), Some("\"C:\\a b.exe\" -x & y"));
        assert_eq!(action(task.replace("true", "false").as_bytes()), None);
    }

    #[test]
    fn this_pc_has_some() {
        let hooks = all();
        assert!(hooks.iter().any(|hook| hook.how == "Runs as a service") && hooks.len() > 20);
        let seen = seen(&hooks);
        assert_eq!(read(&write(&seen)), seen);
    }
}
