//! Seeing, hearing and typing made easier.

use super::mouse::{get, give};
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use std::ffi::c_void;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const EASE: &str = r"Software\Microsoft\Accessibility";
const FILTER: &str = r"Software\Microsoft\ColorFiltering";
const SOUND: &str = r"Software\Microsoft\Multimedia\Audio";
const BARS: &str = r"Control Panel\Accessibility";
const TEXT: [u32; 7] = [100, 110, 125, 150, 175, 200, 225];
/// Never documented; Windows' own Settings makes the pointer larger with it.
const SET_POINTER_SIZE: SYSTEM_PARAMETERS_INFO_ACTION = SYSTEM_PARAMETERS_INFO_ACTION(0x2029);
/// Both keep their switch in the first bit.
const FKF_FILTERKEYSON: u32 = 1;
const TKF_TOGGLEKEYSON: u32 = 1;
/// Normal, and then what Windows counts from zero.
const COLOURS: [&str; 7] = ["Normal", "Greyscale", "Inverted", "Greyscale inverted", "Weak green", "Weak red", "Weak blue"];

pub fn read() -> Vec<Group> {
    let size = number(USER, EASE, "TextScaleFactor").unwrap_or(100);
    let pointer = number(USER, EASE, "CursorSize").unwrap_or(1).clamp(1, 15);
    let filter = if number(USER, FILTER, "Active") == Some(1) { 1 + number(USER, FILTER, "FilterType").unwrap_or(0).min(5) as usize } else { 0 };
    let caret: u32 = get(SPI_GETCARETWIDTH);
    let tool = |glyph, title: &str, note: &str, program: &'static str| Row::button(glyph, title, "Start", move || crate::open(program, "")).note(note);
    vec![
        Group::new("Seeing", vec![
            Row::pick("\u{E8E9}", "Size of text", TEXT.map(|size| format!("{size}%")).to_vec(), crate::rows::nearest(&TEXT, size), |i| {
                set_number(EASE, "TextScaleFactor", TEXT[i]);
                crate::announce(windows::core::w!("WindowMetrics"));
            }).note("Text only. Some apps take it when they start again"),
            Row::level("\u{E8B0}", "Size of the pointer", (pointer - 1) as f32 / 14.0, |at| format!("{:.0}", 1.0 + at * 14.0), |at| {
                let size = 1 + (at * 14.0).round() as u32;
                set_number(EASE, "CursorSize", size);
                give(SET_POINTER_SIZE, 0, 16 + 16 * size as usize);
            }),
            Row::pick("\u{E8D2}", "Width of the text cursor", (1..=5).map(|wide| wide.to_string()).collect(), caret.clamp(1, 5) as usize - 1, |i| {
                give(SPI_SETCARETWIDTH, 0, i + 1);
            }),
            Row::pick("\u{E790}", "Colours", COLOURS.map(String::from).to_vec(), filter, move |i| filter_colours(filter != 0, i)).note("Helps when colours look alike to you"),
            Row::switch("\u{E7A1}", "Strong contrast", contrast().dwFlags.contains(HCF_HIGHCONTRASTON), set_contrast),
            Row::switch("\u{E76F}", "Always show scroll bars", number(USER, BARS, "DynamicScrollbars") == Some(0), |on| {
                set_number(BARS, "DynamicScrollbars", !on as u32);
            }),
            tool("\u{E8A3}", "Magnifier", "Win and + does the same", "magnify.exe"),
            tool("\u{E7F5}", "Narrator", "Reads aloud what is on the screen", "narrator.exe"),
        ]),
        Group::new("Hearing", vec![
            Row::switch("\u{E95B}", "Same sound on both ears", number(USER, SOUND, "AccessibilityMonoMixState") == Some(1), |on| {
                set_number(SOUND, "AccessibilityMonoMixState", on as u32);
            }).note("Counts after you sign in again"),
            Row::switch("\u{E7F4}", "Flash the screen with every warning sound", get::<i32>(SPI_GETSHOWSOUNDS) != 0, |on| {
                give(SPI_SETSHOWSOUNDS, on as u32, 0);
            }),
            tool("\u{E7F0}", "Live captions", "Writes down what is said, in any app", "livecaptions.exe"),
        ]),
        Group::new("Typing", vec![
            Row::switch("\u{E752}", "Sticky Keys", sticky().dwFlags.contains(SKF_STICKYKEYSON), |on| {
                let mut keys = sticky();
                keys.dwFlags = if on { keys.dwFlags | SKF_STICKYKEYSON } else { keys.dwFlags & !SKF_STICKYKEYSON };
                put(SPI_SETSTICKYKEYS, keys.cbSize, &mut keys);
            }).note("Press Shift, Ctrl, Alt and Win one after the other"),
            Row::switch("\u{E765}", "Ignore short and repeated presses", filter_keys().dwFlags & FKF_FILTERKEYSON != 0, |on| {
                let mut keys = filter_keys();
                keys.dwFlags = if on { keys.dwFlags | FKF_FILTERKEYSON } else { keys.dwFlags & !FKF_FILTERKEYSON };
                put(SPI_SETFILTERKEYS, keys.cbSize, &mut keys);
            }),
            Row::switch("\u{E7F5}", "Sound for Caps Lock and Num Lock", toggle_keys().dwFlags & TKF_TOGGLEKEYSON != 0, |on| {
                let mut keys = toggle_keys();
                keys.dwFlags = if on { keys.dwFlags | TKF_TOGGLEKEYSON } else { keys.dwFlags & !TKF_TOGGLEKEYSON };
                put(SPI_SETTOGGLEKEYS, keys.cbSize, &mut keys);
            }),
            tool("\u{E765}", "Keyboard on the screen", "Type with the mouse", "osk.exe"),
        ]),
    ]
}

