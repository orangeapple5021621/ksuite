//! Player: plays films and music, one after the other as they lie in their folder, or all of the user's.
#![windows_subsystem = "windows"]

mod files;
mod look;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod news;
mod queue;
mod sound;
mod stops;
mod sun;
mod tags;
mod view;
mod words;

use kit::{Event, Win};
use view::{Player, Taste};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite player");

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    native::begin();
    if let ["--shot", path, state, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        return look::shot(path.as_ref(), state, out);
    }
    let paths: Vec<_> = words.iter().filter(|word| *word != "--add").filter_map(|word| files::linked(word)).collect();
    let adds = words.iter().any(|word| word == "--add").then(|| view::ADD.to_string());
    let text: Vec<String> = adds.into_iter().chain(paths.iter().map(|path| path.to_string_lossy().into_owned())).collect();
    // Two of them would talk at the same time.
    if kit::window::hand_over(OWN, &text.join("\n")) {
        return;
    }
    kit::settings::Settings::load();
    let taste = Taste::load();
    let (w, h) = taste.size;
    let Ok(win) = Win::framed("Player", w, h, Box::new(Player::new(taste, paths))) else { return };
    win.sign(OWN);
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(Event::User(view::START, 0, 0));
    kit::window::run();
}
