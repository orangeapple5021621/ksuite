//! Programs that run in the background: their icons, which drop down from the bar, and what they have to say.
//! The guardian writes both down while Explorer is away.

use crate::host::slate::{self, Line};
pub use crate::host::slate::Icon;
use crate::notices;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::{NIN_BALLOONUSERCLICK, NIN_SELECT};
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Click {
    Left,
    Double,
    Right,
}

static COUNT: AtomicUsize = AtomicUsize::new(0);

/// How many icons there are to show.
pub fn count() -> usize {
    COUNT.load(Relaxed)
}

pub fn icons() -> Vec<Icon> {
    shown(slate::read().icons)
}

fn shown(icons: Vec<Icon>) -> Vec<Icon> {
    icons.into_iter().filter(|icon| !icon.is_hidden && icon.line.message != 0).collect()
}

/// Reads what the guardian wrote.
pub fn catch_up() {
    let slate = slate::read();
    COUNT.store(shown(slate.icons).len(), Relaxed);
    notices::said(slate.notes);
    crate::flyout::follow_tray();
}

/// What a program calls itself, or else what its file does.
pub fn name(icon: &Icon) -> String {
    let own = icon.tip.lines().map(str::trim).find(|line| !line.is_empty());
    own.map_or_else(|| program(icon.line.window).1, String::from)
}

/// The file that a window belongs to, and the name written inside.
pub fn program(window: isize) -> (String, String) {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(HWND(window as *mut _), Some(&mut process)) };
    let path = kit::program::path_of(process);
    let file = std::path::Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let name = kit::program::description(&path).filter(|name| !name.trim().is_empty()).unwrap_or(file);
    (path, name)
}

/// Does with an icon what a click on it did in the taskbar.
pub fn click(_: kit::Win, icon: &Icon, click: Click, at: POINT) {
    let line = icon.line;
    if is_shield(&program(line.window).0) {
        return crate::spawn(&["--run", "windowsdefender:"]);
    }
    let window = HWND(line.window as *mut _);
    let mut process = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        // Menus only close by themselves if their program may come to the front.
        let _ = AllowSetForegroundWindow(process);
    }
    events(line.version, click).iter().for_each(|event| tell(line, *event, at));
}

/// Everything behind the icon of Windows Security is a window that only opens with Explorer.
fn is_shield(program: &str) -> bool {
    program.to_lowercase().ends_with(r"\securityhealthsystray.exe")
}

fn events(version: u32, click: Click) -> &'static [u32] {
    match click {
        Click::Left if version >= 4 => &[WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        Click::Left => &[WM_MOUSEMOVE, WM_LBUTTONDOWN, WM_LBUTTONUP],
        Click::Double => &[WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        Click::Right if version >= 3 => &[WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        Click::Right => &[WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP],
    }
}

/// The click on what a program said.
pub fn answer(line: Line) {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    tell(line, NIN_BALLOONUSERCLICK, at);
}

fn tell(line: Line, event: u32, at: POINT) {
    let (w, l) = packed(line, event, at);
    let _ = unsafe { PostMessageW(Some(HWND(line.window as *mut _)), line.message, WPARAM(w), LPARAM(l)) };
}

/// Since version 4 programs hear where the click was. Before that there was only the number of the icon.
fn packed(line: Line, event: u32, at: POINT) -> (usize, isize) {
    if line.version >= 4 {
        ((at.x as u16 as u32 | (at.y as u16 as u32) << 16) as usize, (event & 0xFFFF | line.id << 16) as i32 as isize)
    } else {
        (line.id as usize, event as isize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_hear_clicks_in_their_own_version() {
        let line = |version| Line { window: 1, id: 7, message: WM_APP, version };
        let at = POINT { x: -10, y: 300 };
        assert_eq!(packed(line(0), WM_LBUTTONUP, at), (7, 0x202));
        assert_eq!(packed(line(4), WM_LBUTTONUP, at), (0x012C_FFF6, 0x0007_0202));
        assert!(events(4, Click::Left).contains(&NIN_SELECT) && !events(3, Click::Left).contains(&NIN_SELECT));
        assert!(events(3, Click::Right).contains(&WM_CONTEXTMENU) && !events(0, Click::Right).contains(&WM_CONTEXTMENU));
    }

    #[test]
    fn a_program_without_a_word_about_itself_still_has_a_name() {
        let icon = |tip: &str| Icon { tip: tip.into(), ..Default::default() };
        assert_eq!(name(&icon("\n  Steam \nOnline")), "Steam");
    }
}
