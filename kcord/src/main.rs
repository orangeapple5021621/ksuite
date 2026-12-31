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
mod renew;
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
use std::path::{Path, PathBuf};
use view::Chat;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, SW_SHOWNORMAL};

/// A copy of Kcord that lies somewhere else, on the desktop for one, stays as old as the day it was made, while
/// the suite renews itself and its engine. So such a copy only starts the Kcord of the suite.
fn hands_over(arguments: &[&str]) -> bool {
    let (Ok(own), installed) = (std::env::current_exe(), kit::settings::folder().join("kcord.exe")) else { return false };
    !cfg!(feature = "rehearse") && is_another(&own, &installed) && std::process::Command::new(installed).args(arguments).spawn().is_ok()
}

/// Whether both are there and are not the same file.
fn is_another(own: &Path, installed: &Path) -> bool {
    matches!((own.canonicalize(), installed.canonicalize()), (Ok(own), Ok(installed)) if own != installed)
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let ["--shot", layout, w, h, out] = arguments[..] {
        return view::shot(layout, w, h, out);
    }
    if hands_over(&arguments) {
        return;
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
        kit::window::hand(window, &files.join("\n"));
        return;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_copy_elsewhere_hands_over() {
        let own = std::env::current_exe().unwrap();
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        assert!(is_another(&own, &system) && !is_another(&own, &own) && !is_another(&own, Path::new(r"C:\no such folder\kcord.exe")));
        // The same file under another spelling is still the same.
        assert!(!is_another(&own, &own.parent().unwrap().join(".").join(own.file_name().unwrap())));
    }
}
