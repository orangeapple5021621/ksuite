//! Scan: pages from a scanner into a PDF or pictures.
#![windows_subsystem = "windows"]

mod frame;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod pdf;
mod picture;
mod scanner;
mod view;
mod worker;

use kit::{Event, Win};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite scan window");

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
    #[cfg(windows)]
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    let Ok(win) = Win::framed("Scan", 940, 700, Box::new(view::Desk::new())) else { return };
    win.sign(OWN);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
