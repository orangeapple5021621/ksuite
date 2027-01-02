//! Quick Send: hands files to a phone or another PC in the same network, and takes some from there. `ksend [FILES]`
#![windows_subsystem = "windows"]

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod page;
mod qr;
mod serve;
mod view;

use kit::{Event, Win};
use std::path::PathBuf;
use view::View;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP};

/// The window is there and can begin.
pub const START: u32 = WM_APP + 4;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    if let ["--shot", kind, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let ([w, h], scale) = ([w, h].map(|long| long.parse().unwrap_or(1)), scale.parse().unwrap_or(1.0));
        let _ = view::picture(kind, w, h, scale).save(out);
        return;
    }
    let files = words.into_iter().filter_map(|word| std::path::absolute(PathBuf::from(word)).ok()).collect();
    let Ok(win) = Win::small("Quick Send", view::SIZE.0, view::SIZE.1, None, Box::new(View::new(files))) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(Event::User(START, 0, 0));
    kit::window::run();
}