/// Fills one of the records that say themselves how large they are.
fn fill<T>(what: SYSTEM_PARAMETERS_INFO_ACTION, size: u32, mut into: T) -> T {
    let _ = unsafe { SystemParametersInfoW(what, size, Some((&raw mut into).cast::<c_void>()), Default::default()) };
    into
}

fn put<T>(what: SYSTEM_PARAMETERS_INFO_ACTION, size: u32, from: &mut T) {
    let _ = unsafe { SystemParametersInfoW(what, size, Some((from as *mut T).cast::<c_void>()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

fn sticky() -> STICKYKEYS {
    let size = size_of::<STICKYKEYS>() as u32;
    fill(SPI_GETSTICKYKEYS, size, STICKYKEYS { cbSize: size, ..Default::default() })
}

fn filter_keys() -> FILTERKEYS {
    let size = size_of::<FILTERKEYS>() as u32;
    fill(SPI_GETFILTERKEYS, size, FILTERKEYS { cbSize: size, ..Default::default() })
}

fn toggle_keys() -> TOGGLEKEYS {
    let size = size_of::<TOGGLEKEYS>() as u32;
    fill(SPI_GETTOGGLEKEYS, size, TOGGLEKEYS { cbSize: size, ..Default::default() })
}

fn contrast() -> HIGHCONTRASTW {
    let size = size_of::<HIGHCONTRASTW>() as u32;
    fill(SPI_GETHIGHCONTRAST, size, HIGHCONTRASTW { cbSize: size, ..Default::default() })
}

fn set_contrast(on: bool) {
    let mut now = contrast();
    now.dwFlags = if on { now.dwFlags | HCF_HIGHCONTRASTON } else { now.dwFlags & !HCF_HIGHCONTRASTON };
    put(SPI_SETHIGHCONTRAST, now.cbSize, &mut now);
}

/// Windows only offers a shortcut that turns the filter on or off, and it reads the kind of filter then.
fn filter_colours(on: bool, choice: usize) {
    let turn = || _ = crate::admin::quietly("atbroker.exe", &["/colorfiltershortcut", "/resettransferkeys"]);
    let shortcut = number(USER, FILTER, "HotkeyEnabled").unwrap_or(0);
    set_number(FILTER, "HotkeyEnabled", 1);
    if on {
        turn();
    }
    if choice > 0 {
        set_number(FILTER, "FilterType", choice as u32 - 1);
        turn();
    }
    set_number(FILTER, "HotkeyEnabled", shortcut);
}
