//! What the window needs from Windows itself.

use kit::Win;
use kpick::files::Wish;
use std::path::{Path, PathBuf};
use windows::core::{w, HSTRING};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn choose_picture(win: Win, folder: bool, near: Option<&Path>) -> Option<PathBuf> {
    const TYPES: [(&str, &str); 2] = [("Pictures", "*.gif;*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.heic;*.avif;*.tif;*.tiff"), ("Every file", "*.*")];
    let wish = Wish { mode: if folder { "folder" } else { "open" }, title: "Background", near, name: "", types: if folder { &[] } else { &TYPES }, kind: 0 };
    kit::window::modal(|| wish.ask(win.hwnd)).pop()
}

/// The program that somebody would lose with this shell. Shells that start themselves once more to do
/// their work, like Git Bash, do not count.
pub fn busy(shell: u32) -> Option<String> {
    let name = |entry: &PROCESSENTRY32W| String::from_utf16_lossy(&entry.szExeFile).trim_end_matches('\0').to_lowercase();
    let all: Vec<(u32, u32, String)> = processes().iter().map(|entry| (entry.th32ProcessID, entry.th32ParentProcessID, name(entry))).collect();
    let mut at = shell;
    loop {
        let own = &all.iter().find(|(id, ..)| *id == at)?.2;
        let helpers = ["conhost.exe", "openconsole.exe", "wslhost.exe"];
        let (id, _, child) = all.iter().find(|(id, parent, name)| *parent == at && *id != at && !helpers.contains(&name.as_str()))?;
        if child != own {
            return Some(child.trim_end_matches(".exe").to_string());
        }
        at = *id;
    }
}

fn processes() -> Vec<PROCESSENTRY32W> {
    let mut all = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return all };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(list, &mut entry);
        while more.is_ok() {
            all.push(entry);
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
    }
    all
}

/// Opens an address in the browser. A program could print anything as a link, so files are only shown.
pub fn open_link(address: &str) {
    let lower = address.to_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|start| lower.starts_with(start)) {
        unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(address), None, None, SW_SHOWNORMAL) };
    } else if let Some(path) = file_of(address) {
        if let Some(files) = kit::sibling("kfiles.exe").filter(|_| path.exists()) {
            let way: &[&str] = if path.is_dir() { &[] } else { &["--select"] };
            let _ = std::process::Command::new(files).args(way).arg(path).spawn();
        }
    }
}

/// The path in a `file:` address of this PC.
fn file_of(address: &str) -> Option<PathBuf> {
    let rest = address.get(..5).filter(|start| start.eq_ignore_ascii_case("file:")).map(|_| &address[5..])?;
    let path = rest.trim_start_matches('/');
    // Anything else would lead to another PC.
    let is_here = path.as_bytes().get(1) == Some(&b':');
    is_here.then(|| crate::session::plain(path).replace('/', "\\").into())
}

/// Puts the list of an input method, as for Japanese, beside the cursor.
pub fn write_at(window: HWND, (x, y, high): (i32, i32, i32)) {
    unsafe {
        let method = ImmGetContext(window);
        if method.is_invalid() {
            return;
        }
        let form = COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x, y }, ..Default::default() };
        let _ = ImmSetCompositionWindow(method, &form);
        let list = CANDIDATEFORM { dwStyle: CFS_EXCLUDE, ptCurrentPos: POINT { x, y }, rcArea: RECT { left: x, top: y, right: x + 1, bottom: y + high }, ..Default::default() };
        let _ = ImmSetCandidateWindow(method, &list);
        let _ = ImmReleaseContext(window, method);
    }
}

pub fn keep_on_top(window: HWND, on: bool) {
    let after = if on { HWND_TOPMOST } else { HWND_NOTOPMOST };
    let _ = unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// Fills the whole screen with the window and returns how it was before.
pub fn fill_screen(window: HWND) -> WINDOWPLACEMENT {
    let mut before = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe {
        let _ = GetWindowPlacement(window, &mut before);
        let screen = kit::window::monitor_area(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), false);
        frame(window, false);
        let _ = SetWindowPos(window, Some(HWND_TOP), screen.x as i32, screen.y as i32, screen.w as i32, screen.h as i32, SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
    }
    before
}

pub fn leave_screen(window: HWND, before: &WINDOWPLACEMENT) {
    unsafe {
        frame(window, true);
        let _ = SetWindowPlacement(window, before);
        let _ = SetWindowPos(window, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOOWNERZORDER);
    }
}

unsafe fn frame(window: HWND, on: bool) {
    let style = GetWindowLongPtrW(window, GWL_STYLE);
    let framed = WS_OVERLAPPEDWINDOW.0 as isize;
    SetWindowLongPtrW(window, GWL_STYLE, if on { style | framed } else { style & !framed });
    let corners = if on { DWMWCP_ROUND } else { DWMWCP_DONOTROUND };
    let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const _, size_of_val(&corners) as u32);
}

/// Starts this program once more.
pub fn another(arguments: &[&str]) {
    if let Ok(own) = std::env::current_exe() {
        let _ = std::process::Command::new(own).args(arguments).spawn();
    }
}

pub fn ring() {
    let _ = unsafe { windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_this_pc_are_shown() {
        assert_eq!(file_of("file:///C:/My%20files/a.txt"), Some(r"C:\My files\a.txt".into()));
        assert_eq!(file_of("file://server/share/a.exe"), None);
        assert_eq!(file_of("https://a.example"), None);
    }

    #[test]
    fn a_program_in_a_shell_is_found() {
        let mut shell = std::process::Command::new("cmd.exe").args(["/c", "ping -n 5 127.0.0.1 > nul"]).spawn().unwrap();
        let found = (0..40).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(50));
            busy(shell.id())
        });
        assert_eq!(found.as_deref(), Some("ping"));
        let _ = shell.kill();
        let _ = std::process::Command::new("taskkill").args(["/f", "/t", "/pid", &shell.id().to_string()]).output();
    }
}
