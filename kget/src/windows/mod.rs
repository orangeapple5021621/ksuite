//! Programs as Windows has them: from the list that `winget` uses, with the installers of their makers.

pub mod catalogue;
pub mod known;
mod names;
pub mod offer;
mod portable;
pub mod store;
pub mod there;
mod version;
pub mod work;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

/// Answers what the list of installed programs asks for. Returns whether it did.
pub fn serves(words: &[&str]) -> bool {
    match words {
        ["--remove", id] => portable::take_away(id),
        ["--remove", id, "--quietly"] => std::process::exit(portable::remove(id).is_err() as i32),
        _ => return false,
    }
    true
}

/// What brings further lists along. Here there is only one.
pub const ADDS_MORE: &str = "none";

/// For `Shelf`: what programs look like that have no icon of their own.
pub fn picture_of_programs() -> String {
    kit::art::name(("imageres.dll", 87), 56.0)
}

/// What every thread does first.
pub fn begin() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}
