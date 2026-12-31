//! Light and dark, effects, and how the suite itself looks and behaves.

use super::{accent, saver};
use crate::picker;
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use kit::settings::{self, Settings};
use std::ffi::c_void;
use std::path::Path;
use windows::core::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENTS: [u32; 8] = [0xFF7A1A, 0xE5392F, 0xE8447A, 0x9B51E0, 0x2F6FED, 0x12A5B8, 0x2BA84A, 0x3A3A3C];

pub fn read() -> Vec<Group> {
    let own = Settings::load();
    let light = |name: &str| number(USER, THEME, name) != Some(0);
    let shade = |glyph, title: &str, name: &'static str| {
        let act = move |i| {
            set_number(THEME, name, (i == 0) as u32);
            crate::announce(w!("ImmersiveColorSet"));
        };
        Row::pick(glyph, title, vec!["Light".into(), "Dark".into()], !light(name) as usize, act)
    };
    let yes = |name: &str| own.text(name) != "no";
    let toggle = |glyph, title: &str, name: &'static str| {
        Row::switch(glyph, title, yes(name), move |on| settings::change(name, if on { "yes" } else { "no" }))
    };

    let everything = Row::link("\u{E70F}", "Everything about the bar", settings::path().to_string_lossy()).note("Opens its settings file");
    vec![
        Group::new("Your bar and apps", [
            Row::pick("\u{E708}", "Light or dark mode", vec!["Light".into(), "Dark".into()], kit::theme::is_dark() as usize, |i| {
                settings::change("mode", ["light", "dark"][i]);
            }),
            highlight(own_accent(), |colour| settings::change("accent", &format!("{colour:06X}"))),
            Row::pick("\u{E823}", "Clock", vec!["24 hours".into(), "12 hours".into()], (own.text("clock") == "12") as usize, |i| {
                settings::change("clock", ["24", "12"][i]);
            }),
            toggle("\u{E7C4}", "Alt+Tab", "alt tab").note("Yours instead of Windows' own"),
            toggle("\u{E8A9}", "Win+Tab", "win tab").note("Every open window and your desktops"),
            toggle("\u{E90E}", "Hide Windows' taskbar", "hide taskbar"),
            toggle("\u{E8B7}", "Turn Explorer windows into Files", "replace explorer"),
            toggle("\u{E8FD}", "Right-click menu of the desktop", "desktop menu").note("Yours instead of Windows' own"),
            toggle("\u{E713}", "Open these Settings instead of Windows'", "replace settings"),
            Row::switch("\u{E72E}", "Lock screen like your wallpaper", yes("lock screen"), |on| {
                settings::change("lock screen", if on { "yes" } else { "no" });
                if let (true, Some(bar)) = (on, kit::sibling("kshell.exe")) {
                    let _ = std::process::Command::new(bar).arg("--lock-picture").spawn();
                }
            }),
        ].into_iter().chain(crate::setup::bare()).chain(crate::setup::retired()).chain(crate::setup::screens()).chain(crate::setup::explorer()).chain(crate::setup::links()).chain([everything]).collect()),
        Group::new("Windows and other apps", vec![
            shade("\u{E706}", "Apps", "AppsUseLightTheme"),
            shade("\u{E770}", "Windows", "SystemUsesLightTheme"),
            highlight(accent::now(), accent::set),
            Row::switch("\u{E81E}", "See-through surfaces", light("EnableTransparency"), |on| {
                set_number(THEME, "EnableTransparency", on as u32);
                crate::announce(w!("ImmersiveColorSet"));
            }),
            Row::switch("\u{E768}", "Animations", animations(), set_animations),
        ]),
        Group::new("When nobody is there", saver::read()),
        Group::new("All at once", vec![Row::inside("\u{E793}", "Themes", super::Page::Themes).note("Background, colours, pointers and sounds together")]),
        Group::new("Fonts", vec![
            Row::button("\u{E710}", "Add a font", "Choose", || if let Some(file) = picker::ask(picker::FONTS) {
                let _ = kit::fonts::install(Path::new(&file));
            }).note("Only for you, so it needs no administrator"),
            Row::link("\u{E8D2}", "Your fonts", kit::fonts::folder().to_string_lossy()),
        ]),
    ]
}

pub fn own_accent() -> u32 {
    u32::from_str_radix(Settings::load().text("accent").trim_start_matches('#'), 16).unwrap_or(ACCENTS[0])
}

fn highlight(now: u32, set: fn(u32)) -> Row {
    let mut all = ACCENTS.to_vec();
    if !all.contains(&now) {
        all.push(now);
    }
    let chosen = all.iter().position(|colour| *colour == now).unwrap_or(0);
    let options = all.clone();
    Row::colours("\u{E790}", "Highlight colour", options, chosen, move |i| set(all[i]))
}

fn animations() -> bool {
    let mut on = BOOL(0);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut c_void), Default::default()) };
    on.as_bool()
}

fn set_animations(on: bool) {
    let value = Some(on as usize as *mut c_void);
    let _ = unsafe { SystemParametersInfoW(SPI_SETCLIENTAREAANIMATION, 0, value, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}
