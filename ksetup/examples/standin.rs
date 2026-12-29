//! Takes the place of the suite's programs when updating is rehearsed. As the bar it has a window that nobody
//! sees and leaves when it is asked to; `broken.txt` beside it makes it end right away.

#![windows_subsystem = "windows"]

use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

fn main() {
    let own = std::env::current_exe().unwrap();
    let option = std::env::args().nth(1);
    let title = w!("kshell rehearsal");
    unsafe {
        match option.as_deref() {
            Some("--quit") => {
                if let Ok(window) = FindWindowW(w!("STATIC"), title) {
                    let _ = PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0));
                }
            }
            None if own.ends_with("kshell.exe") && !own.with_file_name("broken.txt").exists() => {
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), title, WS_POPUP, 0, 0, 0, 0, None, None, None, None).unwrap();
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).as_bool() && message.message != WM_APP {
                    DispatchMessageW(&message);
                }
            }
            _ => {}
        }
    }
}
