//! Printing on Linux: pages are written as a PDF, which is what CUPS wants from programs, and what people keep.

mod desk;
mod ipp;
mod pages;
mod pdf;
mod pictures;
mod printer;

pub use desk::Desk;
pub use pictures::{open, pictures_in, sheet_size};

/// What others hand over whole sheets as.
pub const SHEET: &str = kit::sheets::ENDING;
// There is always the one that makes a PDF.
pub const OFF: &str = "";
pub const NOBODY: &str = "";

pub fn all() -> Option<Vec<String>> {
    Some(printer::all().into_iter().map(|printer| printer.can.name).collect())
}

pub fn begin() {}

pub fn with_com() {}
