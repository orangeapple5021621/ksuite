//! Starts the programs that start with Windows, which Explorer does as long as it is there.

use crate::apps;
use kit::registry::{self, USER};
use std::path::Path;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::*;

const ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
/// Gone when the user signs out.
const STARTED: &str = r"Software\ksuite\Started";
/// Where Explorer writes down for each session what it has started, and what it calls that.
const EXPLORERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\SessionInfo";
const ITS_MARKS: [&str; 2] = ["RunStuffHasBeenRun", "StartupHasBeenRun"];
/// All at the same time would keep the bar and the desktop waiting.
const PAUSE: Duration = Duration::from_millis(150);

/// Runs everything that is switched on, one time for every sign-in.
pub fn run() {
    if !is_first(STARTED, &sign_in()) {
        return;
    }
    tell_explorer();
    for name in registry::values(USER, ONCE) {
        let command = registry::text(USER, ONCE, &name);
        // Taken off the list before it runs, so one that restarts the PC doesn't do so for ever.
        let _ = unsafe { RegDeleteKeyValueW(USER, &HSTRING::from(ONCE), &HSTRING::from(&name)) };
        command.iter().for_each(|command| start(command));
    }
    kit::startup::entries().iter().filter(|entry| entry.on).for_each(|entry| match (&entry.task, entry.list) {
        (Some(task), _) => task.start(),
        (_, "StartupFolder") => apps::execute(&entry.command, "open"),
        _ => start(&entry.command),
    });
}

/// Explorer has started everything already at this sign-in.
pub fn settle() {
    is_first(STARTED, &sign_in());
}

/// It would start everything once more if it came back before the user signs out.
fn tell_explorer() {
    let mut session = 0;
    if unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }.is_ok() {
        ITS_MARKS.iter().for_each(|mark| _ = is_first(&format!(r"{EXPLORERS}\{session}"), mark));
    }
}

fn start(command: &str) {
    let (program, arguments) = split(command, |file| Path::new(file).is_file());
    apps::execute_with(program, arguments, "open");
    std::thread::sleep(PAUSE);
}

/// The program of a command line and what is meant for it. Many leave out the quotes around a path with spaces.
fn split(command: &str, is_there: impl Fn(&str) -> bool) -> (&str, &str) {
    let command = command.trim();
    if let Some((program, rest)) = command.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        return (program, rest.trim_start());
    }
    let ends = command.match_indices(' ').map(|(at, _)| at).chain([command.len()]);
    let end = ends.into_iter().find(|end| is_there(&command[..*end]) || is_there(&format!("{}.exe", &command[..*end])));
    let end = end.or_else(|| command.find(' ')).unwrap_or(command.len());
    (&command[..end], command[end..].trim_start())
}

/// The number that Windows gives to every sign-in.
fn sign_in() -> String {
    let (mut token, mut about, mut size) = (HANDLE::default(), TOKEN_STATISTICS::default(), 0);
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_ok() {
            let _ = GetTokenInformation(token, TokenStatistics, Some(&raw mut about as *mut _), size_of_val(&about) as u32, &mut size);
            let _ = CloseHandle(token);
        }
    }
    format!("{:x}-{:x}", about.AuthenticationId.HighPart, about.AuthenticationId.LowPart)
}

fn is_first(key: &str, sign_in: &str) -> bool {
    let (mut open, mut how) = (HKEY::default(), REG_CREATE_KEY_DISPOSITION::default());
    unsafe {
        let key = HSTRING::from(format!(r"{key}\{sign_in}"));
        let made = RegCreateKeyExW(USER, &key, None, None, REG_OPTION_VOLATILE, KEY_READ, None, &mut open, Some(&mut how)).is_ok();
        let _ = RegCloseKey(open);
        made && how == REG_CREATED_NEW_KEY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_told_from_what_is_meant_for_them() {
        let there = |file: &str| [r"C:\My Tools\a b.exe", r"C:\Bar\bar.exe"].contains(&file);
        for (command, program, arguments) in [
            (r#""C:\My Tools\a b.exe" --quiet "x y""#, r"C:\My Tools\a b.exe", r#"--quiet "x y""#),
            (r"C:\My Tools\a b.exe -silent", r"C:\My Tools\a b.exe", "-silent"),
            (r"C:\My Tools\a b", r"C:\My Tools\a b", ""),
            (r"C:\Bar\bar.exe", r"C:\Bar\bar.exe", ""),
            ("rundll32 some.dll,Go", "rundll32", "some.dll,Go"),
            ("  ", "", ""),
        ] {
            assert_eq!(split(command, there), (program, arguments), "{command}");
        }
    }

    #[test]
    fn a_sign_in_is_only_new_once() {
        let key = format!(r"Software\ksuite\Started test {}", std::process::id());
        assert!(sign_in() != "0-0" && sign_in() == sign_in());
        assert!(is_first(&key, "a") && !is_first(&key, "a") && is_first(&key, "b"));
        let _ = unsafe { RegDeleteTreeW(USER, &HSTRING::from(&key)) };
    }
}
