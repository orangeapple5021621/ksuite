//! Printing with what Windows brings along: its printers, its own way to draw on them, and its pictures.

mod desk;
mod pages;
mod printer;
mod work;

pub use desk::Desk;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED};
pub use work::{open, pictures_in, sheet_size};

/// What others hand over whole sheets as.
pub const SHEET: &str = "emf";
pub const OFF: &str = "Printing is switched off. Start \u{201C}Print Spooler\u{201D} in Settings > Tools > Services.";
pub const NOBODY: &str = "No printer on this PC. Settings > Devices adds one.";

/// The printers of this PC. Nothing if Windows' print service is off.
pub fn all() -> Option<Vec<String>> {
    printer::all().ok()
}

/// What the thread with the window needs.
pub fn begin() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
}

/// A thread that reads pictures has to say so first.
pub fn with_com() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}
