//! Who may say something, and how loudly.

use crate::admin;
use crate::rows::{nearest, Group, Row};
use kit::app::{self, App};
use kit::notices::{self, Level};
use kit::registry::{subkeys, MACHINE};
use kit::settings::{self, Settings};

const SECONDS: [u32; 5] = [3, 5, 8, 15, 30];
const LEVELS: [(Level, &str); 3] = [(Level::Shown, "Shown"), (Level::Listed, "Only in the list"), (Level::Off, "Off")];

pub fn read() -> Vec<Group> {
    let own = Settings::load();
    let seconds = own.number("notification time", 2.0, 60.0) as u32;
    let mut apps: Vec<(String, App)> = notices::apps().into_iter().filter_map(|id| app::known(&id).map(|app| (id, app))).collect();
    apps.sort_by_key(|(_, app)| app.name.to_lowercase());
    let (windows, apps): (Vec<_>, Vec<_>) = apps.into_iter().partition(|(id, _)| id.starts_with("Windows."));
    vec![
        Group::new("Notifications", vec![
            Row::switch("\u{EA8F}", "Notifications", notices::are_on(), |on| {
                notices::set_on(on);
                admin::ask(&["notifications"]);
            }),
            Row::switch("\u{E708}", "Do not disturb", notices::is_quiet(), notices::set_quiet).note("They only go to the list behind the bell"),
            Row::pick("\u{E916}", "They stay for", SECONDS.map(|seconds| format!("{seconds} seconds")).to_vec(), nearest(&SECONDS, seconds), |i| {
                settings::change("notification time", &SECONDS[i].to_string());
            }),
            Row::switch("\u{E767}", "Sound with a notification", own.text("notification sound") != "no", |on| {
                settings::change("notification sound", if on { "yes" } else { "no" });
            }),
        ]),
        Group::new("From these apps", apps.into_iter().map(row).collect()),
        Group::new("From Windows", windows.into_iter().map(row).collect()),
    ]
}

fn row((id, app): (String, App)) -> Row {
    let now = notices::level(&id);
    let chosen = LEVELS.iter().position(|(level, _)| *level == now).unwrap_or(0);
    let row = Row::pick("\u{E74C}", app.name, LEVELS.map(|(_, name)| name.into()).to_vec(), chosen, move |i| notices::set_level(&id, LEVELS[i].0));
    if app.icon.is_empty() { row } else { row.icon(app.icon) }
}

/// The service that takes notifications from apps only looks at the switch when it starts. Every user has their own.
pub fn renew() -> bool {
    let own = subkeys(MACHINE, r"SYSTEM\CurrentControlSet\Services").into_iter().filter(|name| name.starts_with("WpnUserService_"));
    own.fold(true, |done, name| admin::quietly("net.exe", &["stop", &name, "/y"]) & admin::quietly("net.exe", &["start", &name]) & done)
}
