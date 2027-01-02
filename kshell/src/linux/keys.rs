//! The keys that the bar takes, in the way that each desktop has for that: Super by itself opens Start, and Print takes
//! a picture of the screen.

#[path = "cinnamon.rs"]
mod cinnamon;
#[path = "plasma.rs"]
mod plasma;

use crate::TAPPED;
use kit::looks::{has_own_menu, is_desktop};
pub use kit::tap::Key;
use kit::{hypr, keep, Win};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Once;
use windows::Win32::Foundation::HWND;

const FILE: &str = "bar";
pub const ALL: [Key; 2] = [Key::Super, Key::Print];

static LISTENS: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// Who tells of the keys.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Hyprland,
    Plasma,
    Cinnamon,
    /// X11 tells everybody of all keys, whatever the desktop.
    Display,
}

fn way() -> Option<Way> {
    if hypr::is_here() {
        Some(Way::Hyprland)
    } else if is_desktop("KDE") {
        Some(Way::Plasma)
    } else if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        Some(Way::Display)
    } else {
        is_desktop("X-Cinnamon").then_some(Way::Cinnamon)
    }
}

/// What the key is called in the file of the bar and on the command line.
pub fn word(key: Key) -> &'static str {
    match key {
        Key::Super => "super",
        Key::Print => "print",
    }
}

fn about(key: Key) -> &'static str {
    match key {
        Key::Super => "Open Start",
        Key::Print => "Take a picture of the screen",
    }
}

fn snipping_tool() -> Option<String> {
    kit::sibling("ksnip")
}

pub fn can_take(key: Key) -> bool {
    way().is_some() && (key == Key::Super || snipping_tool().is_some())
}

/// Desktops that have something of their own on these keys keep it until somebody wants it otherwise.
pub fn is_on(key: Key) -> bool {
    can_take(key) && keep::get(FILE, word(key)).map_or_else(|| !has_own_menu(), |said| said == "1")
}

pub fn remember(key: Key, on: bool) {
    keep::set(FILE, word(key), Some(if on { "1" } else { "0" }));
}

pub fn switch(win: Win, key: Key, on: bool) {
    remember(key, on);
    if on { take(win, key) } else { leave(key) }
}

/// Takes the keys that are wanted. Super opens `win`, which is Start.
pub fn follow(win: Win) {
    ALL.into_iter().filter(|key| is_on(*key)).for_each(|key| take(win, key));
}

fn listens(key: Key) -> &'static AtomicBool {
    &LISTENS[key as usize]
}

fn take(win: Win, key: Key) {
    listens(key).store(true, Relaxed);
    listen(win);
    std::thread::spawn(move || match way() {
        Some(Way::Hyprland) => bind(key),
        Some(Way::Plasma) => _ = plasma::take(key).map_err(|error| eprintln!("Plasma keeps the key for \"{}\": {error}", about(key))),
        Some(Way::Cinnamon) => bind_in_cinnamon(key),
        Some(Way::Display) if key == Key::Print => theirs(|one| one.stop),
        _ => {}
    });
}

/// Hears of the keys from now on.
fn listen(win: Win) {
    static ONCE: Once = Once::new();
    let window = win.hwnd.0 as isize;
    let pressed = move |key: Key| match key {
        _ if !listens(key).load(Relaxed) => {}
        Key::Super => Win { hwnd: HWND(window as *mut _) }.post(TAPPED, 0, 0),
        Key::Print => snip(),
    };
    ONCE.call_once(|| {
        std::thread::spawn(move || match way() {
            Some(Way::Hyprland) => hypr::follow(&["configreloaded"], || ALL.into_iter().filter(|key| listens(*key).load(Relaxed)).for_each(bind)),
            Some(Way::Plasma) => _ = plasma::follow(pressed).map_err(|error| eprintln!("Plasma tells of no keys: {error}")),
            Some(Way::Display) => _ = kit::tap::follow(pressed).map_err(|error| eprintln!("The display tells of no keys: {error}")),
            Some(Way::Cinnamon) | None => {}
        });
    });
}

