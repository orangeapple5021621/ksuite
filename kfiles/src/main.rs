#![windows_subsystem = "windows"]

mod alone;
mod archive;
mod ask;
mod attach;
mod bin;
mod board;
mod chooser;
mod desk;
mod entries;
mod folder;
mod ground;
mod history;
mod host;
mod icons;
mod kinds;
mod native;
mod phone;
mod openers;
mod places;
mod plan;
mod progress;
mod reception;
mod screens;
mod seats;
mod shell;
mod unpack;
mod view;
mod work;

use ask::Ask;
use kit::{Event, Win};
use kpick::place::Place;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use view::{Files, Taste};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The size of the window in which files are chosen for another program.
const PICKER: (i32, i32) = (940, 600);

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--shot", path, layout, out] => view::shot(&folder_named(path), layout, out),
        ["--select", path] => {
            let path = PathBuf::from(path);
            run(path.parent().unwrap_or(&path).into(), Some(path.clone()));
        }
        ["--pick"] => pick(),
        ["--desk", x, y] => {
            start();
            desk::open(POINT { x: x.parse().unwrap_or_default(), y: y.parse().unwrap_or_default() });
        }
        ["--desktop"] => {
            start();
            board::run();
        }
        ["--alone"] => {
            start();
            alone::make_room();
        }
        // The watcher of the suite starts it where Explorer is the desktop.
        ["--alone", ..] => {
            start();
            alone::bring_out_the_taskbar();
        }
        ["--learn-desktop"] => {
            start();
            board::learn();
        }
        ["--progress-shot", out] => progress::shot(out),
        ["--desk-shot", out] => {
            start();
            desk::shot(out);
        }
        ["--with", file] if shell::is_folder(file.as_ref()) != Some(true) => {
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
        ["--attach", image] => {
            start();
            if let Some(drive) = attach::show(image.as_ref()) {
                show(drive, None);
            }
        }
        [attach::SWITCH, image] => std::process::exit(attach::attach_now(image.as_ref())),
        ["--phone"] => {
            start();
            phone::look();
            show(phone::names().into_iter().next().map_or_else(view::first_folder, |(_, path)| path), None);
        }
        // Windows adds a word of its own.
        ["--host", ..] => host(),
        // Some programs name a folder without its kind, and then it is as unknown to Windows as a file that nobody opens.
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

/// Windows passes a drive as `"C:\"`, whose last quote mark counts as part of the name.
fn folder_named(text: &str) -> PathBuf {
    let text = text.trim_matches('"');
    if text.ends_with(':') { format!("{text}\\").into() } else { view::tidy(text.as_ref()) }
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
    let drops = shell::SharedDrops::default();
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

/// Whatever may hold the window up, whoever asked for it gets Windows' own once this one has ended.
fn come_up_or_leave() -> Arc<AtomicBool> {
    const PATIENCE: Duration = Duration::from_secs(6);
    let has_come_up = Arc::new(AtomicBool::new(false));
    let has = has_come_up.clone();
    std::thread::spawn(move || {
        std::thread::sleep(PATIENCE);
        if !has.load(Relaxed) {
            let _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
        }
    });
    has_come_up
}

/// Windows starts this for a program that wants a folder window.
fn host() {
    start();
    let Some(wanted) = host::wait() else { return };
    match wanted.place {
        Place::Folder(path) | Place::File(path) if wanted.is_pointed_out && path.parent().is_some() => {
            show_at(path.parent().unwrap_or(&path).into(), Some(path.clone()), Some(wanted.folder));
        }
        Place::Folder(folder) => show_at(folder, None, Some(wanted.folder)),
        place => show_place(place),
    }
}

fn show_place(place: Place) {
    match place {
        Place::Folder(folder) => show(folder, None),
        Place::File(file) if archive::opens(&file) => show(file, None),
        Place::File(file) => {
            shell::open(Win { hwnd: Default::default() }, &file);
            shell::finish_opening();
        }
        Place::Start => show(view::first_folder(), None),
        Place::Bin => show(folder_named("shell:RecycleBinFolder"), None),
        Place::Panel(_) | Place::Other => {}
    }
}

fn start() -> kit::settings::Settings {
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load()
}

fn run(folder: PathBuf, select: Option<PathBuf>) {
    start();
    show(folder, select);
}

fn show(folder: PathBuf, select: Option<PathBuf>) {
    show_at(folder, select, None);
}

/// `address` is how another program has written the folder, if it waits for the window.
fn show_at(folder: PathBuf, select: Option<PathBuf>, address: Option<shell::Entry>) {
    let taste = Taste::load();
    let (w, h) = taste.size;
    let drops = shell::SharedDrops::default();
    let files = Files::new(taste, drops.clone(), folder, select).awaited(address);
    let Ok(win) = Win::framed("Files", w, h, Box::new(files)) else { return };
    win.tell(Event::User(view::START, 0, 0));
    shell::accept_drops(win, drops);
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
    shell::finish_opening();
}
