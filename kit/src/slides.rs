//! A background that changes by itself. Settings says how, the bar sees to it.

use place::{number, set_number, set_text, text};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const FOLDER: &str = "Folder";
const EVERY: &str = "Every";
const SHUFFLED: &str = "Shuffled";
const CHANGED: &str = "Changed";

#[cfg(windows)]
mod place {
    use crate::registry;

    const KEY: &str = r"Software\ksuite\Slides";

    pub fn text(name: &str) -> Option<String> {
        registry::text(registry::USER, KEY, name)
    }

    pub fn set_text(name: &str, value: &str) {
        registry::set_text(KEY, name, value);
    }

    pub fn number(name: &str) -> Option<u32> {
        registry::number(registry::USER, KEY, name)
    }

    pub fn set_number(name: &str, value: u32) {
        registry::set_number(KEY, name, value);
    }
}

#[cfg(not(windows))]
mod place {
    use crate::keep;

    const FILE: &str = "slides";

    pub fn text(name: &str) -> Option<String> {
        keep::get(FILE, name)
    }

    pub fn set_text(name: &str, value: &str) {
        keep::set(FILE, name, Some(value));
    }

    pub fn number(name: &str) -> Option<u32> {
        text(name)?.parse().ok()
    }

    pub fn set_number(name: &str, value: u32) {
        set_text(name, &value.to_string());
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Slides {
    /// Where the pictures are, its folders included.
    pub folder: PathBuf,
    /// In minutes.
    pub every: u32,
    pub is_shuffled: bool,
}

/// Nothing while the background stays the same.
pub fn wish() -> Option<Slides> {
    let every = number(EVERY).filter(|every| *every > 0)?;
    Some(Slides { folder: text(FOLDER)?.into(), every, is_shuffled: number(SHUFFLED) == Some(1) })
}

pub fn keep(slides: &Slides) {
    set_text(FOLDER, &slides.folder.to_string_lossy());
    set_number(SHUFFLED, slides.is_shuffled as u32);
    set_number(EVERY, slides.every);
}

pub fn stop() {
    if wish().is_some() {
        set_number(EVERY, 0);
    }
}

pub fn is_due() -> bool {
    // A clock that was set back must not hold it up.
    wish().is_some_and(|slides| number(CHANGED).is_none_or(|last| this_minute().abs_diff(last) >= slides.every))
}

pub fn has_changed() {
    set_number(CHANGED, this_minute());
}

fn this_minute() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| (time.as_secs() / 60) as u32)
}
