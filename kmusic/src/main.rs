#![windows_subsystem = "windows"]
//! Our own look for Spotify: colours, pictures, GIFs and films behind it, glass, letters and motion. It dresses the
//! Spotify that is installed; songs, signing in and the adverts of free accounts stay Spotify's. Once Spotify is dressed
//! the two are one: Kify opens the music, and `--looks` the window for its looks.

mod dress;
mod look;
mod plugins;
mod preview;
mod relight;
mod spa;
mod spotify;
mod view;
mod weave;
mod work;

use kit::Win;
use windows::core::{w, HSTRING};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "Kify";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--play"] => play(),
        ["--looks"] => run(),
        // A new version of the suite may make something else of the same look.
        ["--refresh"] => {
            kit::settings::Settings::load();
            work::refresh(&look::load());
        }
        // Gets plugins, for the next time that Spotify starts.
        ["--plugins"] => {
            kit::settings::Settings::load();
            let _ = plugins::Plugins::here().fetch();
            work::refresh(&look::load());
        }
        // For taking the suite off a PC.
        ["--undress"] => _ = weave::Place::here().take_out(),
        ["--shot", page, path, look] => view::shot(page, path, look),
        #[cfg(feature = "rehearse")]
        ["--relight", from, to] => _ = std::fs::read_to_string(from).and_then(|css| std::fs::write(to, relight::relight(&css))),
        #[cfg(feature = "rehearse")]
        ["--dress", look, folder] => {
            let folder = std::path::Path::new(folder);
            let _ = std::fs::write(folder.join("page.js"), include_str!("inside/page.js"));
            let look = look::READY.iter().find(|(name, _)| *name == look).map_or_else(|| look::Look::read(&std::fs::read_to_string(look).unwrap_or_default()), |(_, changes)| look::Look::of(changes));
            let _ = dress::put(&look, folder);
        }
        [switch, ..] if switch.starts_with("--") => {}
        [] if weave::Place::here().is_wanted() && spotify::program().exists() => play(),
        _ => run(),
    }
}

fn play() {
    kit::settings::Settings::load();
    let _ = work::open(&look::load());
}

fn run() {
    kit::window::init();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    unsafe {
        if let Ok(open) = FindWindowW(w!("ksuite"), &HSTRING::from(TITLE)) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    kit::settings::Settings::load();
    let Ok(win) = Win::framed(TITLE, view::WIDTH, view::HEIGHT, Box::new(view::Window::new(look::load()))) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    view::begin(win);
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
