//! Drawing, text, motion and windows shared by the suite. Everything renders on the
//! CPU, so no process has to load a graphics driver.

pub mod act;
pub mod app;
pub mod art;
pub mod canvas;
pub mod cpu;
pub mod crash;
pub mod door;
#[cfg(feature = "fetch")]
pub mod fetch;
pub mod ghost;
pub mod gpu;
pub mod hue;
pub mod icon;
pub mod input;
pub mod menu;
pub mod motion;
pub mod mullvad;
pub mod notices;
pub mod own;
pub mod pace;
pub mod pages;
pub mod panel;
pub mod popup;
pub mod program;
pub mod registry;
pub mod scale;
pub mod settings;
pub mod shelf;
pub mod sight;
#[cfg(feature = "sound")]
pub mod policy;
#[cfg(feature = "sound")]
pub mod sound;
pub mod startup;
pub mod talk;
pub mod text;
pub mod theme;
pub mod window;

pub use canvas::{rgb, rgba, Canvas, Color, Rect, Sprite};
pub use input::Input;
pub use motion::{Magnet, Scroll, Shuffle, Spot, Spring, Stretch};
pub use shelf::{Icon, Shelf};
pub use text::{Align, Style, Text};
pub use window::{Button, Event, Glass, Hit, View, Win};

/// Another program of the suite, if it is installed.
pub fn sibling(name: &str) -> Option<String> {
    let beside = std::env::current_exe().ok()?.with_file_name(name);
    // Task Manager and Notepad also have a copy in Program Files, for Windows to start.
    let path = [beside, settings::folder().join(name)].into_iter().find(|path| path.exists())?;
    Some(path.to_string_lossy().into_owned())
}

/// How much that is, such as "1.46 KB".
pub fn amount(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = if unit == 0 || value >= 100.0 { 0 } else if value >= 10.0 { 1 } else { 2 };
    format!("{value:.digits$} {}", UNITS[unit])
}

/// Shows a file in its folder. Kcord may be installed without Files.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = match sibling("kfiles.exe") {
        Some(files) => std::process::Command::new(files).arg("--select").arg(path).spawn(),
        None => std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn(),
    };
}

#[cfg(test)]
mod tests {
    #[test]
    fn amounts_read_well() {
        assert_eq!([512, 1500, 20 << 30].map(super::amount), ["512 bytes", "1.46 KB", "20.0 GB"]);
    }
}
