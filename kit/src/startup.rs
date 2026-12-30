//! Programs that start with Windows, and whether they are switched on.

use crate::registry;
use std::path::PathBuf;
use windows::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
pub const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub on: bool,
    /// Applies to every user, so changing it needs administrator rights.
    pub everyone: bool,
    /// Where Windows keeps whether it is on.
    pub list: &'static str,
}

pub fn root(everyone: bool) -> HKEY {
    if everyone { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

pub fn entries() -> Vec<Entry> {
    let mut found = Vec::new();
    for (everyone, key, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN_32, "Run32")] {
        for name in registry::values(root(everyone), key) {
            let command = registry::text(root(everyone), key, &name).unwrap_or_default();
            found.push(Entry { on: is_on(everyone, list, &name), name, command, everyone, list });
        }
    }
    for (everyone, variable) in [(false, "APPDATA"), (true, "ProgramData")] {
        let folder = PathBuf::from(std::env::var_os(variable).unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name != "desktop.ini" {
                let command = file.path().to_string_lossy().into_owned();
                found.push(Entry { on: is_on(everyone, "StartupFolder", &name), name, command, everyone, list: "StartupFolder" });
            }
        }
    }
    found.sort_by_key(|entry| (!entry.on, entry.name.to_lowercase()));
    found
}

fn is_on(everyone: bool, list: &str, name: &str) -> bool {
    // An odd first byte means switched off.
    registry::bytes(root(everyone), &format!(r"{APPROVED}\{list}"), name).and_then(|state| state.first().copied()).is_none_or(|state| state & 1 == 0)
}
