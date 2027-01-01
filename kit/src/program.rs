//! What a program file says about itself.

use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, LocalFree, ERROR_VIRUS_DELETED, ERROR_VIRUS_INFECTED, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;

/// The program behind a process id, or nothing if it is none of ours to know.
pub fn path_of(id: u32) -> String {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return String::new() };
        let (mut path, mut length) = ([0u16; 1024], 1024);
        let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut length);
        let _ = CloseHandle(process);
        read.map_or(String::new(), |_| String::from_utf16_lossy(&path[..length as usize]))
    }
}

/// Virus protection has removed this file or lets nobody have it. Somebody who only has it open at the moment does not count.
pub fn is_taken(file: &Path) -> bool {
    let is_about_a_virus = |code: i32| [ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED].iter().any(|known| known.0 as i32 == code);
    let read = std::fs::File::open(file).and_then(|mut file| std::io::Read::read(&mut file, &mut [0]));
    read.is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error().is_some_and(is_about_a_virus))
}

/// The id of the user this program runs for, as Windows writes it.
pub fn own_user() -> Result<String> {
    unsafe {
        let mut token = Owned::new(HANDLE::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut *token)?;
        let (mut buffer, mut size) = ([0u64; 32], 0);
        GetTokenInformation(*token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size)?;
        let mut text = PWSTR::null();
        ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text)?;
        let id = text.to_string();
        LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(id?)
    }
}

/// The "File description" from a program's properties.
pub fn description(path: &str) -> Option<String> {
    entry(path, "FileDescription")
}

/// The company that a program says it is from.
pub fn maker(path: &str) -> Option<String> {
    entry(path, "CompanyName")
}

fn entry(path: &str, name: &str) -> Option<String> {
    unsafe {
        let path = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as *mut _).ok()?;
        let (mut value, mut length) = (std::ptr::null_mut(), 0);
        VerQueryValueW(data.as_ptr() as *const _, w!(r"\VarFileInfo\Translation"), &mut value, &mut length).ok().ok()?;
        if length < 4 {
            return None;
        }
        let language = *(value as *const [u16; 2]);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\{name}", language[0], language[1]));
        VerQueryValueW(data.as_ptr() as *const _, &key, &mut value, &mut length).ok().ok()?;
        let text = std::slice::from_raw_parts(value as *const u16, length as usize);
        // Some programs give a length that runs into the next entry.
        let text = String::from_utf16_lossy(text.split(|c| *c == 0).next()?).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}

/// Ends a process. False if this needs more rights. Exit code 1 tells Windows and the bar that Explorer did not
/// mean to end, so one of them starts it again.
pub fn end(id: u32) -> bool {
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, id) else {
            // Gone already, for example because its parent closed it.
            return OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).map(|process| CloseHandle(process)).is_err();
        };
        let has_ended = TerminateProcess(process, 1).is_ok();
        let _ = CloseHandle(process);
        has_ended
    }
}
