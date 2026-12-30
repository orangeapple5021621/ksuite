//! What the bar and the settings have to agree on about notifications.

use crate::registry::{number, set_number, subkeys, USER};
use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;
use windows::Win32::Foundation::GENERIC_EXECUTE;

pub const KEY: &str = r"Software\ksuite\Notifications";
/// The name that the suite itself notifies under.
pub const SUITE: &str = "KSuite";
const WINDOWS: &str = r"Software\Microsoft\Windows\CurrentVersion\PushNotifications";
const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";

/// How much an app may say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    Shown,
    /// Goes to the list without showing up on the screen.
    Listed,
    Off,
}

pub fn is_quiet() -> bool {
    number(USER, KEY, "Quiet") == Some(1)
}

/// Do not disturb: everything still goes to the list, but nothing shows up on the screen.
pub fn set_quiet(on: bool) {
    set_number(KEY, "Quiet", on as u32);
}

/// Whether Windows takes notifications from apps at all. It only looks when its service starts.
pub fn are_on() -> bool {
    number(USER, WINDOWS, "ToastEnabled") != Some(0)
}

pub fn level(app: &str) -> Level {
    let key = format!(r"{APPS}\{app}");
    match (number(USER, &key, "Enabled"), number(USER, &key, "ShowBanner")) {
        (Some(0), _) => Level::Off,
        (_, Some(0)) => Level::Listed,
        _ => Level::Shown,
    }
}

pub fn set_level(app: &str, level: Level) {
    let key = format!(r"{APPS}\{app}");
    set_number(&key, "Enabled", (level != Level::Off) as u32);
    set_number(&key, "ShowBanner", (level != Level::Listed) as u32);
}

/// Every app that sent something so far or was told not to.
pub fn apps() -> Vec<String> {
    subkeys(USER, APPS)
}

/// Lets apps notify, or stops all of them. Works once the service of Windows starts anew.
pub fn set_on(on: bool) {
    set_number(WINDOWS, "ToastEnabled", on as u32);
}

/// The program that shows the notifications of Windows. `ksetup` keeps it from starting.
pub fn of_windows() -> PathBuf {
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()));
    windows.join(r"SystemApps\ShellExperienceHost_cw5n1h2txyewy\ShellExperienceHost.exe")
}

/// True once Windows cannot show them itself, so that nothing ever appears twice.
pub fn are_ours() -> bool {
    let started = std::fs::OpenOptions::new().access_mode(GENERIC_EXECUTE.0).open(of_windows());
    started.is_err_and(|problem| problem.kind() == std::io::ErrorKind::PermissionDenied)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "looks at the apps of whoever runs it"]
    fn who_notifies() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        apps().iter().for_each(|id| println!("{id:.70} | {:?} | {:?}", crate::app::find(id), level(id)));
    }

    #[test]
    fn an_app_is_heard_until_it_is_told_otherwise() {
        let app = "ksuite test app";
        assert_eq!(level(app), Level::Shown);
        for wanted in [Level::Off, Level::Listed, Level::Shown] {
            set_level(app, wanted);
            assert_eq!(level(app), wanted);
        }
        assert!(apps().iter().any(|known| known == app));
        ["Enabled", "ShowBanner"].iter().for_each(|name| crate::registry::forget(&format!(r"{APPS}\{app}"), name));
        assert!(!apps().iter().any(|known| known == app), "it left something behind");
        assert!(of_windows().exists());
    }
}
