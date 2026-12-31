//! The small movements and shadows of Windows and older programs, one by one.

use super::super::mouse::{get, give};
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use std::ffi::c_void;
use windows::core::BOOL;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Its name, how Windows asks for it and sets it.
type Effect = (&'static str, SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_ACTION);

const MOVES: [Effect; 6] = [
    ("Menus fade or slide open", SPI_GETMENUANIMATION, SPI_SETMENUANIMATION),
    ("Menus fade away after a choice", SPI_GETSELECTIONFADE, SPI_SETSELECTIONFADE),
    ("Lists slide open", SPI_GETCOMBOBOXANIMATION, SPI_SETCOMBOBOXANIMATION),
    ("Long lists scroll smoothly", SPI_GETLISTBOXSMOOTHSCROLLING, SPI_SETLISTBOXSMOOTHSCROLLING),
    ("Hints fade in", SPI_GETTOOLTIPANIMATION, SPI_SETTOOLTIPANIMATION),
    ("Buttons and fields change softly", SPI_GETCLIENTAREAANIMATION, SPI_SETCLIENTAREAANIMATION),
];
const LOOKS: [Effect; 2] = [("Shadow under menus and windows", SPI_GETDROPSHADOW, SPI_SETDROPSHADOW), ("Shadow under the pointer", SPI_GETCURSORSHADOW, SPI_SETCURSORSHADOW)];
/// What Windows takes, from the lightest to the darkest.
const CONTRAST: std::ops::RangeInclusive<u32> = 1000..=2200;
const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const GLASS: &str = r"Software\Microsoft\Windows\DWM";

pub fn read() -> Vec<Group> {
    let size = animation();
    let mut moves = vec![Row::switch("", "Windows grow and shrink", size.iMinAnimate != 0, move |on| {
        let size = ANIMATIONINFO { iMinAnimate: on as i32, ..size };
        let _ = unsafe { SystemParametersInfoW(SPI_SETANIMATION, size.cbSize, Some((&raw const size as *mut ANIMATIONINFO).cast()), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
    }).note("When they are hidden, shown and made large")];
    moves.extend(MOVES.map(effect));
    let mut looks: Vec<Row> = LOOKS.map(effect).into();
    looks.extend([
        Row::switch("", "Show what is in a window while you move it", get::<BOOL>(SPI_GETDRAGFULLWINDOWS).as_bool(), |on| give(SPI_SETDRAGFULLWINDOWS, on as u32, 0)),
        own("Shadow under names on the desktop", ADVANCED, "ListviewShadow"),
        own("See-through box around chosen icons", ADVANCED, "ListviewAlphaSelect"),
        own("Keep small pictures of windows for Alt+Tab", GLASS, "AlwaysHibernateThumbnails"),
    ]);
    let all = || Row::button("", "All of them at once", "Fastest", || all_at_once(false));
    vec![
        Group::new("", vec![all().note("Turns off everything that moves"), Row::button("", "As Windows had them", "Nicest", || all_at_once(true))]),
        Group::new("Movement", moves),
        Group::new("Looks", looks),
        Group::new("Letters", letters()),
    ]
}

/// What `cttune` finds out with pictures to compare.
fn letters() -> Vec<Row> {
    let is_smooth = get::<BOOL>(SPI_GETFONTSMOOTHING).as_bool();
    let mut rows = vec![Row::switch("", "Smooth edges of letters", is_smooth, |on| give(SPI_SETFONTSMOOTHING, on as u32, 0))];
    if is_smooth {
        let is_flat = get::<u32>(SPI_GETFONTSMOOTHINGTYPE) == FE_FONTSMOOTHINGCLEARTYPE;
        rows.push(Row::switch("", "Letters on a flat screen", is_flat, |on| {
            give(SPI_SETFONTSMOOTHINGTYPE, 0, if on { FE_FONTSMOOTHINGCLEARTYPE } else { FE_FONTSMOOTHINGSTANDARD } as usize);
        }).note("Sharper, because it uses the red, green and blue strips of every point (ClearType)"));
        if is_flat {
            let order = get::<u32>(SPI_GETFONTSMOOTHINGORIENTATION);
            rows.push(Row::pick("", "Order of the strips", vec!["Red, green, blue".into(), "Blue, green, red".into()], (order == FE_FONTSMOOTHINGORIENTATIONBGR) as usize, |at| {
                give(SPI_SETFONTSMOOTHINGORIENTATION, 0, if at == 1 { FE_FONTSMOOTHINGORIENTATIONBGR } else { FE_FONTSMOOTHINGORIENTATIONRGB } as usize);
            }).note("If letters have coloured edges, take the other one"));
            let (light, dark) = (*CONTRAST.start(), *CONTRAST.end());
            let at = get::<u32>(SPI_GETFONTSMOOTHINGCONTRAST).clamp(light, dark) - light;
            rows.push(Row::level("", "How dark letters are", at as f32 / (dark - light) as f32, crate::rows::percent, move |at| {
                give(SPI_SETFONTSMOOTHINGCONTRAST, 0, (light + (at * (dark - light) as f32) as u32) as usize);
            }).note("Programs show it once they draw their letters again"));
        }
    }
    rows
}

fn effect((name, ask, set): Effect) -> Row {
    Row::switch("", name, get::<BOOL>(ask).as_bool(), move |on| give(set, 0, on as usize))
}

fn own(name: &str, key: &'static str, value: &'static str) -> Row {
    Row::switch("", name, number(USER, key, value) == Some(1), move |on| {
        set_number(key, value, on as u32);
        crate::announce(windows::core::w!("WindowMetrics"));
    })
}

fn animation() -> ANIMATIONINFO {
    let mut now = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, ..Default::default() };
    let _ = unsafe { SystemParametersInfoW(SPI_GETANIMATION, now.cbSize, Some((&raw mut now).cast::<c_void>()), Default::default()) };
    now
}

fn all_at_once(on: bool) {
    for group in read().into_iter().filter(|group| ["Movement", "Looks"].contains(&group.title.as_str())) {
        // A window can be seen while it moves.
        let keeps = |row: &Row| !on && row.title.starts_with("Show what");
        group.rows.iter().filter(|row| !keeps(row)).filter_map(|row| row.act.clone()).for_each(|act| act(crate::rows::Change::On(on)));
    }
}
