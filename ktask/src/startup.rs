//! Programs that start with Windows, switched the same way Task Manager does it.

use windows::core::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub on: bool,
    /// Applies to every user, so changing it needs administrator rights.
    pub everyone: bool,
    list: &'static str,
}

pub fn entries() -> Vec<Entry> {
    let mut found = Vec::new();
    for (everyone, key, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN_32, "Run32")] {
        for (name, command) in values(root(everyone), key) {
            found.push(Entry { on: is_on(everyone, list, &name), name, command, everyone, list });
        }
    }
    let folders = [(false, "APPDATA"), (true, "ProgramData")];
    for (everyone, variable) in folders {
        let base = std::path::PathBuf::from(std::env::var_os(variable).unwrap_or_default());
        let folder = base.join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name != "desktop.ini" {
                let command = file.path().to_string_lossy().into_owned();
                found.push(Entry { on: is_on(everyone, "StartupFolder", &name), name, command, everyone, list: "StartupFolder" });
            }
        }
    }
    found.sort_by_key(|e| (!e.on, e.name.to_lowercase()));
    found
}

/// Switches an entry on or off. Asks for administrator rights only when it has to.
pub fn set(entry: &Entry, on: bool) -> bool {
    if write(entry.everyone, entry.list, &entry.name, on) {
        return true;
    }
    if !entry.everyone {
        return false;
    }
    let Ok(program) = std::env::current_exe() else { return false };
    let arguments = HSTRING::from(format!("--startup {} {} \"{}\"", entry.list, on as u8, entry.name));
    let program = HSTRING::from(program.as_os_str());
    unsafe { ShellExecuteW(None, w!("runas"), &program, &arguments, None, SW_HIDE).0 as usize > 32 }
}

/// `--startup LIST 0|1 NAME`, run as administrator.
pub fn set_for_everyone(list: &str, on: bool, name: &str) {
    write(true, list, name, on);
}

fn root(everyone: bool) -> HKEY {
    if everyone { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

fn is_on(everyone: bool, list: &str, name: &str) -> bool {
    let key = HSTRING::from(format!(r"{APPROVED}\{list}"));
    let (mut state, mut size) = ([0u8; 12], 12);
    let into = Some(state.as_mut_ptr() as *mut _);
    let read = unsafe { RegGetValueW(root(everyone), &key, &HSTRING::from(name), RRF_RT_REG_BINARY, None, into, Some(&mut size)) };
    // An odd first byte means switched off.
    read != ERROR_SUCCESS || state[0] & 1 == 0
}

fn write(everyone: bool, list: &str, name: &str, on: bool) -> bool {
    let mut state = [0u8; 12];
    state[0] = if on { 2 } else { 3 };
    let key = HSTRING::from(format!(r"{APPROVED}\{list}"));
    let name = HSTRING::from(name);
    unsafe { RegSetKeyValueW(root(everyone), &key, &name, REG_BINARY.0, Some(state.as_ptr() as *const _), 12) == ERROR_SUCCESS }
}

fn values(root: HKEY, path: &str) -> Vec<(String, String)> {
    let (mut found, mut key) = (Vec::new(), HKEY::default());
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return found;
        }
        for i in 0.. {
            let (mut name, mut name_len) = ([0u16; 256], 256);
            let (mut data, mut data_len) = ([0u16; 2048], 4096);
            let into = Some(data.as_mut_ptr() as *mut u8);
            let status = RegEnumValueW(key, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, into, Some(&mut data_len));
            if status.is_err() {
                break;
            }
            let command = String::from_utf16_lossy(&data[..data_len as usize / 2]);
            found.push((String::from_utf16_lossy(&name[..name_len as usize]), command.trim_end_matches('\0').to_string()));
        }
        let _ = RegCloseKey(key);
    }
    found
}
