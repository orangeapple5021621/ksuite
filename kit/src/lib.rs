//! Drawing, text, motion and windows shared by the suite. Everything renders on the
//! CPU, so no process has to load a graphics driver.

pub mod act;
pub mod address;
pub mod app;
pub mod art;
pub mod base64;
pub mod canvas;
pub mod clock;
pub mod cpu;
pub mod crash;
pub mod dialog;
pub mod door;
pub mod dots;
pub mod dress;
#[cfg(feature = "fetch")]
pub mod fetch;
pub mod far;
pub mod folder;
pub mod fonts;
pub mod ghost;
pub mod gift;
pub mod gpu;
pub mod guest;
pub mod hue;
pub mod icon;
pub mod input;
pub mod installed;
pub mod link;
pub mod markup;
pub mod math;
pub mod menu;
pub mod motion;
pub mod mullvad;
pub mod notices;
pub mod number;
pub mod own;
pub mod pace;
pub mod pages;
pub mod panel;
pub mod paper;
pub mod places;
pub mod popup;
pub mod program;
pub mod registry;
pub mod scale;
pub mod settings;
pub mod shelf;
pub mod sight;
pub mod slides;
#[cfg(feature = "sound")]
pub mod policy;
#[cfg(feature = "sound")]
pub mod sound;
#[cfg(feature = "tape")]
pub mod film;
#[cfg(feature = "tape")]
pub mod tape;
#[doc(hidden)]
pub mod spoil;
pub mod sqlite;
pub mod startup;
pub mod talk;
pub mod text;
pub mod theme;
#[cfg(feature = "trust")]
pub mod trust;
pub mod veil;
#[cfg(feature = "wall")]
pub mod wall;
pub mod window;

pub use canvas::{rgb, rgba, Canvas, Color, Rect, Sprite};
pub use dialog::Dialog;
pub use input::Input;
pub use motion::{Magnet, Scroll, Shuffle, Spot, Spring, Stretch};
pub use shelf::{Icon, Shelf};
pub use text::{Align, Style, Text};
pub use window::{Button, Event, Glass, Hit, View, Win};

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Another program of the suite, if it is installed.
pub fn sibling(name: &str) -> Option<String> {
    let beside = std::env::current_exe().ok()?.with_file_name(name);
    // Task Manager and Notepad also have a copy in Program Files, for Windows to start.
    let path = [beside, settings::folder().join(name)].into_iter().find(|path| path.exists())?;
    Some(path.to_string_lossy().into_owned())
}

/// Asks about all of these at the same time and answers in their order. None stands for what has not said anything by
/// `limit`: a folder on a network drive that is switched off can take 20 seconds.
pub fn in_time<T: Send + 'static, R: Send + 'static>(limit: Duration, all: impl IntoIterator<Item = T>, work: fn(T) -> R) -> impl Iterator<Item = Option<R>> {
    let until = Instant::now() + limit;
    let asked: Vec<Receiver<R>> = all.into_iter().map(|one| {
        let (say, heard) = channel();
        std::thread::spawn(move || say.send(work(one)));
        heard
    }).collect();
    asked.into_iter().map(move |heard| heard.recv_timeout(until.saturating_duration_since(Instant::now())).ok())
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

/// How long something runs: `0:42`, or `1:02:05`.
pub fn length(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// The day that is, in steps of 100 ns since 1601, and for today the time.
pub fn date(stamp: u64) -> String {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let stamp = FILETIME { dwLowDateTime: stamp as u32, dwHighDateTime: (stamp >> 32) as u32 };
    let (mut utc, mut at) = Default::default();
    if unsafe { FileTimeToSystemTime(&stamp, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut at)) }.is_err() {
        return String::new();
    }
    let now = unsafe { GetLocalTime() };
    if (at.wYear, at.wMonth, at.wDay) == (now.wYear, now.wMonth, now.wDay) {
        return format!("Today {:02}:{:02}", at.wHour, at.wMinute);
    }
    format!("{} {} {}", at.wDay, MONTHS[(at.wMonth as usize).clamp(1, 12) - 1], at.wYear)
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
    use std::time::{Duration, Instant};

    #[test]
    fn nobody_waits_for_the_slow_ones() {
        let start = Instant::now();
        let slow = |wait: u64| {
            std::thread::sleep(Duration::from_millis(wait));
            wait
        };
        let heard: Vec<_> = super::in_time(Duration::from_millis(400), [0, 5000, 30, 6000, 1], slow).collect();
        assert_eq!(heard, [Some(0), None, Some(30), None, Some(1)]);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn amounts_read_well() {
        assert_eq!([512, 1500, 20 << 30].map(super::amount), ["512 bytes", "1.46 KB", "20.0 GB"]);
    }
}
