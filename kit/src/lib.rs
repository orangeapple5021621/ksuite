//! Drawing, text, motion and windows shared by the suite. Everything renders on the
//! CPU, so no process has to load a graphics driver.

#[cfg(windows)]
pub mod act;
pub mod address;
#[cfg(windows)]
pub mod app;
#[cfg(windows)]
pub mod art;
#[cfg(windows)]
pub mod awake;
pub mod base64;
pub mod battery;
pub mod canvas;
#[cfg(windows)]
mod clicks;
pub mod clock;
#[cfg(windows)]
pub mod cpu;
pub mod crash;
pub mod dialog;
pub mod door;
pub mod dots;
#[cfg(windows)]
pub mod dress;
#[cfg(all(windows, feature = "fetch"))]
pub mod fetch;
#[cfg(windows)]
pub mod far;
pub mod folder;
#[cfg(windows)]
pub mod fonts;
#[cfg(windows)]
pub mod ghost;
pub mod gift;
#[cfg(windows)]
pub mod gpu;
#[cfg(windows)]
pub mod guest;
#[cfg(windows)]
pub mod hours;
pub mod hue;
#[cfg(windows)]
pub mod icon;
pub mod input;
#[cfg(windows)]
pub mod installed;
#[cfg(windows)]
pub mod link;
#[cfg(windows)]
mod letters;
#[cfg(not(windows))]
mod linux;
pub mod markup;
pub mod math;
pub mod menu;
pub mod motion;
pub mod mullvad;
#[cfg(windows)]
pub mod notices;
pub mod number;
pub mod own;
#[cfg(windows)]
pub mod pace;
#[cfg(windows)]
pub mod pages;
#[cfg(windows)]
pub mod panel;
#[cfg(windows)]
pub mod old;
pub mod paper;
pub mod places;
pub mod popup;
#[cfg(windows)]
pub mod program;
#[cfg(windows)]
pub mod registry;
pub mod scale;
pub mod settings;
#[cfg(any(windows, feature = "icons"))]
pub mod shelf;
#[cfg(windows)]
pub mod sight;
#[cfg(windows)]
mod signs;
pub mod slides;
#[cfg(all(windows, feature = "sound"))]
pub mod policy;
#[cfg(all(windows, feature = "sound"))]
pub mod sound;
#[cfg(all(windows, feature = "tape"))]
pub mod film;
#[cfg(feature = "tape")]
pub mod tape;
#[doc(hidden)]
pub mod spoil;
#[cfg(any(windows, feature = "icons"))]
mod squares;
#[cfg(windows)]
pub mod sqlite;
#[cfg(windows)]
pub mod startup;
#[cfg(windows)]
pub mod talk;
pub mod text;
pub mod theme;
#[cfg(all(windows, feature = "trust"))]
pub mod trust;
#[cfg(windows)]
pub mod veil;
#[cfg(all(windows, feature = "wall"))]
pub mod wall;
#[cfg(windows)]
pub mod turns;
pub mod view;
#[cfg(windows)]
pub mod window;

#[cfg(not(windows))]
pub use linux::places as homes;
#[cfg(not(windows))]
pub use linux::{act, awake, bin, bus, cpu, fonts, gpu, hours, hypr, ini, keep, kinds, mounts, notices, old, pages, sight, tap, tasks, turns, uri, window};
#[cfg(all(not(windows), feature = "fetch"))]
pub use linux::fetch;
#[cfg(all(not(windows), feature = "newer"))]
pub use linux::newer;
#[cfg(all(not(windows), feature = "pictures"))]
pub use linux::{glyphs, grab, outlines, pictures, sheets};
#[cfg(all(not(windows), feature = "icons"))]
pub use linux::{apps, defaults, ffmpeg, icon, looks, program, small, startup};
#[cfg(all(not(windows), feature = "sound"))]
pub use linux::{mixer, sound};
#[cfg(all(not(windows), feature = "tape"))]
pub use linux::songs;
#[cfg(not(windows))]
pub(crate) use linux::{clicks, letters};

