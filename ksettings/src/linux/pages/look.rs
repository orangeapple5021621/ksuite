//! How the bar and the apps look, the background, and light or dark for everything else.

use super::{beyond, complain, time};
use crate::entry::has_strips;
use crate::rows::{Group, Row};
use crate::worker;
use kit::settings::{self, Settings};
use kit::{looks, startup};
use kpick::files::Wish;
use std::process::Command;

const ACCENTS: [u32; 8] = [0xFF7A1A, 0xE5392F, 0xE8447A, 0x9B51E0, 0x2F6FED, 0x12A5B8, 0x2BA84A, 0x3A3A3C];
/// The entry of the bar among what starts by itself.
const BAR: (&str, &str) = ("ksuite-kshell", "K Suite");

pub fn read() -> Vec<Group> {
    let more = ["systemsettings kcm_lookandfeel", "cinnamon-settings themes", "gnome-tweaks", "xfce4-appearance-settings", "mate-appearance-properties", "nwg-look", "lxappearance"];
    vec![
        Group::new("The bar and the apps of the suite", vec![
            Row::pick("\u{E708}", "Light or dark mode", vec!["Light".into(), "Dark".into()], (settings::Settings::load().text("mode") == "dark") as usize, |i| settings::change("mode", ["light", "dark"][i])),
            highlight(),
            time::hours(),
            Row::link("\u{E70F}", "Everything about the bar", settings::path().to_string_lossy()).note("Opens its settings file"),
        ]),
        Group::new("The bar", bar()),
        Group::new("Notifications", if has_strips() && kit::sibling("kshell").is_some() { notices() } else { Vec::new() }),
        Group::new("Background", background()),
        Group::new("The desktop and other programs", looks::is_dark().map(|is_dark| {
            Row::pick("\u{E793}", "Light or dark programs", vec!["Light".into(), "Dark".into()], is_dark as usize, |i| if !looks::set_dark(i == 1) { complain("This desktop has no second look that goes with the one in use") })
        }).into_iter().chain(beyond("\u{E790}", "Themes, icons and fonts", &more)).collect()),
    ]
}

fn bar() -> Vec<Row> {
    let Some(bar) = kit::sibling("kshell") else { return Vec::new() };
    if !has_strips() {
        return vec![Row::value("\u{E90E}", "There is no bar on this desktop", "").note("It does not let programs have one. GNOME on Wayland is such a one")];
    }
    let starts = startup::starts(&bar);
    let told = |words: &'static [&'static str]| {
        let bar = bar.clone();
        move || _ = kit::begin(Command::new(&bar).args(words))
    };
    let show = told(&[]);
    let key = |glyph, name, word: &'static str, on: &'static [&'static str], off: &'static [&'static str]| {
        let (listen, ignore) = (told(on), told(off));
        Row::switch(glyph, name, kit::keep::get("bar", word).map_or_else(|| !looks::has_own_menu(), |on| on == "1"), move |on| {
            if on { listen() } else { ignore() }
            // The bar writes it down itself, and the page is read again at once.
            std::thread::sleep(std::time::Duration::from_millis(200));
        })
    };
    let print = kit::sibling("ksnip").map(|_| key("\u{F407}", "Print key takes a picture", "print", &["--print", "on"], &["--print", "off"]).note("Of a part of the screen, a window or all of it"));
    let own = bar.clone();
    let rows = vec![
        Row::button("\u{E90E}", "Bar and Start", "Show", show).note("On top of the screen"),
        Row::switch("\u{E768}", "Start the bar with the desktop", starts, move |on| {
            let done = if on { startup::add(BAR.0, BAR.1, &own).is_ok() } else { startup::remove(BAR.0); true };
            if !done {
                complain("That could not be written down");
            }
        }),
        key("\u{E765}", "Super key opens Start", "super", &["--super", "on"], &["--super", "off"]).note("The key with the sign of Windows or a command sign on it"),
    ];
    rows.into_iter().chain(print).collect()
}

fn notices() -> Vec<Row> {
    let own = Settings::load();
    let yes = |name: &str| own.text(name) != "no";
    let word = |on: bool| if on { "yes" } else { "no" };
    const LONGEST: f32 = 20.0;
    vec![
        Row::switch("\u{EA8F}", "Show notifications", yes("notifications"), move |on| settings::change("notifications", word(on))).note("Only where the desktop has none of its own"),
        Row::level("\u{E916}", "They stay", own.number("notification time", 2.0, 60.0) / LONGEST, |at| format!("{:.0} s", (at * LONGEST).max(2.0)), |at| settings::change("notification time", &format!("{:.0}", (at * LONGEST).max(2.0)))),
        Row::switch("\u{E767}", "With a sound", yes("notification sound"), move |on| settings::change("notification sound", word(on))),
    ]
}

fn background() -> Vec<Row> {
    let now = looks::wallpaper();
    let name = now.as_ref().and_then(|path| path.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let row = Row::button("\u{E91B}", "Picture", "Choose", move || {
        let near = now.as_deref().and_then(|path| path.parent());
        let types = [("Pictures", "*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.svg")];
        let wish = Wish { mode: "open", title: "Choose a background", near, name: "", types: &types, kind: 0 };
        let Some(path) = wish.ask(worker::window().hwnd).pop() else { return };
        let bar = kit::sibling("kshell");
        // Where no desktop draws one, the bar does.
        let done = match &bar {
            Some(bar) => Command::new(bar).args(["--wallpaper".as_ref(), path.as_os_str()]).status().is_ok_and(|done| done.success()),
            None => looks::set_wallpaper(&path),
        };
        if !done {
            complain("This desktop cannot be told which picture to show");
        }
    });
    vec![row.note(name)]
}

fn highlight() -> Row {
    let now = u32::from_str_radix(Settings::load().text("accent").trim_start_matches('#'), 16).unwrap_or(ACCENTS[0]);
    let mut all = ACCENTS.to_vec();
    if !all.contains(&now) {
        all.push(now);
    }
    let chosen = all.iter().position(|colour| *colour == now).unwrap_or(0);
    let options = all.clone();
    Row::colours("\u{E790}", "Highlight colour", options, chosen, move |i| settings::change("accent", &format!("{:06X}", all[i])))
}
