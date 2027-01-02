//! Photos: shows pictures, one after the other as they lie in their folder.
#![windows_subsystem = "windows"]

mod deeds;
mod files;
mod film;
mod gallery;
mod load;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod paint;
mod place;
mod view;

use kit::Win;
use std::path::PathBuf;
use view::{Photos, Taste};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let ["--shot", path, state, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        return view::shot(path.as_ref(), state, out);
    }
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    let paths: Vec<PathBuf> = words.iter().filter_map(|word| files::linked(word)).collect();
    let taste = Taste::load();
    let (w, h) = taste.size;
    let Ok(win) = Win::framed("Photos", w, h, Box::new(Photos::new(taste, paths))) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(kit::Event::User(view::START, 0, 0));
    kit::window::run();
}
