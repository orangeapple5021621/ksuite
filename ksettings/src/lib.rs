//! Settings, the Control Panel and the properties of files: programs that share their pages.

#[cfg(windows)]
mod admin;
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod dates;
#[cfg(windows)]
#[path = "windows/entry.rs"]
mod entry;
#[cfg(not(windows))]
#[path = "linux/entry.rs"]
mod entry;
#[cfg(windows)]
mod glyph;
#[cfg(windows)]
mod night;
#[cfg(not(windows))]
#[path = "linux/night.rs"]
mod night;
#[cfg(windows)]
mod pages;
#[cfg(not(windows))]
#[path = "linux/pages/mod.rs"]
mod pages;
#[cfg(windows)]
mod picker;
#[cfg(windows)]
mod policy;
#[cfg(windows)]
mod radio;
#[cfg(windows)]
mod regfile;
// Some rows only stand on pages for Windows.
#[cfg_attr(not(windows), allow(dead_code))]
mod rows;
#[cfg(not(windows))]
#[path = "linux/screens/mod.rs"]
mod screens;
#[cfg(windows)]
mod setup;
#[cfg(all(windows, test))]
mod tried;
mod view;
#[cfg(windows)]
mod wifi;
#[cfg(windows)]
mod wmi;
mod worker;

#[cfg(windows)]
use entry::announce;
pub use entry::main;
use entry::open;

/// Which of the programs this is.
#[derive(Clone, Copy, PartialEq)]
pub enum Program {
    Settings,
    #[cfg(windows)]
    Panel,
    #[cfg(windows)]
    File,
}
