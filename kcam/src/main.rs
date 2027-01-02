//! Camera: photos and films. `kcam`, and for checks `kcam --from FILM`, which looks at a film instead.
#![windows_subsystem = "windows"]

mod eye;
mod film;
mod frame;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod view;

use kit::{Event, Win};
use view::View;
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite camera window");

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    let mut instead = None;
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--shot", kind, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
            return;
        }
        ["--from", film] => instead = Some(film.into()),
        _ => {}
    }
    if kit::window::hand_over(OWN, "") {
        return;
    }
    let Ok(win) = Win::framed("Camera", 900, 680, Box::new(View::new(instead))) else { return };
    win.sign(OWN);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
