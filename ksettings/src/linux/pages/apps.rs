//! Which program opens what, what starts by itself, and everything that is installed.

use super::{beyond, get, heed};
use crate::rows::{Group, Row};
use kit::apps::App;
use kit::{apps, defaults, startup};

/// What people want opened, its sign, and the kinds that belong to it. The first one says who does it now.
const USUAL: [(&str, &str, &[&str]); 8] = [
    ("Web browser", "\u{E774}", &["x-scheme-handler/https", "x-scheme-handler/http", "text/html", "application/xhtml+xml"]),
    ("E-mail", "\u{E8F2}", &["x-scheme-handler/mailto"]),
    ("Folders", "\u{E8B7}", &["inode/directory"]),
    ("Pictures", "\u{E91B}", &["image/png", "image/jpeg", "image/gif", "image/webp", "image/bmp", "image/tiff", "image/svg+xml"]),
    ("Music", "\u{E90B}", &["audio/mpeg", "audio/flac", "audio/ogg", "audio/x-wav", "audio/mp4", "audio/x-vorbis+ogg", "audio/x-opus+ogg"]),
    ("Videos", "\u{E8B2}", &["video/mp4", "video/x-matroska", "video/webm", "video/quicktime", "video/x-msvideo"]),
    ("Text", "\u{E7C3}", &["text/plain", "text/markdown", "text/x-log"]),
    ("PDF documents", "\u{E8A5}", &["application/pdf"]),
];

pub fn read() -> Vec<Group> {
    let stores = ["mintinstall", "plasma-discover", "gnome-software", "pamac-manager", "octopi", "bazaar"];
    let installed = apps::all().iter().filter(|app| app.is_shown).map(shown).collect();
    vec![
        Group::new("What opens", USUAL.iter().filter_map(|(name, glyph, kinds)| opener(name, glyph, kinds)).collect()),
        Group::new("Starts by itself", starters()),
        Group::new("More", get("\u{E896}", "Find more programs", "").or_else(|| beyond("\u{E74C}", "Add and remove programs", &stores)).into_iter().chain(get("\u{E74C}", "Remove programs", "installed")).chain(get("\u{E777}", "Newer versions", "updates")).collect()),
        Group::new("Installed", installed),
    ]
}

fn shown(app: &App) -> Row {
    let id = app.id.clone();
    Row::button("\u{ECAA}", app.name.as_str(), "Open", move || {
        if let Some(app) = apps::by_id(&id) {
            heed(app.start(&[], None).map_err(Into::into));
        }
    }).note(app.about.as_str()).icon(app.picture())
}

fn opener(name: &str, glyph: &'static str, kinds: &'static [&'static str]) -> Option<Row> {
    let all = defaults::of(kinds[0]);
    let names: Vec<String> = all.iter().map(|app| app.name.clone()).collect();
    (!all.is_empty()).then(|| Row::pick(glyph, name, names, 0, move |i| {
        for kind in kinds {
            // It is only asked to do what it says it can.
            if *kind == kinds[0] || all[i].kinds.iter().any(|own| own == kind) {
                heed(defaults::choose(kind, &all[i].id).map_err(Into::into));
            }
        }
    }))
}

fn starters() -> Vec<Row> {
    startup::entries().into_iter().map(|entry| {
        let about = entry.command.clone();
        let (app, name) = (apps::words(&about).first().and_then(|program| apps::of_program(program)), entry.name.clone());
        let row = Row::switch("\u{E768}", name, entry.on, move |on| if !startup::set(&entry, on) { super::complain("That could not be written down") }).note(about);
        match app {
            Some(app) => row.icon(app.picture()),
            None => row,
        }
    }).collect()
}
