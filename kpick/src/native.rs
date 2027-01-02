//! Starts Files and waits for it, or does without it.

use crate::files::{read, Answer, Wish};
use std::io::{Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A window has this property while it shows Windows' own window on purpose.
pub const WINDOWS_OWN: PCWSTR = w!("ksuite: Windows' own");

impl Wish<'_> {
    /// Does without Files, as where Kcord is installed alone.
    pub(crate) fn ask_system(&self, owner: HWND) -> Result<Vec<PathBuf>> {
        let saves = self.mode == "save";
        let texts: Vec<_> = self.types.iter().map(|(label, patterns)| (HSTRING::from(*label), HSTRING::from(*patterns))).collect();
        let types: Vec<_> = texts.iter().map(|(label, patterns)| COMDLG_FILTERSPEC { pszName: PCWSTR(label.as_ptr()), pszSpec: PCWSTR(patterns.as_ptr()) }).collect();
        unsafe {
            let dialog: IFileDialog = CoCreateInstance(if saves { &FileSaveDialog } else { &FileOpenDialog }, None, CLSCTX_INPROC_SERVER)?;
            let more = match self.mode {
                "many" => FOS_ALLOWMULTISELECT,
                "folder" => FOS_PICKFOLDERS,
                _ => FILEOPENDIALOGOPTIONS(0),
            };
            dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | more)?;
            dialog.SetTitle(&HSTRING::from(self.title))?;
            dialog.SetFileName(&HSTRING::from(self.name))?;
            if !types.is_empty() && self.mode != "folder" {
                dialog.SetFileTypes(&types)?;
                dialog.SetFileTypeIndex(self.kind as u32 + 1)?;
            }
            if let Some(ending) = Path::new(self.name).extension().filter(|_| saves) {
                dialog.SetDefaultExtension(&HSTRING::from(ending))?;
            }
            if let Some(folder) = self.near.and_then(Path::parent).filter(|folder| folder.is_dir()) {
                dialog.SetFolder(&SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)?)?;
            }
            dialog.Show(Some(owner))?;
            let path = |item: IShellItem| Ok(PathBuf::from(item.GetDisplayName(SIGDN_FILESYSPATH)?.to_hstring().to_os_string()));
            let Ok(many) = dialog.cast::<IFileOpenDialog>() else { return Ok(vec![path(dialog.GetResult()?)?]) };
            let all = many.GetResults()?;
            (0..all.GetCount()?).map(|i| path(all.GetItemAt(i)?)).collect()
        }
    }
}

/// Files lies next to this library, or with the rest of the suite.
fn program() -> Option<PathBuf> {
    let mut library = HMODULE::default();
    let mut path = [0u16; 1024];
    unsafe {
        let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
        GetModuleHandleExW(flags, PCWSTR(program as *const u16), &mut library).ok()?;
        let length = GetModuleFileNameW(Some(library), &mut path) as usize;
        let beside = PathBuf::from(String::from_utf16_lossy(path.get(..length)?)).with_file_name("kfiles.exe");
        let suite = std::env::var_os("LOCALAPPDATA").map(|data| Path::new(&data).join("ksuite\\kfiles.exe"));
        [Some(beside), suite].into_iter().flatten().find(|path| path.exists())
    }
}

pub fn ask(owner: HWND, request: &str) -> Answer {
    let was_on = !owner.is_invalid() && unsafe { IsWindowEnabled(owner) }.as_bool();
    let shut = |on: bool| {
        if was_on {
            let _ = unsafe { EnableWindow(owner, on) };
        }
    };
    let Some(mut files) = start(request) else { return Answer::None };
    shut(false);
    let answer = wait(&mut files);
    shut(true);
    answer.map_or(Answer::None, |text| read(&text))
}

fn start(request: &str) -> Option<Child> {
    let request = format!("process\t{}\n{request}", std::process::id());
    let mut command = Command::new(program()?);
    command.arg("--pick").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut files = command.creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let _ = unsafe { AllowSetForegroundWindow(files.id()) };
    // Closing the pipe tells Files that this was all.
    if files.stdin.take()?.write_all(request.as_bytes()).is_err() {
        let _ = files.kill();
        return None;
    }
    Some(files)
}

/// Waits for the end of the answer and handles this thread's window messages meanwhile. Gives up if Files never shows:
/// whoever asked would only see a program that no longer reacts.
fn wait(files: &mut Child) -> Option<String> {
    const PATIENCE: Duration = Duration::from_secs(8);
    const LOOK_AGAIN: u32 = 200;
    /// What Files has written arrives well within this.
    const REST: u32 = 500;
    let mut answers = files.stdout.take()?;
    let heard = Arc::new(Mutex::new(Vec::new()));
    let hears = heard.clone();
    let reading = std::thread::Builder::new().spawn(move || {
        let mut part = [0; 4096];
        while let Ok(length @ 1..) = answers.read(&mut part) {
            hears.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(&part[..length]);
        }
    });
    let Ok(reading) = reading else {
        let _ = files.kill();
        return None;
    };
    let done = [HANDLE(reading.as_raw_handle()), HANDLE(files.as_raw_handle())];
    let (start, mut is_shown) = (Instant::now(), false);
    unsafe {
        loop {
            match MsgWaitForMultipleObjectsEx(Some(&done), if is_shown { INFINITE } else { LOOK_AGAIN }, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0 {
                0 => break,
                // Something that was started from there may hold the line open for hours.
                1 => {
                    WaitForSingleObject(done[0], REST);
                    break;
                }
                _ => {}
            }
            is_shown = is_shown || has_window(files.id());
            if !is_shown && start.elapsed() > PATIENCE {
                let _ = files.kill();
                return None;
            }
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    // The program is closing; its own loop has to hear of it.
                    let _ = files.kill();
                    PostQuitMessage(message.wParam.0 as i32);
                    return Some("cancelled".into());
                }
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    let text = std::mem::take(&mut *heard.lock().unwrap_or_else(PoisonError::into_inner));
    String::from_utf8(text).ok()
}

/// Whether this process shows a window.
fn has_window(process: u32) -> bool {
    unsafe extern "system" fn look(window: HWND, wanted: LPARAM) -> BOOL {
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        let is_it = process as isize == wanted.0 && unsafe { IsWindowVisible(window) }.as_bool();
        (!is_it).into()
    }
    // It stops at the first one and calls that a failure.
    unsafe { EnumWindows(Some(look), LPARAM(process as isize)) }.is_err()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nobody_waits_for_what_was_started_from_files() {
        let mut command = Command::new("cmd.exe");
        command.raw_arg(r#"/c echo cancelled&start "" /b cmd /c "ping -n 6 127.0.0.1 >nul""#).stdout(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
        let (mut files, start) = (command.spawn().unwrap(), Instant::now());
        let text = wait(&mut files).unwrap();
        assert!(matches!(read(&text), Answer::Cancelled), "{text:?}");
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    }
}
