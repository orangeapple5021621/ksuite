//! The suite's own version. `ksetup` brings new ones and writes down how far it is.

use super::Page;
use crate::rows::{percent, Row};
use crate::worker;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use windows::core::{w, Owned};
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};

const GLYPH: &str = "\u{E74C}";
const OWN: &str = env!("CARGO_PKG_VERSION");
const NEWS: &str = "https://github.com/orangeapple5021621/ksuite/releases";

pub fn rows() -> Vec<Row> {
    let Some(program) = kit::sibling("ksetup.exe") else { return vec![no_updater()] };
    let comes_by_itself = kit::settings::Settings::load().text("updates") != "no";
    let is_busy = is_busy();
    if is_busy {
        follow();
    }
    let status = std::fs::read_to_string(kit::settings::folder().join(r"update\status.txt")).unwrap_or_default();
    let remover = program.clone();
    vec![
        now(&status, is_busy, comes_by_itself, move |when| {
            // It reads the settings itself, and ends when it is done.
            if Command::new(&program).args(["--renew", when]).spawn().is_ok() {
                follow();
            }
        }),
        Row::switch("\u{E895}", "Keep K Suite up to date", comes_by_itself, |on| kit::settings::change("updates", if on { "yes" } else { "no" }))
            .note("Asks GitHub every few hours, and says nothing about you"),
        Row::link("\u{E8A1}", "What is new", NEWS),
        Row::button("\u{E74D}", "Remove K Suite", "Uninstall", move || {
            // It waits until every window of the suite is closed, and this is one of them.
            if Command::new(&remover).arg("--uninstall").spawn().is_ok() {
                worker::close();
            }
        })
        .note("Shows what Windows gets back, and asks before it begins"),
    ]
}

/// Virus protection can take the updater, and nobody would notice that nothing new comes any more.
fn no_updater() -> Row {
    Row::link("\u{E7BA}", format!("K Suite {OWN} gets no updates"), NEWS)
        .note("Its updater, ksetup.exe, is missing. Most likely virus protection took it by mistake. Installing K Suite again brings it back, and your settings stay")
}

fn now(status: &str, is_busy: bool, comes_by_itself: bool, renew: impl Fn(&'static str) + Send + Sync + 'static) -> Row {
    let title = format!("K Suite {OWN}");
    let mut words = status.splitn(3, '|');
    let (what, version, part) = (words.next().unwrap_or_default(), words.next().unwrap_or_default(), words.next().unwrap_or_default());
    let button = |label, when: &'static str| Row::button(GLYPH, title.as_str(), label, move || renew(when));
    match what {
        "loading" if is_busy => {
            let part = part.parse().unwrap_or(0.0);
            Row::meter(GLYPH, format!("Fetching version {version}"), part, percent(part)).note("You can go on using the PC")
        }
        "installing" if is_busy => Row::value(GLYPH, title.as_str(), format!("Changing to version {version}\u{2026}")),
        "looking" if is_busy => Row::value(GLYPH, title.as_str(), "Looking for a new version\u{2026}"),
        "waits" if comes_by_itself => button("Update now", "now").note(format!("Version {version} comes by itself while you are away")),
        "waits" => button("Update now", "now").note(format!("Version {version} is there")),
        "open" => button("Update now", "now").note(format!("Close Tangerine, and version {version} can come")),
        "newest" => button("Look again", "look").note("This is the newest version"),
        "done" if parts(version) > parts(OWN) => button("Look again", "look").note(format!("Version {version} is installed. Open Settings again to see it")),
        "failed" => button("Try again", "look").note(version),
        _ => button("Look for updates", "look"),
    }
}

/// The numbers of a version, which compare as versions do.
fn parts(version: &str) -> Vec<u32> {
    version.split('.').map(|part| part.parse().unwrap_or(0)).collect()
}

fn is_busy() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\ksuite update")).map(|busy| Owned::new(busy)).is_ok() }
}

/// Reads the page again and again until nothing is going on any more.
fn follow() {
    static FOLLOWS: AtomicBool = AtomicBool::new(false);
    if FOLLOWS.swap(true, Relaxed) {
        return;
    }
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_millis(500));
            if !is_busy() {
                break;
            }
            worker::load(Page::Updates);
        }
        FOLLOWS.store(false, Relaxed);
        worker::load(Page::Updates);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Control;

    #[test]
    fn every_state_has_words() {
        let shown = |status: &str, is_busy| {
            let row = now(status, is_busy, true, |_| ());
            let label = match row.control {
                Control::Button(label) => label.to_string(),
                Control::Meter(full, note) => format!("{full} {note}"),
                Control::Value(value) => value,
                _ => panic!("{status}"),
            };
            (label, row.note)
        };
        assert_eq!(shown("", false).0, "Look for updates");
        assert_eq!(shown("loading|2.0.0|0.500", true).0, "0.5 50%");
        assert_eq!(shown("loading|2.0.0|0.500", false).0, "Look for updates");
        assert_eq!(shown("waits|2.0.0", false), ("Update now".into(), "Version 2.0.0 comes by itself while you are away".into()));
        assert_eq!(shown("failed|No line.", false), ("Try again".into(), "No line.".into()));
        assert_eq!(shown(&format!("done|{OWN}"), false), ("Look for updates".into(), String::new()));
        assert_eq!(shown("done|1.6.0", false).1, "");
        assert_eq!(shown("done|99.10.0", false).1, "Version 99.10.0 is installed. Open Settings again to see it");
    }
}
