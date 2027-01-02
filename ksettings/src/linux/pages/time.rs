//! The clock of the PC, where in the world it is, and its language.

use super::{beyond, heed};
use crate::rows::{Group, Row};
use kit::bus::{Bus, Value};
use kit::settings::{self, Settings};
use std::time::Duration;

const CLOCK: (&str, &str) = ("org.freedesktop.timedate1", "/org/freedesktop/timedate1");
const WORDS: (&str, &str) = ("org.freedesktop.locale1", "/org/freedesktop/locale1");
/// Somebody may have to find a password first.
const PATIENCE: Duration = Duration::from_secs(180);

pub fn read() -> Vec<Group> {
    let Ok(mut bus) = Bus::system() else { return Vec::new() };
    let more = ["systemsettings kcm_regionandlang", "cinnamon-settings-languages", "mintlocale", "gnome-control-center region", "gnome-language-selector"];
    vec![
        Group::new("Time", [zone(&mut bus), by_internet(&mut bus), Some(hours())].into_iter().flatten().collect()),
        Group::new("Language", language(&mut bus).into_iter().chain(beyond("\u{F2B7}", "Languages and formats", &more)).collect()),
    ]
}

fn change(name: &'static str, with: &[Value]) {
    heed(Bus::system().and_then(|mut bus| {
        bus.may_ask = true;
        bus.ask_for(PATIENCE, CLOCK.0, CLOCK.1, CLOCK.0, name, with)
    }));
}

fn zone(bus: &mut Bus) -> Option<Row> {
    let now = bus.get(CLOCK.0, CLOCK.1, CLOCK.0, "Timezone").ok()?.text();
    let listed = bus.ask(CLOCK.0, CLOCK.1, CLOCK.0, "ListTimezones", &[]).ok()?;
    let mut all: Vec<String> = listed.first()?.items().iter().map(Value::text).collect();
    if !all.contains(&now) {
        all.insert(0, now.clone());
    }
    let chosen = all.iter().position(|zone| *zone == now)?;
    let names = all.iter().map(|zone| zone.replace('_', " ").replace('/', " / ")).collect();
    Some(Row::pick("\u{E774}", "Time zone", names, chosen, move |i| change("SetTimezone", &[(&*all[i]).into(), true.into()])).note("Type a letter in the list to get further"))
}

fn by_internet(bus: &mut Bus) -> Option<Row> {
    let about = bus.get_all(CLOCK.0, CLOCK.1, CLOCK.0).ok()?;
    let says = |name: &str| about.get(name).is_some_and(Value::is_on);
    let note = if says("NTP") && !says("NTPSynchronized") { "Has not heard from a time server yet" } else { "" };
    says("CanNTP").then(|| Row::switch("\u{E895}", "Set the time by the internet", says("NTP"), |on| change("SetNTP", &[on.into(), true.into()])).note(note))
}

pub fn hours() -> Row {
    Row::pick("\u{E823}", "Clock", vec!["24 hours".into(), "12 hours".into()], (Settings::load().text("clock") == "12") as usize, |i| settings::change("clock", ["24", "12"][i])).note("In the bar and every app of the suite")
}

fn language(bus: &mut Bus) -> Option<Row> {
    let said = bus.get(WORDS.0, WORDS.1, WORDS.0, "Locale").ok()?;
    let all: Vec<String> = said.items().iter().map(Value::text).collect();
    let now = std::env::var("LANG").ok().filter(|lang| !lang.is_empty()).or_else(|| all.iter().find_map(|one| one.strip_prefix("LANG=")).map(String::from))?;
    Some(Row::value("\u{E8C1}", "Programs speak", now.split('.').next().unwrap_or_default().replace('_', ", ")).note("The suite itself speaks English"))
}
