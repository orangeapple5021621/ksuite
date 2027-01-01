//! Settings, the Control Panel and the properties of files: programs that share their pages.

mod admin;
mod audio;
mod dates;
mod glyph;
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

/// Which of the programs this is.
#[derive(Clone, Copy, PartialEq)]
pub enum Program {
    Settings,
    Panel,
    File,
}

impl Program {
    fn title(self) -> PCWSTR {
        match self {
            Self::Settings => w!("Settings"),
            Self::Panel => w!("Control Panel"),
            Self::File => w!("Properties"),
        }
    }

    fn start(self) -> Page {
        match self {
            Self::Settings => Page::Display,
            Self::Panel => Page::Panel,
            Self::File => Page::File,
        }
    }

    fn size(self) -> (i32, i32) {
        match self {
            Self::Settings => (view::WIDTH, view::HEIGHT),
            Self::Panel => view::PANEL,
            Self::File => view::FILE,
        }
    }
}

pub fn main(program: Program) {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    pages::belong_to(program);
    match arguments[..] {
        ["--shot", what, path] => view::shot(what, path),
        [admin::SWITCH, ref change @ ..] => {
            worker::prepare();
            admin::run_and_leave(change);
        }
        ["--file", "--shot", what, path] => {
            pages::belong_to(Program::File);
            view::shot(what, path);
        }
        ["--file", ref files @ ..] => {
            pages::belong_to(Program::File);
            pages::file::choose(files);
            run(Program::File, None, None, false);
        }
        // A notice can only lead to an address, and a phone has none that Files would be asked for.
        ["ksuite:phone"] => _ = kit::sibling("kfiles.exe").map(|files| std::process::Command::new(files).arg("--phone").spawn()),
        ["registry", file] => {
            pages::tools::registry::take_in(file);
            run(program, Some(Page::Registry), None, false);
        }
        ["certificates", file] => {
            pages::tools::certificates::look_at(file);
            run(program, Some(Page::Certificates), None, false);
        }
        ["saver", file] => {
            pages::saver::choose(Some(file.as_ref()));
            run(program, Some(Page::Look), None, false);
        }
        ["themes", file] => {
            pages::tools::themes::look_at(file);
            run(program, Some(Page::Themes), None, false);
        }
        ["row", title] => {
            let at = kit::pages::ROWS.iter().position(|(row, ..)| *row == title);
            let (row, page) = at.map_or(("", None), |at| (kit::pages::ROWS[at].0, Page::named(kit::pages::ROWS[at].2)));
            worker::seek(row);
            run(program, page, at, true);
        }
        ["check", file] => run(program, Some(pages::guard::check(file)), None, false),
        ["shares", folder] => {
            pages::tools::shares::choose(folder);
            run(program, Some(Page::Shares), None, false);
        }
        [page, ..] => match pages::panel::named(page).filter(|_| program == Program::Panel) {
            Some((item, page, row)) => {
                worker::seek(row);
                run(program, Some(page), Some(item), true);
            }
            None => run(program, Page::named(page), None, true),
        },
        [] => run(program, None, None, true),
    }
}

/// Goes on in the window that is there already, if it may.
fn run(program: Program, page: Option<Page>, item: Option<usize>, may_share: bool) {
    kit::window::init();
    unsafe {
        if let Some(open) = FindWindowW(w!("ksuite"), program.title()).ok().filter(|_| may_share) {
            if IsIconic(open).as_bool() {
                let _ = ShowWindow(open, SW_RESTORE);
            }
            if let Some(page) = page {
                let _ = PostMessageW(Some(open), worker::GO, WPARAM(page as usize), LPARAM(item.map_or(0, |item| item as isize + 1)));
            }
            let _ = SetForegroundWindow(open);
            return;
        }
    }
    kit::settings::Settings::load();
    let (page, (w, h)) = (page.unwrap_or(program.start()), program.size());
    let title = unsafe { program.title().to_string() }.unwrap_or_default();
    let Ok(win) = Win::framed(&title, w, h, Box::new(View::new(page))) else { return };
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
