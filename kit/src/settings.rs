//! `settings.txt`: one `name = value` per line, shared by every program of the suite.

use crate::canvas::{rgb, Color};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::SystemTime;

#[cfg(windows)]
const DEFAULTS: &str = include_str!("settings.txt");
#[cfg(not(windows))]
const DEFAULTS: &str = include_str!("linux/settings.txt");

static ACCENT: AtomicU32 = AtomicU32::new(0xFF7A1A);

pub fn accent() -> Color {
    rgb(ACCENT.load(Relaxed))
}

/// Where a person's programs keep what belongs to them.
#[cfg(windows)]
fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
}

/// Where a person's programs keep what belongs to them.
#[cfg(not(windows))]
fn home() -> PathBuf {
    let own = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    own.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"))
}

/// The suite's folder for settings and caches.
pub fn folder() -> PathBuf {
    let folder = home().join("ksuite");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

pub fn path() -> PathBuf {
    folder().join("settings.txt")
}

/// Changes one value in the user's file and leaves everything else in it alone.
pub fn change(name: &str, value: &str) {
    let text = std::fs::read_to_string(path()).unwrap_or_else(|_| DEFAULTS.to_string());
    let new = changed(&text, name, value);
    // The bar starts afresh whenever the file is written.
    if new != text && std::fs::write(path(), new).is_ok() {
        crate::window::announce();
    }
}

fn changed(text: &str, name: &str, value: &str) -> String {
    let is_it = |line: &str| line.split_once('=').is_some_and(|(key, _)| key.trim().eq_ignore_ascii_case(name));
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let new = format!("{name} = {value}");
    match lines.iter_mut().rev().find(|line| is_it(line)) {
        Some(line) => *line = new,
        None => lines.push(new),
    }
    lines.join(end) + end
}

#[derive(Default)]
pub struct Settings {
    values: HashMap<String, String>,
    changed: Option<SystemTime>,
}

impl Settings {
    /// Reads the file, writing the commented defaults first if there is none.
    pub fn load() -> Self {
        let path = path();
        if !path.exists() {
            let _ = std::fs::write(&path, DEFAULTS);
        }
        let mut values = parse(DEFAULTS);
        values.extend(parse(&std::fs::read_to_string(&path).unwrap_or_default()));
        let settings = Self { values, changed: modified() };
        let dark = settings.text("mode").eq_ignore_ascii_case("dark");
        crate::theme::set_dark(dark);
        let accent = settings.color("accent", 0xFF7A1A);
        ACCENT.store(if dark { readable_on_black(accent) } else { accent }, Relaxed);
        settings
    }

    /// True once the file on disk is newer than what was loaded.
    pub fn is_stale(&self) -> bool {
        modified() != self.changed
    }

    pub fn text(&self, name: &str) -> &str {
        self.values.get(name).map_or("", String::as_str)
    }

    pub fn number(&self, name: &str, low: f32, high: f32) -> f32 {
        let default = || parse(DEFAULTS).get(name).and_then(|v| v.parse().ok()).unwrap_or(low);
        self.text(name).parse().unwrap_or_else(|_| default()).clamp(low, high)
    }

    pub fn words(&self, name: &str) -> Vec<String> {
        self.text(name).split_whitespace().map(str::to_lowercase).collect()
    }

    fn color(&self, name: &str, default: u32) -> u32 {
        u32::from_str_radix(self.text(name).trim_start_matches('#'), 16).map_or(default, |c| c & 0xFF_FFFF)
    }
}

/// Lifts a colour that would vanish on a black page, and keeps its hue.
fn readable_on_black(color: u32) -> u32 {
    const LEAST: u32 = 0x90;
    let channels = [16, 8, 0].map(|shift| color >> shift & 0xFF);
    match channels.into_iter().max() {
        Some(0) => LEAST * 0x01_01_01,
        Some(brightest) if brightest < LEAST => channels.iter().fold(0, |all, channel| all << 8 | channel * LEAST / brightest),
        _ => color,
    }
}

fn modified() -> Option<SystemTime> {
    std::fs::metadata(path()).and_then(|m| m.modified()).ok()
}

fn parse(text: &str) -> HashMap<String, String> {
    let lines = text.lines().map(str::trim).filter(|line| !line.starts_with(';'));
    lines.filter_map(|line| line.split_once('=')).map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changing_a_value_keeps_the_rest_of_the_file() {
        let text = "; accent = note\r\naccent = 111111\r\n\r\nclock = 24\r\n";
        assert_eq!(changed(text, "accent", "FF0000"), "; accent = note\r\naccent = FF0000\r\n\r\nclock = 24\r\n");
        assert_eq!(changed("clock = 24", "alt tab", "no"), "clock = 24\nalt tab = no\n");
    }

    #[test]
    fn dark_highlights_are_lifted_on_black() {
        assert_eq!([0xFF7A1A, 0x3A3A3C, 0x000000].map(readable_on_black), [0xFF7A1A, 0x8B8B90, 0x909090]);
    }

    #[test]
    fn bad_values_fall_back_to_the_defaults() {
        let values = parse("; note\nheight = tall\n accent=#112233 \nleft = Clock cpu");
        let settings = Settings { values, changed: None };
        assert_eq!(settings.number("height", 24.0, 80.0), 36.0);
        assert_eq!(settings.color("accent", 0), 0x112233);
        assert_eq!(settings.words("left"), ["clock", "cpu"]);
    }
}
