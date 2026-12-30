#![windows_subsystem = "windows"]

mod admin;
mod audio;
mod dates;
mod night;
mod pages;
mod picker;
mod radio;
mod policy;
mod regfile;
mod rows;
mod setup;
#[cfg(test)]
mod tried;
mod view;
mod wifi;
mod wmi;
mod worker;

use kit::Win;
use pages::Page;
use view::View;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "Settings";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--shot", what, path] => view::shot(what, path),
        [admin::SWITCH, ref change @ ..] => {
            worker::prepare();
            std::process::exit(!admin::run(change) as i32);
        }
        ["registry", file] => {
            pages::tools::registry::take_in(file);
            run(Some(Page::Registry), false);
        }
        [page, ..] => run(Page::named(page), true),
        [] => run(None, true),
    }
}

/// Goes on in the window that is there already, if it may.
fn run(page: Option<Page>, may_share: bool) {
    kit::window::init();
    unsafe {
        if let Some(open) = FindWindowW(w!("ksuite"), w!("Settings")).ok().filter(|_| may_share) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            if let Some(page) = page {
                let _ = PostMessageW(Some(open), worker::GO, WPARAM(page as usize), LPARAM(0));
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    kit::settings::Settings::load();
    let page = page.unwrap_or(Page::Display);
    let Ok(win) = Win::framed(TITLE, view::WIDTH, view::HEIGHT, Box::new(View::new(page))) else { return };
    worker::start(win.hwnd);
    worker::load(page);
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

/// Tells every open program that something it may have read before is different now.
pub fn announce(what: PCWSTR) {
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 200, None) };
}

/// Opens a program, a file or one of Windows' own pages.
pub fn open(target: &str, arguments: &str) {
    // The bar knows which of Windows' pages need help to come up.
    if let Some(bar) = kit::sibling("kshell.exe").filter(|_| target.starts_with("windows:")) {
        if std::process::Command::new(bar).args(["--open", target, "open"]).spawn().is_ok() {
            return;
        }
    }
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(target), &HSTRING::from(arguments), None, SW_SHOWNORMAL) };
}
