//! Font: shows what the letters of a font file look like, and installs it. `kfont FILE`
#![windows_subsystem = "windows"]

mod view;

use kit::{Event, Win};
use std::path::PathBuf;
use view::View;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--shot", file, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(PathBuf::from(file), number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        }
        [file] => {
            let view = View::new(PathBuf::from(file));
            let title = view.title();
            let Ok(win) = Win::framed(&title, 780, 660, Box::new(view)) else { return };
            win.tell(Event::User(view::START, 0, 0));
            win.lively(kit::act::HOME);
            win.show(SW_SHOWNORMAL);
            win.focus();
            kit::window::run();
        }
        _ => {}
    }
}
