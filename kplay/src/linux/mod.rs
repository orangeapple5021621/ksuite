//! Playing without Windows: songs are unpacked here, and everything else by `ffmpeg`.

mod deck;
mod engine;
mod film;
mod probe;
mod remote;
mod stretch;
mod tags;

pub use engine::Engine;
pub use tags::read;

use crate::files;
use kit::{Canvas, Win};
use std::path::Path;

pub const WITHOUT: &str = "There is no sound server";

pub fn begin() {
    kit::small::covers_with(tags::cover);
}

/// Why something does not play.
pub fn why(path: &Path) -> &'static str {
    match kit::ffmpeg::find("ffmpeg") {
        _ if files::is_written(path) || files::is_on_disc(path) => "This kind of music can only be played on Windows so far",
        Some(_) => "This cannot be played. The file is damaged, or of a kind that ffmpeg does not know.",
        None if files::is_song(path) => "This cannot be played. The file is damaged, or it needs ffmpeg, which is not installed.",
        None => "Films need the program ffmpeg, which is not installed",
    }
}

/// Shows everything about a file.
pub fn about(path: &Path) {
    kit::ask_files("ShowItemProperties", path);
}

/// Lies on a film. It is drawn into the same picture.
pub struct Sheet;

impl Sheet {
    pub fn new(_: Win) -> windows::core::Result<Self> {
        Ok(Self)
    }

    pub fn show(&self, c: &mut Canvas, sheet: &Canvas, (x, y): (i32, i32), opacity: f32) {
        c.pixels_over(sheet.pixels(), sheet.real_size().0, x, y, opacity);
    }

    pub fn hide(&self) {}
}
