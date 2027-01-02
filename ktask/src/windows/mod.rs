//! What only Windows does, and how.

pub mod process;
pub mod sample;
pub mod startup;

use windows::core::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

/// What the system is called, and how programs that start by themselves are spoken of.
pub const SYSTEM: &str = "Windows";
pub const STARTS: &str = "start with Windows";
pub const DISK: &str = "Disk C";

/// Windows stops working or signs out without these.
pub const NEEDED: [&str; 15] = [
    "system", "secure system", "registry", "smss.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "services.exe",
    "lsass.exe", "lsaiso.exe", "svchost.exe", "fontdrvhost.exe", "dwm.exe", "memcompression", "memory compression",
];

/// Whoever ends this only wants it to begin anew, because something starts it again at once.
pub fn comes_back(file: &str) -> bool {
    file.eq_ignore_ascii_case("explorer.exe")
}

/// The suite's own folder, which also stands for Windows Explorer.
pub fn own_icon(file: &str) -> Option<String> {
    static FOLDER: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    let find = || Some(kit::settings::folder().join("icons\\folder.ico")).filter(|path| path.exists()).map(|path| path.to_string_lossy().into_owned());
    FOLDER.get_or_init(find).clone().filter(|_| comes_back(file))
}

/// Runs this program once more with administrator rights and without a window.
pub fn ask_as_admin(words: impl IntoIterator<Item = String>) {
    let Ok(own) = std::env::current_exe() else { return };
    let words = words.into_iter().collect::<Vec<_>>().join(" ");
    unsafe { ShellExecuteW(None, w!("runas"), &HSTRING::from(own.as_path()), &HSTRING::from(words), None, SW_HIDE) };
}

pub fn open_settings() {
    kit::open("ms-settings:");
}
