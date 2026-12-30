#![windows_subsystem = "windows"]
//! A soundboard that can also put its sounds, and whatever Spotify plays, into the microphone.

mod apps;
mod board;
mod decode;
mod engine;
mod hook;
mod hush;
mod native;
mod tone;
mod view;

use kit::sound as device;
use kit::Win;
use view::{Page, Window};
use windows::core::w;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "Soundboard";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        // The installer asks for this.
        ["--detach"] => {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            hook::detach();
        }
        ["--guard", soundboard] => hush::guard(soundboard.parse().unwrap_or(0)),
        ["--shot", page, path] => view::shot(page, path),
        [page] => run(Page::named(page)),
        _ => run(Page::Board),
    }
}

fn run(page: Page) {
    kit::window::init();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    unsafe {
        if let Ok(open) = FindWindowW(w!("ksuite"), w!("Soundboard")) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    kit::settings::Settings::load();
    let window = Window::new(page, board::Board::load(), Some(engine::Engine::start(hush::note())));
    let Ok(win) = Win::framed(TITLE, view::WIDTH, view::HEIGHT, Box::new(window)) else { return };
    view::begin(win);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
