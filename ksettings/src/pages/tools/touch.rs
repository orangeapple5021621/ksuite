//! Screens that can be touched, instead of the Control Panel's "Tablet PC Settings" and "Pen and Touch".

use crate::rows::{Group, Row};
use kit::registry::{number, set_number, set_text, string, USER};
use std::ffi::c_void;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::*;

const TOUCH: &str = r"Software\Microsoft\Wisp\Touch";
const HOLD: &str = "TouchMode_hold";
const MENUS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Windows";
const SIDE: &str = "MenuDropAlignment";
/// Rings around a finger, and that they also show while the screen is recorded.
const RINGS: usize = 1;

fn parts() -> u32 {
    unsafe { GetSystemMetrics(SM_DIGITIZER) as u32 }
}

pub fn is_there() -> bool {
    parts() & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH | NID_INTEGRATED_PEN | NID_EXTERNAL_PEN) != 0
}

pub fn read() -> Vec<Group> {
    if !is_there() {
        return vec![Group::new("", vec![Row::value("\u{EDC6}", "No screen of this PC can be touched", "")])];
    }
    let fingers = unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) };
    let what = match (parts() & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH) != 0, parts() & (NID_INTEGRATED_PEN | NID_EXTERNAL_PEN) != 0) {
        (true, true) => "Fingers and a pen",
        (false, true) => "A pen",
        _ => "Fingers",
    };
    let is_right = string(USER, MENUS, SIDE).as_deref() == Some("1");
    let mut rows = vec![
        Row::value("\u{EDC6}", "The screen feels", what).note(if fingers > 1 { format!("{fingers} fingers at once") } else { String::new() }),
        Row::switch("\u{E815}", "Holding is a right click", number(USER, TOUCH, HOLD) != Some(0), |on| set_number(TOUCH, HOLD, on as u32)).note("Counts from the next sign-in"),
        Row::switch("\u{E7C9}", "Show where a finger is", rings(), show_rings),
        Row::pick("\u{E8A7}", "You write with the", vec!["Left".into(), "Right".into()], is_right as usize, |i| {
            set_text(MENUS, SIDE, if i == 1 { "1" } else { "0" });
            let _ = unsafe { SystemParametersInfoW(SPI_SETMENUDROPALIGNMENT, i as u32, None, SPIF_SENDCHANGE) };
        }).note("Menus open on the other side of the hand"),
    ];
    let tuner = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join(r"System32\tabcal.exe");
    if tuner.exists() {
        rows.push(Row::program("\u{E7C9}", "Touches land beside the finger", tuner.to_string_lossy(), "LinearCal novalidate").note("Windows shows crosses to touch. Esc ends it"));
    }
    vec![Group::new("", rows)]
}

fn rings() -> bool {
    let mut now = 0u32;
    unsafe { SystemParametersInfoW(SPI_GETCONTACTVISUALIZATION, 0, Some((&raw mut now).cast::<c_void>()), Default::default()) }.is_ok() && now as usize & RINGS != 0
}

fn show_rings(on: bool) {
    let how = if on { RINGS } else { 0 };
    let _ = unsafe { SystemParametersInfoW(SPI_SETCONTACTVISUALIZATION, 0, Some(how as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}