pub use canvas::{rgb, rgba, Canvas, Color, Rect, Sprite};
pub use dialog::Dialog;
pub use input::Input;
pub use motion::{Magnet, Scroll, Shuffle, Spot, Spring, Stretch};
#[cfg(any(windows, feature = "icons"))]
pub use shelf::{Icon, Shelf};
pub use text::{Align, Style, Text};
pub use window::{Button, Event, Glass, Hit, View, Win};

use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Starts a program that goes its own way from then on.
pub fn begin(command: &mut std::process::Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    // On Linux somebody has to take note of its end.
    if cfg!(not(windows)) {
        std::thread::spawn(move || child.wait());
    }
    Ok(())
}

/// Another program of the suite, if it is installed.
pub fn sibling(name: &str) -> Option<String> {
    let name = if cfg!(windows) { name } else { name.trim_end_matches(".exe") };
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

/// The day that is, in steps of 100 ns since 1601, and for today the time. Nothing if it is not known.
pub fn date(stamp: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    if stamp == 0 {
        return String::new();
    }
    let [at, now] = [folder::moment(stamp), clock::now()].map(clock::local);
    if (at.wYear, at.wMonth, at.wDay) == (now.wYear, now.wMonth, now.wDay) {
        return format!("Today {:02}:{:02}", at.wHour, at.wMinute);
    }
    format!("{} {} {}", at.wDay, MONTHS[(at.wMonth as usize).clamp(1, 12) - 1], at.wYear)
}

/// Shows a file in its folder: in Files, or in what the desktop has for that.
#[cfg(not(windows))]
pub fn show_in_folder(path: &std::path::Path) {
    if let Some(files) = sibling("kfiles") {
        let _ = apps::launch(&[files, "--select".into(), path.to_string_lossy().into_owned()], None, window::front_pass("kfiles").as_deref());
        return;
    }
    ask_files("ShowItems", path);
}

/// Opens a file or an address with whatever is there for it.
#[cfg(windows)]
pub fn open(what: &str) {
    use windows::core::{w, HSTRING};
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
}

/// Opens a file or an address with whatever is there for it.
#[cfg(not(windows))]
pub fn open(what: &str) {
    use std::process::{Command, Stdio};
    let what = what.to_string();
    // Without a desktop that says otherwise, a folder goes to any program that once named itself for folders.
    if let Some(files) = sibling("kfiles").filter(|_| std::path::Path::new(&what).is_dir()) {
        let _ = apps::launch(&[files, what], None, window::front_pass("kfiles").as_deref());
        return;
    }
    let pass = window::front_pass("xdg-open");
    std::thread::spawn(move || {
        let mut command = Command::new("xdg-open");
        command.arg(&what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        command.envs(pass.into_iter().flat_map(|pass| [("XDG_ACTIVATION_TOKEN", pass.clone()), ("DESKTOP_STARTUP_ID", pass)]));
        let done = command.status();
        if done.is_ok() || !what.contains(':') {
            return;
        }
        // The desktop can do it as well, if it has the service for it.
        let ask = || bus::Bus::session()?.ask("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.OpenURI", "OpenURI", &["".into(), (&*what).into(), bus::Value::options([])]);
        let _ = ask();
    });
}

/// Has the program for files that the desktop brings along do something with one.
#[cfg(not(windows))]
pub fn ask_files(what: &'static str, path: &std::path::Path) {
    let link = uri::of_path(path);
    std::thread::spawn(move || {
        const MANAGER: &str = "org.freedesktop.FileManager1";
        let mut bus = bus::Bus::session()?;
        bus.ask(MANAGER, "/org/freedesktop/FileManager1", MANAGER, what, &[bus::Value::texts([&*link]), "".into()])
    });
}

/// Shows a file in its folder. Kcord may be installed without Files.
#[cfg(windows)]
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
