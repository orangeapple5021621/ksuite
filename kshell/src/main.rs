#![windows_subsystem = "windows"]

mod alarms;
mod bar;
mod battery;
mod clocks;
mod finder;
mod flyout;
mod hunt;
mod level;
mod notices;
mod parts;
mod roll;
mod start;
mod status;
mod tile;
mod vpn;
mod wallpaper;

#[cfg_attr(windows, path = "windows/apps.rs")]
#[cfg_attr(not(windows), path = "linux/apps.rs")]
mod apps;
#[cfg_attr(windows, path = "windows/entry.rs")]
#[cfg_attr(not(windows), path = "linux/entry.rs")]
mod entry;
#[cfg_attr(windows, path = "windows/reader.rs")]
#[cfg_attr(not(windows), path = "linux/reader.rs")]
mod reader;
#[cfg_attr(windows, path = "windows/tray.rs")]
#[cfg_attr(not(windows), path = "linux/tray.rs")]
mod tray;
#[cfg_attr(windows, path = "windows/volume.rs")]
#[cfg_attr(not(windows), path = "linux/volume.rs")]
mod volume;

#[cfg(not(windows))]
#[path = "linux/ground.rs"]
mod ground;
#[cfg(not(windows))]
#[path = "linux/keys.rs"]
mod keys;
#[cfg(not(windows))]
#[path = "linux/leave.rs"]
mod leave;
#[cfg(not(windows))]
#[path = "linux/menus.rs"]
mod menus;
#[cfg(not(windows))]
#[path = "linux/news.rs"]
mod news;
#[cfg(not(windows))]
#[path = "linux/players.rs"]
mod players;
#[cfg(not(windows))]
#[path = "linux/spaces.rs"]
mod spaces;

#[cfg(windows)]
mod adopt;
#[cfg(windows)]
mod arrivals;
#[cfg(windows)]
mod autostart;
#[cfg(windows)]
mod brush;
#[cfg(windows)]
mod claims;
#[cfg(windows)]
mod command;
#[cfg(windows)]
mod desk;
#[cfg(windows)]
mod dialogs;
#[cfg(windows)]
mod dictate;
#[cfg(windows)]
mod explorer;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod guarded;
#[cfg(windows)]
mod host;
#[cfg(windows)]
mod hush;
#[cfg(windows)]
mod index;
#[cfg(windows)]
mod insert;
#[cfg(windows)]
mod keys;
#[cfg(windows)]
mod lock;
#[cfg(windows)]
mod losses;
#[cfg(windows)]
mod newcomers;
#[cfg(windows)]
mod overview;
#[cfg(windows)]
mod quick;
#[cfg(windows)]
mod running;
#[cfg(windows)]
mod screens;
#[cfg(windows)]
mod shortcuts;
#[cfg(windows)]
mod snap;
#[cfg(windows)]
mod snips;
#[cfg(windows)]
mod spaces;
#[cfg(windows)]
mod switch;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod talk;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod thrift;
#[cfg(windows)]
mod usurp;
#[cfg(windows)]
mod warm;

#[cfg(windows)]
use entry::*;
#[cfg(not(windows))]
use entry::{restart, spawn};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Opens Start, or closes it.
pub const TAPPED: u32 = WM_APP + 1;
/// Shows a window once it has been moved into place.
pub const REVEAL: u32 = WM_APP + 3;
pub const QUIT: u32 = WM_APP + 4;
/// Something was installed or removed.
pub const CHANGED: u32 = WM_APP + 61;

fn main() {
    entry::main();
}
