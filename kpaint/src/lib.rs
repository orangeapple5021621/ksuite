//! Paint. Photos reads its pictures with the same code.

mod adjust;
mod area;
mod blend;
mod blur;
mod editor;
mod effect;
mod effects;
pub mod files;
mod flood;
mod gradient;
mod icons;
mod letters;
mod mask;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
mod ora;
mod panel;
mod path;
mod pdn;
mod picture;
mod plane;
mod psd;
mod sets;
mod shapes;
mod side;
mod sizes;
mod stage;
mod stroke;
mod ui;
mod view;
mod work;

use kit::{Event, Win};
use sets::Taste;
use view::Paint;
use windows::core::{w, PCWSTR};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite paint");

pub fn run() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let ["--shot", path, layout, out] = arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        return view::shot(path, layout, out);
    }
    let paths: Vec<String> = arguments.iter().filter_map(|path| std::path::absolute(path).ok()).map(|path| path.to_string_lossy().into_owned()).collect();
    // Every picture gets a tab in the same window.
    if kit::window::hand_over(OWN, &paths.join("\n")) {
        return;
    }
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    kit::crash::recover(&[]);
    let taste = Taste::load();
    let (w, h) = taste.size;
    let mut paint = Paint::new(taste);
    paint.fetch_kept();
    let Ok(win) = Win::framed("Paint", w, h, Box::new(paint)) else { return };
    win.sign(OWN);
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(Event::User(view::START, 0, 0));
    if !paths.is_empty() {
        kit::window::hand(win.hwnd, &paths.join("\n"));
    }
    kit::window::run();
}
