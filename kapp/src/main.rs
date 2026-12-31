//! App Installer: shows what an app package is and may do, and installs it. `kapp FILE`
#![windows_subsystem = "windows"]

mod install;
mod pack;
mod view;

use kit::{Event, Win};
use std::path::PathBuf;
use view::View;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    kit::window::init();
    kit::settings::Settings::load();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--shot", kind, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        }
        // For other programs of the suite: they show how it goes, and hear why it failed.
        ["--quietly", file] => {
            let (tell, news) = std::sync::mpsc::channel();
            install::start(PathBuf::from(file), move |one| _ = tell.send(one));
            let problem = news.iter().find_map(|one| match one {
                install::News::Going(_) => None,
                install::News::Done => Some(None),
                install::News::Failed(reason) => Some(Some(reason)),
            });
            if let Some(reason) = problem.flatten() {
                println!("{reason}");
                std::process::exit(1);
            }
        }
        [file] => {
            let Ok(win) = Win::small("App Installer", 460, 520, None, Box::new(View::new(PathBuf::from(file)))) else { return };
            win.tell(Event::User(view::START, 0, 0));
            win.lively(kit::act::HOME);
            win.show(SW_SHOWNORMAL);
            win.focus();
            kit::window::run();
        }
        _ => {}
    }
}
