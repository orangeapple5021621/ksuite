#![windows_subsystem = "windows"]

mod app;
mod ask;
mod beside;
mod bell;
mod book;
mod brush;
mod call;
mod cover;
mod crowd;
mod demo;
mod door;
mod dress;
mod friends;
mod home;
mod key;
mod lay;
mod line;
mod lock;
mod markup;
mod model;
mod native;
mod net;
mod page;
mod panel;
mod phone;
mod picture;
mod pipes;
mod plugins;
mod post;
mod scene;
mod sheet;
mod side;
#[cfg(test)]
mod stage;
mod tabs;
mod talk;
mod time;
mod veil;
mod view;
mod voice;
mod wire;
mod write;

use kit::{Event, Win};
use std::path::PathBuf;
use view::Chat;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SW_SHOWNORMAL};

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let ["--shot", layout, w, h, out] = arguments[..] {
        return view::shot(layout, w, h, out);
    }
    // The suite is being removed.
    if arguments == ["--forget"] {
        key::Key::forget();
        return native::forget();
    }
    if arguments == ["--quit"] {
        return native::running().into_iter().for_each(|window| Win { hwnd: window }.post(view::END, 0, 0));
    }
    let is_away = arguments == ["--away"];
    // Anything else is a file that somebody wants to send.
    let files: Vec<PathBuf> = arguments.iter().filter_map(|path| std::path::absolute(path).ok()).filter(|path| path.is_file()).collect();
    if let Some(window) = native::running() {
        let files: Vec<_> = files.iter().map(|path| path.to_string_lossy()).collect();
        return kit::window::hand(window, &files.join("\n"));
    }
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    kit::crash::recover(&[]);
    let mut chat = Chat::new();
    chat.size = native::kept_size().unwrap_or(chat.size);
    chat.bring(files);
    let (w, h) = chat.size;
    let Ok(win) = Win::framed("Kcord", w, h, Box::new(chat)) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    native::hide_from_screens(win);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    if !is_away {
        win.show(SW_SHOWNORMAL);
        win.focus();
    }
    kit::window::run();
    // The page can't end while it stands in a window that listens to nobody.
    let _ = unsafe { DestroyWindow(win.hwnd) };
    page::settle();
}
