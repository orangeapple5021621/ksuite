//! Drawing, text, motion and windows shared by the suite. Everything renders on the
//! CPU, so no process has to load a graphics driver.

pub mod act;
pub mod app;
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

/// Shows a file in its folder. Kcord may be installed without Files.
pub fn show_in_folder(path: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    let _ = match sibling("kfiles.exe") {
        Some(files) => std::process::Command::new(files).arg("--select").arg(path).spawn(),
        None => std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", path.display())).spawn(),
    };
}
