//! Warmer colours in the evening, as far as the desktop has something for that.

use kit::bus::Bus;
use kit::looks::{is_desktop, said};
use kit::{homes, hypr, ini};
use std::process::{Command, Stdio};

/// In kelvin: the light of a candle is warmer than the first, and the last is that of day.
pub const WARMEST: u32 = 2500;
pub const COOLEST: u32 = 6500;
const USUAL: u32 = 4500;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Night {
    pub on: bool,
    pub kelvin: u32,
}

/// The settings of GNOME, and those that Cinnamon made from them.
const PARTS: [(&str, &str); 2] = [("GNOME", "org.gnome.settings-daemon.plugins.color"), ("X-Cinnamon", "org.cinnamon.settings-daemon.plugins.color")];
const NAMES: [&str; 2] = ["night-light-enabled", "night-light-temperature"];
/// Where Plasma keeps it.
const PLASMA: &str = "NightColor";

fn part() -> Option<&'static str> {
    PARTS.iter().find(|(desktop, _)| is_desktop(desktop)).map(|(_, part)| *part)
}

fn setting(words: &[&str]) -> Option<String> {
    told("gsettings", words)
}

/// Hyprland has a helper for it, which only its own program can reach.
fn helper(words: &[&str]) -> Option<String> {
    told("hyprctl", &[&["hyprsunset"], words].concat())
}

fn told(program: &str, words: &[&str]) -> Option<String> {
    let done = Command::new(program).args(words).stderr(Stdio::null()).output().ok()?;
    done.status.success().then(|| String::from_utf8_lossy(&done.stdout).trim().to_string())
}

/// Whether somebody has to switch it off in the morning.
pub fn is_by_hand() -> bool {
    hypr::is_here()
}

pub fn read() -> Option<Night> {
    if is_desktop("KDE") {
        let file = [homes::config().join("kwinrc")];
        let value = |name: &str| said(&file, PLASMA, name);
        return Some(Night { on: value("Active").as_deref() == Some("true"), kelvin: value("NightTemperature").and_then(|kelvin| kelvin.parse().ok()).unwrap_or(USUAL) });
    }
    if let Some(part) = part() {
        let on = setting(&["get", part, NAMES[0]])? == "true";
        let kelvin = setting(&["get", part, NAMES[1]])?.rsplit(' ').next()?.parse().ok()?;
        return Some(Night { on, kelvin });
    }
    let kelvin: u32 = hypr::is_here().then(|| helper(&["temperature"])).flatten()?.parse().ok()?;
    let is_day = kelvin >= COOLEST - 500;
    Some(Night { on: !is_day, kelvin: if is_day { USUAL } else { kelvin } })
}

pub fn write(night: Night) {
    let (on, kelvin) = (night.on.to_string(), night.kelvin.to_string());
    if is_desktop("KDE") {
        let file = homes::config().join("kwinrc");
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let text = ini::with(&ini::with(&text, PLASMA, "Active", Some(&on)), PLASMA, "NightTemperature", Some(&kelvin));
        if std::fs::write(&file, text).is_ok() {
            let _ = Bus::session().and_then(|mut bus| bus.ask("org.kde.KWin", "/KWin", "org.kde.KWin", "reconfigure", &[]));
        }
    } else if let Some(part) = part() {
        setting(&["set", part, NAMES[0], &on]);
        setting(&["set", part, NAMES[1], &kelvin]);
    } else {
        let words = if night.on { vec!["temperature", &*kelvin] } else { vec!["identity"] };
        helper(&words);
    }
}
