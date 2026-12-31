//! A background that changes by itself. Settings says how, the bar sees to it.

use crate::registry::{number, set_number, set_text, text, USER};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const KEY: &str = r"Software\ksuite\Slides";
const FOLDER: &str = "Folder";
const EVERY: &str = "Every";
const SHUFFLED: &str = "Shuffled";
const CHANGED: &str = "Changed";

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
    let every = number(USER, KEY, EVERY).filter(|every| *every > 0)?;
    Some(Slides { folder: text(USER, KEY, FOLDER)?.into(), every, is_shuffled: number(USER, KEY, SHUFFLED) == Some(1) })
}

pub fn keep(slides: &Slides) {
    set_text(KEY, FOLDER, &slides.folder.to_string_lossy());
    set_number(KEY, SHUFFLED, slides.is_shuffled as u32);
    set_number(KEY, EVERY, slides.every);
}

pub fn stop() {
    if wish().is_some() {
        set_number(KEY, EVERY, 0);
    }
}

pub fn is_due() -> bool {
    // A clock that was set back must not hold it up.
    wish().is_some_and(|slides| number(USER, KEY, CHANGED).is_none_or(|last| this_minute().abs_diff(last) >= slides.every))
}

pub fn has_changed() {
    set_number(KEY, CHANGED, this_minute());
}

fn this_minute() -> u32 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| (time.as_secs() / 60) as u32)
}
