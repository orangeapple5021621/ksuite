#![windows_subsystem = "windows"]

mod archive;
mod ask;
mod chooser;
mod deeds;
mod folder;
mod history;
mod icons;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
mod places;
mod plan;
mod progress;
mod unpack;
mod view;
mod work;

use ask::Ask;
use deeds::{finish_opening, SharedDrops};
use kit::{Event, Win};
use kpick::place::Place;
use native::names::folder_named;
use native::{bin, give_up, shell, start};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use view::{Files, Taste};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The size of the window in which files are chosen for another program.
const PICKER: (i32, i32) = (940, 600);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if native::takes(&arguments) {
        return;
    }
    match arguments[..] {
        ["--shot", path, layout, out] => view::shot(&folder_named(path), layout, out),
        ["--select", path] => {
            let path = PathBuf::from(path);
            run(path.parent().unwrap_or(&path).into(), Some(path.clone()));
        }
        ["--pick"] => pick(),
        ["--progress-shot", out] => progress::shot(out),
        ["--with", file] if deeds::is_folder(file.as_ref()) != Some(true) => {
            start();
            chooser::show(std::path::absolute(file).unwrap_or(file.into()));
        }
        ["--with-shot", file, out] => {
            start();
            chooser::shot(file, out);
        }
        ["--for", kind] => {
            start();
            chooser::show_for_kind(kind.to_string());
        }
        // Other programs pass such an address on as they got it.
        ["--link", address, ..] => {
            start();
            if let Some(address) = kit::address::Address::read(address) {
                chooser::show_address(address);
            }
        }
        // Some programs name a folder without its kind, and then it is as unknown to the system as a file that nobody opens.
        ["--with", path] | [path] => {
            let place = folder_named(path);
            start();
            // Whoever asks for one of the others wants to look inside.
            let is_file = place.is_file() && !archive::knows(&place);
            show_place(if is_file { Place::File(place) } else { Place::Folder(place) });
        }
        _ => run(view::first_folder(), None),
    }
}

/// Lets the user choose files for another program, which reads the answer when this one ends.
fn pick() {
    let has_come_up = come_up_or_leave();
    ask::keep_line();
    let settings = start();
    let mut request = String::new();
    let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut request);
    let ask = Ask::parse(&request);
    if settings.text("replace explorer") == "no" && !ask.ours {
        return;
    }
    let (w, h) = PICKER;
    let taste = Taste { size: PICKER, ..Taste::load() };
    let (title, place) = (ask.title.clone(), ask.place(w, h));
    ask.watch();
    let drops = SharedDrops::default();
    let files = Files::new(taste, drops.clone(), ask.start(), None).asked(ask);
    let Ok(win) = Win::framed(&title, w, h, Box::new(files)) else { return };
    if let Some([x, y, w, h]) = place {
        win.place(x, y, w, h);
    }
    win.tell(Event::User(view::START, 0, 0));
    shell::accept_drops(win, drops);
    win.show(SW_SHOWNORMAL);
    has_come_up.store(true, Relaxed);
    win.focus();
    kit::window::run();
}

/// Whatever may hold the window up, whoever asked for it gets that of the system once this one has ended.
fn come_up_or_leave() -> Arc<AtomicBool> {
    const PATIENCE: Duration = Duration::from_secs(6);
    let has_come_up = Arc::new(AtomicBool::new(false));
    let has = has_come_up.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        if !has.load(Relaxed) {
            give_up();
        }
    });
    has_come_up
}

pub fn show_place(place: Place) {
    match place {
        Place::Folder(folder) => show(folder, None),
        Place::File(file) if archive::opens(&file) => show(file, None),
        Place::File(file) => {
            shell::open(Win { hwnd: Default::default() }, &file);
            finish_opening();
        }
        Place::Start => show(view::first_folder(), None),
        Place::Bin => show(bin::PLACE.into(), None),
        Place::Panel(_) | Place::Other => {}
    }
}

fn run(folder: PathBuf, select: Option<PathBuf>) {
    start();
    show(folder, select);
}

pub fn show(folder: PathBuf, select: Option<PathBuf>) {
    show_at(folder, select, None);
}

/// `address` is how another program has written the folder, if it waits for the window.
pub fn show_at(folder: PathBuf, select: Option<PathBuf>, address: Option<shell::Address>) {
    let taste = Taste::load();
    let (w, h) = taste.size;
    let drops = SharedDrops::default();
    let files = Files::new(taste, drops.clone(), folder, select).awaited(address);
    let Ok(win) = Win::framed("Files", w, h, Box::new(files)) else { return };
    win.tell(Event::User(view::START, 0, 0));
    shell::accept_drops(win, drops);
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
    finish_opening();
}
