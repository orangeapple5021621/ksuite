#![windows_subsystem = "windows"]

mod actions;
mod details;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod process;
mod sample;
mod view;

use kit::Win;
use view::{Page, Tasks};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tests share one process, so the ones that measure or cause load take turns.
#[cfg(test)]
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite task window");

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        #[cfg(windows)]
        ["--startup", list, on, name] => native::startup::set_for_everyone(list, on == "1", name),
        ["--end", ref ids @ ..] => ids.iter().filter_map(|id| id.parse().ok()).for_each(|id| _ = actions::end(id)),
        ["--change", ref what @ ..] => process::change_as_admin(what),
        ["--shot", page, path] => view::shot(Page::named(page), path),
        // Windows starts it in place of its own Task Manager, whose command line follows.
        ["--instead", ..] => run(""),
        [page] => run(page),
        _ => run(""),
    }
}

fn run(page: &str) {
    kit::window::init();
    if kit::window::hand_over(OWN, page) {
        return;
    }
    kit::settings::Settings::load();
    let Ok(win) = Win::framed("Task Manager", view::WIDTH, view::HEIGHT, Box::new(Tasks::new(Page::named(page)))) else { return };
    win.sign(OWN);
    win.lively(kit::act::CPU);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.timer(view::TICK, 300, 0);
    kit::window::run();
}
