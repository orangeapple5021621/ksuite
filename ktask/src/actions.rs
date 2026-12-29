//! Ending programs.

use crate::sample::Program;
use windows::core::*;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};

/// Windows stops working or signs out without these.
const NEEDED: [&str; 15] = [
    "system", "secure system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe",
    "lsass.exe", "lsaiso.exe", "svchost.exe", "fontdrvhost.exe", "dwm.exe", "memcompression", "memory compression",
];

pub fn is_needed(file: &str) -> bool {
    NEEDED.contains(&file.to_lowercase().as_str())
}

/// Ends every process of a program.
pub fn end_all(program: &Program) {
    end_each(program.ids.iter().copied());
}

/// Ends processes, as administrator where that is needed.
pub fn end_each(ids: impl Iterator<Item = u32>) {
    let left: Vec<String> = ids.filter(|id| !end(*id)).map(|id| id.to_string()).collect();
    if !left.is_empty() {
        ask_as_admin(&format!("--end {}", left.join(" ")));
    }
}

/// Runs this program once more with administrator rights and without a window.
pub fn ask_as_admin(arguments: &str) {
    if let Ok(own) = std::env::current_exe() {
        open(&own.to_string_lossy(), arguments, true);
    }
}

/// Exit code 1 tells Windows and the bar that Explorer did not mean to end, so one of them starts it again.
pub fn end(id: u32) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, id) else {
            // Gone already, for example because its parent closed it.
            return OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).map(|p| CloseHandle(p)).is_err();
        };
        let ended = TerminateProcess(process, 1).is_ok();
        let _ = CloseHandle(process);
        ended
    }
}

pub fn open(target: &str, arguments: &str, hidden_as_admin: bool) {
    let (verb, show) = if hidden_as_admin { (w!("runas"), SW_HIDE) } else { (w!("open"), SW_SHOWNORMAL) };
    unsafe { ShellExecuteW(None, verb, &HSTRING::from(target), &HSTRING::from(arguments), None, show) };
}
