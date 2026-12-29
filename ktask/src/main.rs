#![windows_subsystem = "windows"]

mod actions;
mod details;
mod process;
mod sample;
mod startup;
mod view;

use kit::Win;
use view::{Page, Tasks};
use windows::core::w;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Tests share one process, so the ones that measure or cause load take turns.
#[cfg(test)]
static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

const TITLE: &str = "Task Manager";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--startup", list, on, name] => startup::set_for_everyone(list, on == "1", name),
        ["--end", ref ids @ ..] => ids.iter().filter_map(|id| id.parse().ok()).for_each(|id| _ = actions::end(id)),
        ["--change", ref what @ ..] => process::change_as_admin(what),
        ["--shot", page, path] => view::shot(Page::named(page), path),
        // Windows starts it in place of its own Task Manager, whose command line follows.
        ["--instead", ..] => run(Page::Overview),
        [page] => run(Page::named(page)),
        _ => run(Page::Overview),
    }
}

fn run(page: Page) {
    kit::window::init();
    unsafe {
        if let Ok(open) = FindWindowW(w!("ksuite"), w!("Task Manager")) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    kit::settings::Settings::load();
    let Ok(win) = Win::framed(TITLE, view::WIDTH, view::HEIGHT, Box::new(Tasks::new(page))) else { return };
    win.lively(kit::act::CPU);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.timer(view::TICK, 300, 0);
    kit::window::run();
}
