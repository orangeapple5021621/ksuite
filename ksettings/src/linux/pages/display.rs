//! Screens: how many pixels they have, how often they change, how large things are, and how bright they shine.

use super::{beyond, heed};
use crate::night;
use crate::rows::{percent, Group, Row};
use crate::screens::{self, Desk, Screen};
use kit::bus::Bus;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a new picture stays without a yes. Afterwards the old one comes back by itself.
const TRIAL: Duration = Duration::from_secs(12);
/// How the screens were before, and until when somebody can say that they like the new way.
static WAITING: Mutex<Option<(Desk, Instant)>> = Mutex::new(None);

const TURNS: [&str; 4] = ["Not at all", "A quarter to the left", "Upside down", "A quarter to the right"];

pub fn read() -> Vec<Group> {
    let more = ["systemsettings kcm_kscreen", "cinnamon-settings display", "gnome-control-center display", "xfce4-display-settings", "mate-display-properties", "nwg-displays", "wdisplays", "arandr"];
    let desk = screens::read().map(Arc::new);
    let mut groups: Vec<Group> = desk.iter().flat_map(|desk| (0..desk.screens.len()).map(|which| Group::new(desk.screens[which].name.as_str(), rows(desk, which)))).collect();
    if desk.is_none() {
        groups.push(Group::new("", vec![Row::value("\u{E7F4}", "This desktop keeps its screens to itself", "").note("There is no way known here to change them")]));
    }
    groups.push(Group::new("Light", brightness().into_iter().chain(night_light()).collect()));
    groups.push(Group::new("More", beyond("\u{E7F4}", "Where the screens stand, and everything else about them", &more).into_iter().collect()));
    groups
}

fn rows(desk: &Arc<Desk>, which: usize) -> Vec<Row> {
    let screen = &desk.screens[which];
    let now = screen.mode();
    let mut sizes: Vec<(i32, i32)> = screen.modes.iter().map(|mode| mode.size).collect();
    sizes.sort_by_key(|(w, h)| (-w, -h));
    sizes.dedup();
    // The fastest way to show a size is the one that people want.
    let fastest = |size: (i32, i32)| (0..screen.modes.len()).filter(|i| screen.modes[*i].size == size).max_by(|a, b| screen.modes[*a].rate.total_cmp(&screen.modes[*b].rate));
    let by_size: Vec<usize> = sizes.iter().filter_map(|size| fastest(*size)).collect();
    let mut rates: Vec<usize> = (0..screen.modes.len()).filter(|i| screen.modes[*i].size == now.size).collect();
    rates.sort_by(|a, b| screen.modes[*b].rate.total_cmp(&screen.modes[*a].rate));
    rates.dedup_by(|a, b| *a != screen.now && hertz(screen.modes[*a].rate) == hertz(screen.modes[*b].rate));
    let change = |how: Arc<dyn Fn(&mut Screen, usize) + Send + Sync>| {
        let desk = desk.clone();
        move |i: usize| try_out(&desk, desk.with(which, |screen| how(screen, i)))
    };
    let (modes, others) = (by_size.clone(), rates.clone());
    let mut rows = vec![
        Row::pick("\u{E7F4}", "Resolution", sizes.iter().map(|(w, h)| format!("{w} \u{d7} {h}")).collect(), sizes.iter().position(|size| *size == now.size).unwrap_or(0), change(Arc::new(move |screen, i| screen.now = modes[i]))),
        Row::pick("\u{E895}", "Refresh rate", rates.iter().map(|i| hertz(screen.modes[*i].rate)).collect(), rates.iter().position(|i| *i == screen.now).unwrap_or(0), change(Arc::new(move |screen, i| screen.now = others[i]))),
    ];
    if !screen.scales.is_empty() {
        let mut scales = screen.scales.clone();
        if !scales.iter().any(|scale| (scale - screen.scale).abs() < 0.01) {
            scales.push(screen.scale);
            scales.sort_by(f64::total_cmp);
        }
        let chosen = scales.iter().position(|scale| (scale - screen.scale).abs() < 0.01).unwrap_or(0);
        let words = scales.iter().map(|scale| format!("{:.0}%", scale * 100.0)).collect();
        rows.push(Row::pick("\u{E8D2}", "Size of text and apps", words, chosen, change(Arc::new(move |screen, i| screen.scale = scales[i]))));
    }
    rows.push(Row::pick("\u{E7AD}", "Turned", TURNS.map(String::from).to_vec(), screen.turned as usize % 4, change(Arc::new(|screen, i| screen.turned = i as u32))));
    if let Some((line, file)) = desk.stays_by(which) {
        rows.push(Row::link("\u{E74E}", "To have it stay", file.to_string_lossy()).note(format!("Hyprland forgets this when it reads its settings again. This line in them keeps it: {line}")));
    }
    rows
}

fn hertz(rate: f64) -> String {
    let rounded = (rate * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 0.06 { format!("{:.0} Hz", rounded.round()) } else { format!("{rounded} Hz") }
}

fn try_out(before: &Desk, after: Desk) {
    if heed(after.apply()).is_some() && !before.asks_itself() {
        *WAITING.lock().unwrap() = Some((before.clone(), Instant::now() + TRIAL));
    }
}

/// Seconds left to say yes to a new picture.
pub fn seconds_left() -> Option<u64> {
    WAITING.lock().unwrap().as_ref().map(|(_, until)| until.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000) as u64)
}

pub fn keep() {
    *WAITING.lock().unwrap() = None;
}

pub fn go_back() {
    let waiting = WAITING.lock().unwrap().take();
    if let Some((before, _)) = waiting {
        heed(before.apply());
    }
}

/// Only the screens of laptops tell the system.
fn brightness() -> Option<Row> {
    /// Lower than this nobody sees what to do about it.
    const DARKEST: f32 = 0.02;
    let light = std::fs::read_dir("/sys/class/backlight").ok()?.flatten().next()?;
    let number = |name: &str| std::fs::read_to_string(light.path().join(name)).ok()?.trim().parse::<u32>().ok();
    let (now, most, name) = (number("brightness")?, number("max_brightness").filter(|most| *most > 0)?, light.file_name().to_string_lossy().into_owned());
    Some(Row::level("\u{E793}", "Brightness", now as f32 / most as f32, percent, move |at| {
        let wanted = (at.max(DARKEST) * most as f32).round() as u32;
        heed(Bus::system().and_then(|mut bus| bus.ask("org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", &["backlight".into(), (&*name).into(), wanted.into()])));
    }))
}

fn night_light() -> Vec<Row> {
    let Some(now) = night::read() else { return Vec::new() };
    let span = (night::COOLEST - night::WARMEST) as f32;
    vec![
        Row::switch("\u{E708}", "Night light", now.on, move |on| night::write(night::Night { on, ..now })).note(if night::is_by_hand() { "Warmer colours, easier on the eyes" } else { "Warmer colours from the evening on, easier on the eyes" }),
        Row::level("\u{E706}", "How warm", night::COOLEST.saturating_sub(now.kelvin) as f32 / span, percent, move |at| night::write(night::Night { kelvin: night::COOLEST - (at * span) as u32, ..now })),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_written_as_people_know_them() {
        assert_eq!([59.9988, 164.99899, 59.94, 143.97, 74.973].map(hertz), ["60 Hz", "165 Hz", "59.94 Hz", "144 Hz", "75 Hz"].map(String::from));
    }
}
