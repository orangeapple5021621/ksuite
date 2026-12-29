#![windows_subsystem = "windows"]
//! Spotify's web player in a window of the suite's. Songs, adverts and signing in stay Spotify's
//! own; this adds the look, the window, and a deep rest while it is minimised.

mod look;
mod page;
mod view;

use kit::Win;
use std::path::PathBuf;
use view::Player;
use windows::core::w;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::*;

const HOME: &str = "https://open.spotify.com/";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    kit::window::init();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    match arguments[..] {
        ["--shot", address, path] => shot(address, path, std::env::temp_dir().join("ksuite-shot")),
        ["--shot", address, path, "--signed-in"] => shot(address, path, kit::settings::folder().join("spotify")),
        _ => run(),
    }
}

fn run() {
    unsafe {
        if let Ok(open) = FindWindowW(w!("ksuite"), w!("Spotify")) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    let player = Player::new(HOME, kit::settings::folder().join("spotify"));
    let Ok(win) = Win::framed("Spotify", 1240, 800, Box::new(player)) else { return };
    win.tell(kit::Event::User(view::OPEN, 0, 0));
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

/// Saves a picture of a page without showing a window. Without `--signed-in` it has a profile of its own.
fn shot(address: &str, path: &str, folder: PathBuf) {
    let player = Player::new(address, folder).saving_to(path);
    let Ok(win) = Win::framed("Spotify picture", 1240, 800, Box::new(player)) else { return };
    win.tell(kit::Event::User(view::OPEN, 0, 0));
    kit::window::run();
}
