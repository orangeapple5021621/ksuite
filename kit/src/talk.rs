//! A PC that keeps still while somebody shows something on it. Settings says what belongs to that, the bar sees to it.

use crate::registry::{number, set_number, USER};

pub const KEY: &str = r"Software\ksuite\Talk";

/// What else happens during a talk; that the PC stays awake goes without saying.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Wishes {
    pub is_quiet: bool,
    /// Whether the desktop turns plain black.
    pub is_plain: bool,
    /// How loud it gets, from 0 to 100.
    pub volume: Option<u32>,
}

const SAME: u32 = 101;

pub fn is_on() -> bool {
    number(USER, KEY, "On") == Some(1)
}

pub fn set_on(on: bool) {
    set_number(KEY, "On", on as u32);
}

pub fn wishes() -> Wishes {
    Wishes {
        is_quiet: number(USER, KEY, "Quiet") != Some(0),
        is_plain: number(USER, KEY, "Plain") == Some(1),
        volume: number(USER, KEY, "Volume").filter(|volume| *volume < SAME),
    }
}

pub fn wish(new: Wishes) {
    set_number(KEY, "Quiet", new.is_quiet as u32);
    set_number(KEY, "Plain", new.is_plain as u32);
    set_number(KEY, "Volume", new.volume.unwrap_or(SAME));
}
