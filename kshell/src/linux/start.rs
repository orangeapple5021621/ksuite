//! What Start has to do with a Linux desktop.

use crate::apps;
use kit::bus::Bus;
use kit::looks::is_desktop;
use kit::window::{place_on, pointer};
use kit::{hypr, Rect, Win};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::WindowsAndMessaging::WM_COPYDATA;

/// Opens something from the library.
pub fn open(win: Win, path: &str, _: &str) {
    apps::open(win, path);
}

/// Opens a file or an address.
pub fn follow(address: &str) {
    kit::open(address);
}

/// Other starts of this program hand over what they were started for.
pub fn hears(win: Win, message: u32, _: usize, _: isize) {
    match message {
        WM_COPYDATA => {
            while let Some(word) = win.handed() {
                match &*word {
                    "toggle" => win.post(crate::TAPPED, 0, 0),
                    "quit" => win.post(crate::QUIT, 0, 0),
                    "background" => {
                        crate::ground::follow();
                        crate::bar::look_again();
                    }
                    word => crate::keys::ALL.into_iter().for_each(|key| match word.strip_prefix(crate::keys::word(key)) {
                        Some(" on") => crate::keys::switch(win, key, true),
                        Some(" off") => crate::keys::switch(win, key, false),
                        _ => {}
                    }),
                }
            }
        }
        crate::QUIT => {
            crate::keys::ALL.into_iter().for_each(crate::keys::leave);
            kit::window::quit();
        }
        _ => {}
    }
}

/// On the screen where Start opens. Displays with Wayland only tell where the mouse is while it is over this program.
pub fn place() -> POINT {
    let by_plasma = || Some(Bus::session().ok()?.ask("org.kde.KWin", "/KWin", "org.kde.KWin", "activeOutputName", &[]).ok()?.first()?.text());
    let name = if hypr::is_here() { hypr::screen() } else { is_desktop("KDE").then(by_plasma).flatten() };
    name.and_then(|name| place_on(&name)).unwrap_or_else(pointer)
}

/// True if an app can be seen. Nobody tells where its windows are, and where nothing is told at all there may be one.
pub fn covers_a_window(_: Rect, _: f32) -> bool {
    let all = kit::tasks::all();
    all.is_empty() || all.iter().any(|task| !task.is_hidden)
}
