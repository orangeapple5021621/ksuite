//! What Start has to do with Windows: the keys that lead here, and what else its window is told.

use crate::flyout::{open_in_the_middle, Kind};
use crate::{apps, keys, spawn};
use kit::window::pointer;
use kit::{Rect, Win};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Opens something from the library.
pub fn open(_: Win, path: &str, verb: &str) {
    spawn(&["--open", path, verb]);
}

/// On the screen where Start opens.
pub fn place() -> POINT {
    pointer()
}

/// Opens a file or an address.
pub fn follow(address: &str) {
    spawn(&["--run", address]);
}

/// Messages for the whole suite come to the window of Start, as it is always there.
pub fn hears(win: Win, message: u32, what: usize, more: isize) {
    match message {
        keys::OVERVIEW => crate::overview::key(what.checked_sub(1).and_then(|turn| keys::Turn::ALL.get(turn).copied())),
        keys::TASKS => spawn(&["--open", apps::TASK_MANAGER, "open"]),
        keys::SETTINGS => spawn(&["--open", "ms-settings:", "open"]),
        keys::COMMAND => spawn(&["--command"]),
        keys::INSERT => spawn(&["--insert", if what == 0 { "emoji" } else { "clips" }]),
        keys::SCREENS => open_in_the_middle(Kind::Screens),
        keys::NOTICES => crate::notices::toggle(pointer()),
        keys::SNIP => apps::snip(what),
        keys::DESKTOP => crate::snap::show_desktop(),
        keys::SPACE => crate::spaces::Step::ALL.get(what).copied().into_iter().for_each(crate::spaces::step),
        keys::MOVE => {
            if let Some(way) = crate::snap::Way::ALL.get(what) {
                crate::snap::go(*way, more != 0);
            }
        }
        keys::WITH => match VIRTUAL_KEY(what as u16) {
            VK_S | VK_Q => win.post(crate::TAPPED, 0, 0),
            VK_X => spawn(&["--links"]),
            VK_U => spawn(&["--open", "ms-settings:easeofaccess", "open"]),
            VK_PAUSE => spawn(&["--open", "ms-settings:about", "open"]),
            VK_B => open_in_the_middle(Kind::Tray),
            VK_F4 => open_in_the_middle(Kind::Power),
            VK_H => spawn(&["--dictate"]),
            VK_G => spawn(&["--game"]),
            VK_HELP => _ = kit::sibling(apps::HELP).map(|help| apps::execute(&help, "open")),
            VK_HOME => crate::snap::only_the_front(),
            VK_Z => open_in_the_middle(Kind::Layouts),
            VK_SPACE => crate::quick::next_language(),
            number => crate::quick::program((number.0 - VK_1.0) as usize),
        },
        keys::FILES => spawn(&["--open", "Microsoft.Windows.Explorer", "open"]),
        crate::QUIT => {
            crate::taskbar::show();
            crate::spaces::free();
            kit::window::quit();
        }
        _ if message == crate::window_news() => {
            let window = HWND(more as *mut _);
            if what == HSHELL_WINDOWCREATED as usize && crate::adopt::is_explorer(window) {
                crate::adopt::appeared(window);
            }
            if what == HSHELL_WINDOWCREATED as usize {
                crate::spaces::appeared(window);
            }
            if what == HSHELL_APPCOMMAND as usize && crate::host::is_on() {
                crate::media_key(window.0 as usize >> 16 & 0xFFF);
            }
        }
        _ if message == crate::desk::message() => crate::desk::open(more),
        _ => {}
    }
}

/// True if any part of `area` lies over an app rather than the bare desktop.
pub fn covers_a_window(area: Rect, scale: f32) -> bool {
    let (x, y) = area.centre();
    let points = [(x, y), (area.x, area.y), (area.right(), area.y), (area.x, area.bottom()), (area.right(), area.bottom())];
    points.iter().any(|(x, y)| {
        let under = unsafe { GetAncestor(WindowFromPoint(POINT { x: (*x * scale) as i32, y: (*y * scale) as i32 }), GA_ROOT) };
        !kit::sight::is_desktop_part(under)
    })
}
