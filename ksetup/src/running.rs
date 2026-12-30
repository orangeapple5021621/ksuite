//! The programs that are running, by the files they were started from.

use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct Program {
    pub id: u32,
    /// What started it.
    pub parent: u32,
    pub path: PathBuf,
}

/// Those that lie in `folder` or below it, without this one.
pub fn below(folder: &Path) -> Vec<Program> {
    let plain = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
    let folder = plain(folder);
    all().into_iter().filter(|program| program.id != std::process::id() && plain(&program.path).starts_with(&folder)).collect()
}

pub fn all() -> Vec<Program> {
    let mut found = Vec::new();
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let all = Owned::new(all);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*all, &mut entry).is_ok();
        while more {
            let path = kit::program::path_of(entry.th32ProcessID);
            if !path.is_empty() {
                found.push(Program { id: entry.th32ProcessID, parent: entry.th32ParentProcessID, path: path.into() });
            }
            more = Process32NextW(*all, &mut entry).is_ok();
        }
    }
    found
}

/// Closes the programs that run from these files.
pub fn end(files: &[PathBuf]) {
    let is_one = |program: &Program| files.iter().any(|file| file.to_string_lossy().eq_ignore_ascii_case(&program.path.to_string_lossy()));
    all().iter().filter(|program| is_one(program)).for_each(Program::end);
}

impl Program {
    pub fn end(&self) {
        const PATIENCE: u32 = 2000;
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, self.id) {
                let process = Owned::new(process);
                let _ = TerminateProcess(*process, 0);
                WaitForSingleObject(*process, PATIENCE);
            }
        }
    }

    /// Whether it shows something that the user could still be busy with.
    pub fn has_window(&self) -> bool {
        let mut search = (self.id, false);
        let _ = unsafe { EnumWindows(Some(look), LPARAM((&raw mut search) as isize)) };
        search.1
    }
}

impl Program {
    /// Whether one of its windows has this title, even if nobody can see it.
    pub fn owns(&self, title: &str) -> bool {
        self.window(title).is_some()
    }

    /// Whether the window with this title carries this mark.
    pub fn is_marked(&self, title: &str, mark: PCWSTR) -> bool {
        self.window(title).is_some_and(|window| !unsafe { GetPropW(window, mark) }.is_invalid())
    }

    fn window(&self, title: &str) -> Option<HWND> {
        let (title, mut last) = (HSTRING::from(title), None);
        while let Ok(window) = unsafe { FindWindowExW(None, last, None, &title) } {
            let mut owner = 0;
            unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
            if owner == self.id {
                return Some(window);
            }
            last = Some(window);
        }
        None
    }
}

unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
    let (wanted, found) = &mut *(search.0 as *mut (u32, bool));
    let mut owner = 0;
    GetWindowThreadProcessId(window, Some(&mut owner));
    // Input methods keep visible windows without a title in every program.
    *found |= owner == *wanted && IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0;
    (!*found).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_by_their_folder() {
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(!below(&system).is_empty() && below(Path::new(r"C:\no such folder")).is_empty());
        let own = std::env::current_exe().unwrap();
        assert!(all().iter().any(|program| program.path == own) && !below(own.parent().unwrap()).iter().any(|program| program.path == own));
    }
}
