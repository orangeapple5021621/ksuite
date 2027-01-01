//! Get: finds programs, installs them and keeps them new. `kget [updates | installed | PROGRAM | LINK TO THE STORE]`
#![windows_subsystem = "windows"]

mod catalogue;
mod jobs;
mod keeps;
mod known;
mod names;
mod offer;
mod portable;
mod store;
mod there;
mod version;
mod view;
mod work;
mod yaml;

use kit::{Dialog, Event, Win};
use std::path::Path;
use view::View;
use windows::core::w;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Marks the window, so that it is there only once.
const WINDOW: windows::core::PCWSTR = w!("ksuite get window");

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    kit::window::init();
    kit::settings::Settings::load();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--shot", index, page, words, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(Path::new(index), page, words, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        }
        ["--remove", id] => take_away(id),
        ["--remove", id, "--quietly"] => std::process::exit(portable::remove(id).is_err() as i32),
        [] => show(""),
        [page] => show(page),
        _ => {}
    }
}

/// What the list of installed programs asks for.
fn take_away(id: &str) {
    let Some(name) = portable::name(id) else { return };
    let asked = Dialog::new(format!("Remove {name}?"), portable::GOES).buttons(&["Remove", "Cancel"]).warns();
    if asked.ask(None).button == 0 {
        if let Err(error) = portable::remove(id) {
            Dialog::say(format!("{name} is still there"), error.to_string());
        }
    }
}

fn show(page: &str) {
    if kit::window::hand_over(WINDOW, page) {
        return;
    }
    let Ok(win) = Win::framed("Get", 980, 700, Box::new(View::new(store::read(page)))) else { return };
    win.sign(WINDOW);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
