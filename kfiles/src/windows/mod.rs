//! What only Windows does, and how.

pub mod alone;
pub mod asker;
pub mod attach;
pub mod bin;
pub mod board;
pub mod carry;
pub mod desk;
pub mod engine;
pub mod entries;
pub mod ground;
pub mod host;
pub mod kinds;
pub mod library;
pub mod listing;
pub mod looks;
pub mod names;
pub mod openers;
pub mod phone;
pub mod reception;
pub mod record;
pub mod screens;
pub mod seats;
pub mod shell;
pub mod watch;

use crate::view::first_folder;
use crate::{show, show_at, show_place};
use kit::settings::Settings;
use kpick::place::Place;
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

/// Who it is that allows and forbids.
pub const SYSTEM: &str = "Windows";
/// "A.txt" and "a.txt" are the same file.
pub const IGNORES_CASE: bool = true;

pub fn start() -> Settings {
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    Settings::load()
}

/// Ends the program without waiting for anything.
pub fn give_up() {
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
}

/// Does what is only asked for in Windows. Returns false if it is none of that.
pub fn takes(arguments: &[&str]) -> bool {
    match arguments[..] {
        ["--desk", x, y] => {
            start();
            desk::open(POINT { x: x.parse().unwrap_or_default(), y: y.parse().unwrap_or_default() });
        }
        ["--desktop"] => {
            start();
            board::run();
        }
        ["--alone"] => {
            start();
            alone::make_room();
        }
        // The watcher of the suite starts it where Explorer is the desktop.
        ["--alone", ..] => {
            start();
            alone::bring_out_the_taskbar();
        }
        ["--learn-desktop"] => {
            start();
            board::learn();
        }
        ["--desk-shot", out] => {
            start();
            desk::shot(out);
        }
        ["--attach", image] => {
            start();
            if let Some(drive) = attach::show(image.as_ref()) {
                show(drive, None);
            }
        }
        [attach::SWITCH, image] => std::process::exit(attach::attach_now(image.as_ref())),
        ["--phone"] => {
            start();
            phone::look();
            show(phone::names().into_iter().next().map_or_else(first_folder, |(_, path)| path), None);
        }
        // Windows adds a word of its own.
        ["--host", ..] => host(),
        _ => return false,
    }
    true
}

/// Windows starts this for a program that wants a folder window.
fn host() {
    start();
    let Some(wanted) = host::wait() else { return };
    match wanted.place {
        Place::Folder(path) | Place::File(path) if wanted.is_pointed_out && path.parent().is_some() => {
            show_at(path.parent().unwrap_or(&path).into(), Some(path.clone()), Some(wanted.folder));
        }
        Place::Folder(folder) => show_at(folder, None, Some(wanted.folder)),
        place => show_place(place),
    }
}
