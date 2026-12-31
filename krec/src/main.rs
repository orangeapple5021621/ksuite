//! Recorder: keeps what the microphone hears or the computer plays. `krec`
#![windows_subsystem = "windows"]

mod record;
mod shelf;
mod view;

use kit::{Event, Win};
use view::View;
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite recorder window");

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if let ["--shot", kind, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let number = |text: &str| text.parse().unwrap_or(1);
        let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        return;
    }
    if kit::window::hand_over(OWN, "") {
        return;
    }
    let Ok(win) = Win::framed("Recorder", 440, 660, Box::new(View::new())) else { return };
    win.sign(OWN);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
