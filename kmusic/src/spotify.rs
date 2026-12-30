//! Spotify itself: where it is, which one it is, and how it is started and ended.

use kit::program::path_of;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PROGRAM: &str = "Spotify.exe";

fn roaming() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
}

pub fn program() -> PathBuf {
    roaming().join("Spotify").join(PROGRAM)
}

pub fn spicetify() -> PathBuf {
    roaming().join("spicetify")
}

/// Such as `1.2.88.484`. Nothing if there is no Spotify.
pub fn version(program: &Path) -> String {
    let name = HSTRING::from(program);
    let read = || unsafe {
        let mut about = vec![0u8; GetFileVersionInfoSizeW(&name, None) as usize];
        GetFileVersionInfoW(&name, None, about.len() as u32, about.as_mut_ptr().cast()).ok()?;
        let (mut found, mut size) = (std::ptr::null_mut(), 0);
        VerQueryValueW(about.as_ptr().cast(), w!("\\"), &mut found, &mut size).ok().ok()?;
        let fixed = found.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        let parts = [fixed.dwFileVersionMS >> 16, fixed.dwFileVersionMS & 0xFFFF, fixed.dwFileVersionLS >> 16, fixed.dwFileVersionLS & 0xFFFF];
        Some(parts.map(|part| part.to_string()).join("."))
    };
    read().unwrap_or_default()
}

/// The processes of Spotify that run from `folder`, so that nobody else's are touched.
fn running(folder: &Path) -> Vec<u32> {
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let list = Owned::new(list);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*list, &mut entry).is_ok();
        while more {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            if name.trim_end_matches('\0').eq_ignore_ascii_case(PROGRAM) && Path::new(&path_of(entry.th32ProcessID)).parent().is_some_and(|own| same(own, folder)) {
                all.push(entry.th32ProcessID);
            }
            more = Process32NextW(*list, &mut entry).is_ok();
        }
    }
    all
}

fn same(one: &Path, other: &Path) -> bool {
    one.as_os_str().eq_ignore_ascii_case(other.as_os_str())
}

fn folder() -> PathBuf {
    program().parent().map(Path::to_path_buf).unwrap_or_default()
}

pub fn is_running() -> bool {
    !running(&folder()).is_empty()
}

/// Asks Spotify to close, and ends it if it only hides. Its songs and settings are kept by then: it writes them
/// down as they change.
pub fn close() {
    const POLITE: u32 = 1500;
    let all = running(&folder());
    unsafe extern "system" fn ask(window: HWND, all: LPARAM) -> BOOL {
        let mut owner = 0;
        GetWindowThreadProcessId(window, Some(&mut owner));
        if (*(all.0 as *const Vec<u32>)).contains(&owner) && IsWindowVisible(window).as_bool() {
            let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        true.into()
    }
    let _ = unsafe { EnumWindows(Some(ask), LPARAM(&raw const all as isize)) };
    for process in all {
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, process) else { continue };
            let process = Owned::new(process);
            if WaitForSingleObject(*process, POLITE) == WAIT_TIMEOUT {
                let _ = TerminateProcess(*process, 0);
                WaitForSingleObject(*process, POLITE);
            }
        }
    }
}

pub fn start() -> std::io::Result<()> {
    std::process::Command::new(program()).current_dir(folder()).spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let version = version(&system);
        assert!(version.starts_with("10.0.") && version.split('.').count() == 4, "{version}");
        assert!(super::version(Path::new("C:\\nothing.exe")).is_empty() && running(Path::new("C:\\nothing")).is_empty());
    }
}
