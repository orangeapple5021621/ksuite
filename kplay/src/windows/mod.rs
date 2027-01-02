//! Playing with Windows' own player.

mod disc;
mod engine;
mod feed;
pub mod midi;
mod synth;
mod tags;

pub use engine::Engine;
pub use tags::read;

use kit::veil::Veil;
use kit::{Canvas, Win};
use std::path::Path;
use std::process::Command;

pub const WITHOUT: &str = "This Windows has no media features. They can be added in Settings, under Optional features.";
pub fn begin() {}

/// Why something does not play.
pub fn why(_: &Path) -> &'static str {
    "This cannot be played. The file is damaged, or Windows has nothing that can unpack it."
}

/// Shows everything about a file.
pub fn about(path: &Path) {
    let _ = kit::sibling("ksettings.exe").map(|settings| kit::begin(Command::new(settings).arg("--file").arg(path)));
}

/// Lies on a film that the graphics card paints.
pub struct Sheet(Veil);

impl Sheet {
    pub fn new(win: Win) -> windows::core::Result<Self> {
        Veil::new(win).map(Self)
    }

    pub fn show(&self, _: &mut Canvas, sheet: &Canvas, at: (i32, i32), opacity: f32) {
        self.0.show(sheet, at, opacity);
    }

    pub fn hide(&self) {
        self.0.hide();
    }
}
