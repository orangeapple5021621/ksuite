//! Batteries, and whether the PC is to be fast or to last.

use super::{beyond, heed};
use crate::rows::{percent, Group, Row};
use kit::bus::{Bus, Value};

const BATTERIES: &str = "org.freedesktop.UPower";
/// The service for it, which had another name before, and where that one is found.
const PROFILES: [(&str, &str); 2] = [("org.freedesktop.UPower.PowerProfiles", "/org/freedesktop/UPower/PowerProfiles"), ("net.hadess.PowerProfiles", "/net/hadess/PowerProfiles")];

pub fn read() -> Vec<Group> {
    let more = ["systemsettings kcm_powerdevilprofilesconfig", "cinnamon-settings power", "gnome-control-center power", "xfce4-power-manager-settings", "mate-power-preferences"];
    let Ok(mut bus) = Bus::system() else { return Vec::new() };
    let mut batteries = batteries(&mut bus);
    if batteries.is_empty() {
        batteries.push(plain_battery().unwrap_or_else(|| Row::value("\u{E945}", "This PC has no battery", "")));
    }
    vec![
        Group::new("", batteries),
        Group::new("Speed", profile(&mut bus).into_iter().collect()),
        Group::new("More", beyond("\u{E708}", "When the screen goes dark and the PC sleeps", &more).into_iter().collect()),
    ]
}

/// The PC's own ones, and those of mice, headphones and whatever else tells.
fn batteries(bus: &mut Bus) -> Vec<Row> {
    const MAINS: i64 = 1;
    let all = bus.ask(BATTERIES, "/org/freedesktop/UPower", BATTERIES, "EnumerateDevices", &[]).unwrap_or_default();
    let paths: Vec<String> = all.first().map(Value::items).unwrap_or_default().iter().map(Value::text).collect();
    paths.iter().filter_map(|path| {
        let about = bus.get_all(BATTERIES, path, "org.freedesktop.UPower.Device").ok()?;
        let (number, text) = (|name: &str| about.get(name).and_then(Value::as_int).unwrap_or(0), |name: &str| about.get(name).map(Value::text).unwrap_or_default());
        if number("Type") == MAINS || !about.get("IsPresent").is_some_and(Value::is_on) {
            return None;
        }
        let is_own = about.get("PowerSupply").is_some_and(Value::is_on);
        let full = about.get("Percentage").and_then(Value::as_real).unwrap_or(0.0) as f32 / 100.0;
        let name = if is_own { "Battery".into() } else { Some(text("Model")).filter(|name| !name.is_empty()).unwrap_or_else(|| "Another device".into()) };
        let mut note = vec![state(number("State"), number("TimeToEmpty"), number("TimeToFull"))];
        if let Some(health) = about.get("Capacity").and_then(Value::as_real).filter(|health| is_own && *health > 0.0) {
            note.push(format!("holds {health:.0}% of what it held when it was new"));
        }
        Some(Row::meter("\u{E83E}", name, full, percent(full)).note(note.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")))
    }).collect()
}

/// What the kernel tells where nothing else does, as on a small Hyprland.
fn plain_battery() -> Option<Row> {
    let battery = kit::battery::read()?;
    let full = battery.full as f32 / 100.0;
    Some(Row::meter(battery.sign(), "Battery", full, percent(full)).note(if battery.is_plugged_in { "Plugged in" } else { "" }))
}

fn state(state: i64, to_empty: i64, to_full: i64) -> String {
    let long = |seconds: i64| match (seconds / 3600, seconds % 3600 / 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    };
    match state {
        1 if to_full > 0 => format!("Full in {}", long(to_full)),
        1 => "Charging".into(),
        2 if to_empty > 0 => format!("Lasts {} more", long(to_empty)),
        3 => "Empty".into(),
        4 => "Full".into(),
        5 => "Plugged in, not charging".into(),
        _ => String::new(),
    }
}

fn profile(bus: &mut Bus) -> Option<Row> {
    let (name, path) = PROFILES.into_iter().find(|(name, path)| bus.get(name, path, name, "ActiveProfile").is_ok())?;
    let now = bus.get(name, path, name, "ActiveProfile").ok()?.text();
    let all = bus.get(name, path, name, "Profiles").ok()?;
    let ids: Vec<String> = all.items().iter().filter_map(|one| one.get("Profile").map(Value::text)).collect();
    let words = |id: &String| match id.as_str() {
        "power-saver" => "Saving".into(),
        "balanced" => "Balanced".into(),
        "performance" => "Fast".into(),
        other => other.to_string(),
    };
    let chosen = ids.iter().position(|id| *id == now)?;
    let held = bus.get(name, path, name, "PerformanceDegraded").map(|why| why.text()).unwrap_or_default();
    let note = match &*held {
        "" => "",
        "lap-detected" => "Slower for now, because the PC lies on a lap",
        "high-operating-temperature" => "Slower for now, because the PC is hot",
        _ => "Slower for now",
    };
    Some(Row::pick("\u{EC4A}", "Power mode", ids.iter().map(words).collect(), chosen, move |i| {
        heed(Bus::system().and_then(|mut bus| {
            bus.may_ask = true;
            bus.set(name, path, name, "ActiveProfile", (&*ids[i]).into())
        }));
    }).note(note))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_battery_says_how_long_it_lasts() {
        assert_eq!(state(2, 5400, 0), "Lasts 1 h 30 min more");
        assert_eq!((state(1, 0, 900), state(1, 0, 0), state(4, 0, 0), state(0, 0, 0)), ("Full in 15 min".into(), "Charging".into(), "Full".into(), String::new()));
    }
}
