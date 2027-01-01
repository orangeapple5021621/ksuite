//! The few settings that only an administrator may change. The window runs without those rights, so for each
//! such change this program starts once more with them. That copy knows nothing but what is listed here.

use crate::pages::{account, file, licence, network, notifications, time, tools, updates};
use kit::registry::MACHINE;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, HLOCAL, WAIT_OBJECT_0};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
use windows::Win32::System::Registry::{RegDeleteKeyValueW, RegSetKeyValueW, REG_DWORD, REG_SZ};
use windows::Win32::System::SystemInformation::{ComputerNamePhysicalDnsHostname, SetComputerNameExW};
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

pub const SWITCH: &str = "--admin";

/// Numbers in the registry of the PC: what they are called here, their key and their name.
pub const NUMBERS: [(&str, &str, &str); 11] = [
    ("gpu scheduling", r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode"),
    ("fast startup", r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled"),
    ("developer mode", r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock", "AllowDevelopmentWithoutDevLicense"),
    ("long paths", r"SYSTEM\CurrentControlSet\Control\FileSystem", "LongPathsEnabled"),
    ("no drivers", r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "ExcludeWUDriversInQualityUpdate"),
    ("no start sound", r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI\BootAnimation", "DisableStartupSound"),
    ("processor share", r"SYSTEM\CurrentControlSet\Control\PriorityControl", "Win32PrioritySeparation"),
    ("restart after crash", r"SYSTEM\CurrentControlSet\Control\CrashControl", "AutoReboot"),
    ("crash dump", r"SYSTEM\CurrentControlSet\Control\CrashControl", "CrashDumpEnabled"),
    ("one timer", r"SYSTEM\CurrentControlSet\Control\Session Manager\kernel", "GlobalTimerResolutionRequests"),
    ("remote help", r"SYSTEM\CurrentControlSet\Control\Remote Assistance", "fAllowToGetHelp"),
];

pub fn number(name: &str) -> Option<u32> {
    let (_, key, value) = NUMBERS.iter().find(|entry| entry.0 == name)?;
    kit::registry::number(MACHINE, key, value)
}

pub fn set_number(name: &str, value: u32) {
    ask(&["number", name, &value.to_string()]);
}

/// What the copy with administrator rights ends with when a change did not work.
static WHY: AtomicI32 = AtomicI32::new(1);

pub fn because(error: &Error) {
    // Some errors say nothing, and nothing means that all went well.
    if error.code().0 != 0 {
        WHY.store(error.code().0, Relaxed);
    }
}

/// Carries out a change and leaves for good.
pub fn run_and_leave(change: &[&str]) -> ! {
    std::process::exit(if run(change) { 0 } else { WHY.load(Relaxed) })
}

/// Has the change made with administrator rights and waits for it.
pub fn ask(arguments: &[&str]) -> bool {
    attempt(arguments).is_ok()
}

/// Like `ask`, with what Windows said if the change told it with `because`.
pub fn attempt(arguments: &[&str]) -> Result<()> {
    if arguments.iter().any(|argument| argument.contains('"')) {
        return Err(Error::empty());
    }
    let quoted: Vec<String> = arguments.iter().map(|argument| format!("\"{}\"", argument.trim_end_matches('\\'))).collect();
    let arguments = HSTRING::from(format!("{SWITCH} {}", quoted.join(" ")));
    let program = HSTRING::from(std::env::current_exe().unwrap_or_default().as_os_str());
    let mut start = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut start)?;
        if start.hProcess.is_invalid() {
            return Err(Error::empty());
        }
        let mut code = 1;
        let ended = WaitForSingleObject(start.hProcess, INFINITE) == WAIT_OBJECT_0;
        let _ = GetExitCodeProcess(start.hProcess, &mut code);
        let _ = CloseHandle(start.hProcess);
        if ended && code == 0 { Ok(()) } else { Err(HRESULT(code as i32).into()) }
    }
}

/// Makes a secret unreadable for everybody but this person, because a command line can be read by every program.
pub fn seal(secret: &str) -> String {
    let mut plain = secret.as_bytes().to_vec();
    let sealed = turned(&mut plain, |from, to| unsafe { CryptProtectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) });
    plain.fill(0);
    sealed.unwrap_or_default().iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn unseal(sealed: &str) -> Option<String> {
    let mut bytes = (0..sealed.len()).step_by(2).map(|at| u8::from_str_radix(sealed.get(at..at + 2)?, 16).ok()).collect::<Option<Vec<u8>>>()?;
    String::from_utf8(turned(&mut bytes, |from, to| unsafe { CryptUnprotectData(from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, to) })?).ok()
}

fn turned(bytes: &mut [u8], how: impl Fn(&CRYPT_INTEGER_BLOB, &mut CRYPT_INTEGER_BLOB) -> Result<()>) -> Option<Vec<u8>> {
    let from = CRYPT_INTEGER_BLOB { cbData: bytes.len() as u32, pbData: bytes.as_mut_ptr() };
    let mut to = CRYPT_INTEGER_BLOB::default();
    how(&from, &mut to).ok()?;
    let _memory = unsafe { Owned::new(HLOCAL(to.pbData.cast())) };
    Some(unsafe { std::slice::from_raw_parts(to.pbData, to.cbData as usize) }.to_vec())
}

/// What the copy with administrator rights does. Returns whether it worked.
pub fn run(arguments: &[&str]) -> bool {
    match arguments {
        ["number", name, value] => {
            let (Some((_, key, name)), Ok(value)) = (NUMBERS.iter().find(|entry| entry.0 == *name), value.parse()) else { return false };
            write_number(key, name, value)
        }
        ["rename", name] => is_computer_name(name) && unsafe { SetComputerNameExW(ComputerNamePhysicalDnsHostname, &HSTRING::from(*name)) }.is_ok(),
        ["clock", when] => time::set_clock(when),
        ["clock by internet", follow] => time::follow_the_internet(*follow == "yes"),
        ["internet clock"] => time::ask_the_internet(),
        ["pause updates", weeks] => weeks.parse().is_ok_and(updates::pause),
        ["update", which] => updates::install(which),
        ["clean updates"] => quietly("dism.exe", &["/Online", "/Cleanup-Image", "/StartComponentCleanup", "/Quiet"]),
        ["name servers", adapter, servers] => network::use_servers(adapter, servers),
        ["trust", adapter, yes] => network::trust(adapter, *yes == "yes"),
        ["licence", ref what @ ..] => licence::run(what).is_ok(),
        ["notifications"] => notifications::renew(),
        ["full name", user, name] => account::rename(user, name),
        ["picture", user, file] => account::use_picture(user, file),
        ["rights" | "rights follow" | "owner", ..] => file::rights::run(arguments),
        _ => tools::run(arguments),
    }
}

pub fn write_number(key: &str, name: &str, value: u32) -> bool {
    unsafe { RegSetKeyValueW(MACHINE, &HSTRING::from(key), &HSTRING::from(name), REG_DWORD.0, Some((&raw const value).cast()), 4) }.is_ok()
}

pub fn write_text(key: &str, name: &str, value: &str) -> bool {
    let units: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let size = size_of_val(units.as_slice()) as u32;
    unsafe { RegSetKeyValueW(MACHINE, &HSTRING::from(key), &HSTRING::from(name), REG_SZ.0, Some(units.as_ptr().cast()), size) }.is_ok()
}

pub fn remove(key: &str, name: &str) {
    let _ = unsafe { RegDeleteKeyValueW(MACHINE, &HSTRING::from(key), &HSTRING::from(name)) };
}

/// What Windows accepts as the name of a PC everywhere.
pub fn is_computer_name(name: &str) -> bool {
    let fits = (1..=15).contains(&name.len()) && !name.starts_with('-') && !name.ends_with('-');
    fits && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') && !name.chars().all(|c| c.is_ascii_digit())
}

/// Runs a command of Windows without its black window.
pub fn quietly(program: &str, arguments: &[&str]) -> bool {
    ending(program, arguments) == Some(0)
}

/// The same for commands that say more than whether it worked.
pub fn ending(program: &str, arguments: &[&str]) -> Option<i32> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new(program).args(arguments).creation_flags(NO_WINDOW).status().ok()?.code()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_changes_are_made() {
        assert!(!run(&["number", "something else", "1"]) && !run(&["number", "long paths", "x"]) && !run(&["format"]) && !run(&[]));
        assert!(!ask(&["number", "a\" --more \"b", "1"]), "nothing can be smuggled in");
    }

    #[test]
    fn secrets_only_come_back_whole() {
        let sealed = seal("correct horse \u{FC}");
        assert!(!sealed.contains("horse") && sealed.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(unseal(&sealed).as_deref(), Some("correct horse \u{FC}"));
        assert!(unseal(&sealed[2..]).is_none() && unseal("zz").is_none() && unseal("").is_none());
    }

    #[test]
    fn names_of_a_pc() {
        assert!(is_computer_name("DESKTOP-1") && is_computer_name("living-room"));
        assert!(!["", "12345", "-a", "a-", "two words", "far-too-long-for-a-pc", "\u{FC}ber"].into_iter().any(is_computer_name));
    }
}
