//! What a program file says about itself.

use windows::core::*;
use windows::Win32::Foundation::CloseHandle;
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

/// The "File description" from a program's properties.
pub fn description(path: &str) -> Option<String> {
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
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", language[0], language[1]));
        VerQueryValueW(data.as_ptr() as *const _, &key, &mut value, &mut length).ok().ok()?;
        let text = std::slice::from_raw_parts(value as *const u16, length as usize);
        // Some programs give a length that runs into the next entry.
        let text = String::from_utf16_lossy(text.split(|c| *c == 0).next()?).trim().to_string();
        (!text.is_empty()).then_some(text)
    }
}