fn snip() {
    let Some(tool) = snipping_tool() else { return };
    let _ = kit::begin(Command::new(tool).stdin(Stdio::null()).stdout(Stdio::null()));
}

/// Gives the key back.
pub fn leave(key: Key) {
    if !listens(key).swap(false, Relaxed) {
        return;
    }
    match way() {
        Some(Way::Hyprland) => {
            let (new, old) = match key {
                Key::Super => ("SUPER + SUPER_L", "SUPER,SUPER_L"),
                Key::Print => ("PRINT", ",PRINT"),
            };
            hypr::set_up(&format!(r#"hl.unbind("{new}")"#), &[("unbind", old)]);
        }
        Some(Way::Plasma) => _ = plasma::give_back(key),
        Some(Way::Cinnamon) => cinnamon::give_back(&title(key)),
        Some(Way::Display) | None => {}
    }
    if key == Key::Print && matches!(way(), Some(Way::Cinnamon | Way::Display)) {
        theirs(|one| one.again);
    }
}

/// What the key is called in the lists of a desktop.
fn title(key: Key) -> String {
    format!("K Suite: {}", about(key))
}

/// Cinnamon refuses a key that still does something else.
fn bind_in_cinnamon(key: Key) {
    match key {
        Key::Super => cinnamon::take(&title(key), &["Super_L", "Super_R"], &format!("{} --toggle", crate::entry::own().display())),
        Key::Print => {
            let Some(program) = snipping_tool() else { return };
            theirs(|one| one.stop);
            cinnamon::take(&title(key), &["Print"], &program);
        }
    }
}

fn bind(key: Key) {
    let about = title(key);
    match key {
        Key::Super if !hypr::has_bind(&["super_l", "super_r"], None, &about) => {
            let program = crate::entry::own().display().to_string();
            let new = format!(r#"hl.bind("SUPER + SUPER_L", hl.dsp.exec_cmd("{program} --toggle"), {{ release = true, description = "{about}" }})"#);
            hypr::set_up(&new, &[("bindrd", &format!("SUPER,SUPER_L,{about},exec,{program} --toggle")), ("bindr", &format!("SUPER,SUPER_L,exec,{program} --toggle"))]);
        }
        Key::Print if !hypr::has_bind(&["print"], Some("0"), &about) => {
            let Some(program) = snipping_tool() else { return };
            let new = format!(r#"hl.bind("PRINT", hl.dsp.exec_cmd("{program}"), {{ description = "{about}" }})"#);
            hypr::set_up(&new, &[("bindd", &format!(",PRINT,{about},exec,{program}")), ("bind", &format!(",PRINT,exec,{program}"))]);
        }
        _ => {}
    }
}

/// How a desktop on X11 stops doing something with Print, and does it again.
struct Theirs {
    desktop: &'static str,
    program: &'static str,
    stop: &'static [&'static str],
    again: &'static [&'static str],
}

fn theirs(what: fn(&Theirs) -> &'static [&'static str]) {
    const ALL: [Theirs; 3] = [
        Theirs {
            desktop: "X-Cinnamon", program: "gsettings",
            stop: &["set", "org.cinnamon.desktop.keybindings.media-keys", "screenshot", "[]"],
            again: &["reset", "org.cinnamon.desktop.keybindings.media-keys", "screenshot"],
        },
        Theirs {
            desktop: "MATE", program: "gsettings",
            stop: &["set", "org.mate.Marco.global-keybindings", "run-command-screenshot", "disabled"],
            again: &["reset", "org.mate.Marco.global-keybindings", "run-command-screenshot"],
        },
        Theirs {
            desktop: "XFCE", program: "xfconf-query",
            stop: &["-c", "xfce4-keyboard-shortcuts", "-p", "/commands/custom/Print", "-r"],
            again: &["-c", "xfce4-keyboard-shortcuts", "-p", "/commands/custom/Print", "-n", "-t", "string", "-s", "xfce4-screenshooter"],
        },
    ];
    if let Some(one) = ALL.iter().find(|one| is_desktop(one.desktop)) {
        let _ = Command::new(one.program).args(what(one)).stdin(Stdio::null()).output();
    }
}
