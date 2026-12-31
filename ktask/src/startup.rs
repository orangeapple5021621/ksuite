//! Switches programs that start with Windows on and off, the same way Windows' own Task Manager does it.

use kit::startup::{root, APPROVED};
pub use kit::startup::{entries, Entry};
use windows::core::*;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// Asks for administrator rights only when it has to.
pub fn set(entry: &Entry, on: bool) -> bool {
    if let Some(task) = &entry.task {
        task.set(on);
        return true;
    }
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

fn write(everyone: bool, list: &str, name: &str, on: bool) -> bool {
    let mut state = [0u8; 12];
    state[0] = if on { 2 } else { 3 };
    let key = HSTRING::from(format!(r"{APPROVED}\{list}"));
    let name = HSTRING::from(name);
    unsafe { RegSetKeyValueW(root(everyone), &key, &name, REG_BINARY.0, Some(state.as_ptr() as *const _), 12) == ERROR_SUCCESS }
}
