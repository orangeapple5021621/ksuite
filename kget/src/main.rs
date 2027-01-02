//! Get: finds programs, installs them and keeps them new. `kget [updates | installed | PROGRAM | LINK | FILE]`
#![windows_subsystem = "windows"]

mod about;
mod jobs;
mod keeps;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
mod view;
mod yaml;

use kit::{Event, Win};
use native::store;
use std::path::{Path, PathBuf};
use view::View;
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Marks the window, so that it is there only once.
const WINDOW: windows::core::PCWSTR = w!("ksuite get window");

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    native::begin();
    if native::serves(&words) {
        return;
    }
    kit::window::init();
    kit::settings::Settings::load();
    match words[..] {
        ["--shot", index, page, words, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(Path::new(index), page, words, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        }
        [] => show(""),
        [page] => show(page),
        _ => {}
    }
}

/// Where the list and what the person wants of it are kept.
fn folder() -> PathBuf {
    let folder = kit::settings::folder().join("get");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

fn show(page: &str) {
    if kit::window::hand_over(WINDOW, page) {
        return;
    }
    let Ok(win) = Win::framed("Get", 980, 700, Box::new(View::new(store::read(page)))) else { return };
    win.sign(WINDOW);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
