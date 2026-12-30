//! Pointer, wheel, keyboard and clipboard.

use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use std::ffi::c_void;
use windows::Win32::UI::Accessibility::{SKF_HOTKEYACTIVE, STICKYKEYS};
use windows::Win32::UI::Input::KeyboardAndMouse::SwapMouseButton;
use windows::Win32::UI::Input::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TYPING: &str = r"Software\Microsoft\Input\Settings";
const CLIPBOARD: &str = r"Software\Microsoft\Clipboard";
const TOUCHPAD: &str = r"Software\Microsoft\Windows\CurrentVersion\PrecisionTouchPad";
const LINES: [u32; 7] = [1, 2, 3, 4, 5, 7, 10];

pub fn read() -> Vec<Group> {
    let speed: u32 = get(SPI_GETMOUSESPEED);
    let lines: u32 = get(SPI_GETWHEELSCROLLLINES);
    let mut choices = LINES.to_vec();
    if !choices.contains(&lines) {
        choices.push(lines);
    }
    let counts = choices.iter().map(|lines| if *lines == u32::MAX { "A page".into() } else { lines.to_string() }).collect();
    let chosen = choices.iter().position(|choice| *choice == lines).unwrap_or(0);
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
    let delays = ["Short", "Medium", "Long", "Longest"].map(String::from).to_vec();
    vec![
        Group::new("Mouse", vec![
            Row::level("\u{E962}", "Pointer speed", (speed.clamp(1, 20) - 1) as f32 / 19.0, |at| format!("{:.0}", 1.0 + at * 19.0), |at| {
                give(SPI_SETMOUSESPEED, 0, 1 + (at * 19.0).round() as usize);
            }),
            Row::switch("\u{E8B0}", "Pointer acceleration", acceleration()[2] != 0, accelerate).note("Off is best for aiming in games"),
            Row::pick("\u{E8CB}", "Lines per scroll", counts, chosen, move |i| give(SPI_SETWHEELSCROLLLINES, choices[i], 0)),
            Row::pick("\u{E8B0}", "Main button", vec!["Left".into(), "Right".into()], swapped as usize, |i| {
                give(SPI_SETMOUSEBUTTONSWAP, i as u32, 0);
                let _ = unsafe { SwapMouseButton(i == 1) };
            }),
        ].into_iter().chain(crate::setup::pointers()).chain([Row::inside("\u{E8B0}", "More about the pointer", super::Page::Pointers).note("Sets, size and what it does")]).collect()),
        Group::new("Keyboard", vec![
            Row::pick("\u{E765}", "Repeat delay", delays, get::<u32>(SPI_GETKEYBOARDDELAY).min(3) as usize, |i| {
                give(SPI_SETKEYBOARDDELAY, i as u32, 0);
            }),
            Row::level("\u{E765}", "Repeat speed", get::<u32>(SPI_GETKEYBOARDSPEED).min(31) as f32 / 31.0, crate::rows::percent, |at| {
                give(SPI_SETKEYBOARDSPEED, (at * 31.0).round() as u32, 0);
            }),
            Row::switch("\u{E752}", "Sticky Keys shortcut", sticky().dwFlags.contains(SKF_HOTKEYACTIVE), allow_sticky)
                .note("Pressing Shift five times asks to turn on Sticky Keys"),
        ]),
        Group::new("Snipping Tool", super::snips::rows()),
        Group::new("Writing", vec![
            own("\u{E8F2}", "Suggest words while you type", TYPING, "EnableHwkbTextPrediction"),
            own("\u{E8AC}", "Correct words by itself", TYPING, "EnableHwkbAutocorrection"),
            own("\u{E8C8}", "Remember what you copied", CLIPBOARD, "EnableClipboardHistory").note("Win+V shows it"),
        ]),
        Group::new("Touchpad", touchpad()),
    ]
}

fn own(glyph: &'static str, title: &str, key: &'static str, name: &'static str) -> Row {
    Row::switch(glyph, title, number(USER, key, name) == Some(1), move |on| set_number(key, name, on as u32))
}

/// Only for PCs that have one.
fn touchpad() -> Vec<Row> {
    if !has_touchpad() {
        return Vec::new();
    }
    let down = number(USER, TOUCHPAD, "ScrollDirection").unwrap_or(0) == 0;
    vec![
        own("\u{E8B0}", "Tap to click", TOUCHPAD, "TapsEnabled"),
        own("\u{E8B0}", "Tap with two fingers to right-click", TOUCHPAD, "TwoFingerTapEnabled"),
        Row::switch("\u{E8CB}", "Pages follow your fingers", down, |on| set_number(TOUCHPAD, "ScrollDirection", if on { 0 } else { u32::MAX })),
    ]
}

fn has_touchpad() -> bool {
    const TOUCHPAD: (u16, u16) = (0x0D, 0x05);
    let size = size_of::<RAWINPUTDEVICELIST>() as u32;
    unsafe {
        let mut count = 0;
        GetRawInputDeviceList(None, &mut count, size);
        let mut all = vec![RAWINPUTDEVICELIST::default(); count as usize];
        let found = GetRawInputDeviceList(Some(all.as_mut_ptr()), &mut count, size);
        all.truncate(if found == u32::MAX { 0 } else { found as usize });
        all.iter().filter(|device| device.dwType == RIM_TYPEHID).any(|device| {
            let mut size = size_of::<RID_DEVICE_INFO>() as u32;
            let mut about = RID_DEVICE_INFO { cbSize: size, ..Default::default() };
            let read = GetRawInputDeviceInfoW(Some(device.hDevice), RIDI_DEVICEINFO, Some((&raw mut about).cast()), &mut size);
            read != u32::MAX && (about.Anonymous.hid.usUsagePage, about.Anonymous.hid.usUsage) == TOUCHPAD
        })
    }
}

pub fn get<T: Default>(what: SYSTEM_PARAMETERS_INFO_ACTION) -> T {
    let mut value = T::default();
    let _ = unsafe { SystemParametersInfoW(what, 0, Some(&mut value as *mut T as *mut c_void), Default::default()) };
    value
}

/// Windows takes some of these as a number and others in place of a pointer.
pub fn give(what: SYSTEM_PARAMETERS_INFO_ACTION, number: u32, in_place: usize) {
    let _ = unsafe { SystemParametersInfoW(what, number, Some(in_place as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

/// Two thresholds and whether the pointer speeds up.
fn acceleration() -> [i32; 3] {
    get(SPI_GETMOUSE)
}

fn accelerate(on: bool) {
    let mut values = if on { [6, 10, 1] } else { [0, 0, 0] };
    let _ = unsafe { SystemParametersInfoW(SPI_SETMOUSE, 0, Some(values.as_mut_ptr() as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

fn sticky() -> STICKYKEYS {
    let mut keys = STICKYKEYS { cbSize: size_of::<STICKYKEYS>() as u32, ..Default::default() };
    let _ = unsafe { SystemParametersInfoW(SPI_GETSTICKYKEYS, keys.cbSize, Some(&mut keys as *mut _ as *mut c_void), Default::default()) };
    keys
}

fn allow_sticky(on: bool) {
    let mut keys = sticky();
    keys.dwFlags = if on { keys.dwFlags | SKF_HOTKEYACTIVE } else { keys.dwFlags & !SKF_HOTKEYACTIVE };
    let _ = unsafe { SystemParametersInfoW(SPI_SETSTICKYKEYS, keys.cbSize, Some(&mut keys as *mut _ as *mut c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}
