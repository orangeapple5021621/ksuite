//! Everything that this program is started for on Linux.

use crate::{bar, flyout, ground, keys, level, news, notices, start, wallpaper, TAPPED};
use kit::Win;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST;

/// Tells the one that runs from everybody else.
const OWN: PCWSTR = w!("ksuite bar");

pub fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match arguments[..] {
        ["--thumbnails"] => _ = wallpaper::build(),
        ["--newer"] => news::look(),
        ["--wallpaper", choice] => wallpaper::apply(choice),
        ["--shot-bar", cursor, path] => bar::shot(cursor, path).unwrap(),
        ["--shot-flyout", kind, path] => flyout::shot(kind.parse().unwrap_or(0), bar::sample(), path).unwrap(),
        ["--shot", scene, over, path] => start::shot(scene, over == "window", path).unwrap(),
        ["--shot-level", path] => level::shot(path).unwrap(),
        ["--shot-notices", scene, path] => notices::shot(scene, path).unwrap(),
        ["--toggle"] => run("toggle"),
        ["--quit"] => _ = tell("quit"),
        [key @ ("--super" | "--print"), state @ ("on" | "off")] => {
            if !tell(&format!("{} {state}", &key[2..])) {
                keys::ALL.into_iter().filter(|one| keys::word(*one) == &key[2..]).for_each(|one| keys::remember(one, state == "on"));
            }
        }
        _ => run(""),
    }
}

/// Says something to the one that runs. False if there is none.
pub fn tell(word: &str) -> bool {
    kit::window::hand_over(OWN, word)
}

/// Runs the bar and Start. If they run already, those hear `word`.
fn run(word: &str) {
    if kit::window::hand_over(OWN, word) {
        return;
    }
    bury();
    kit::crash::recover(&[]);
    kit::window::init();
    if !kit::window::can_claim() {
        // GNOME on Wayland is such a one.
        eprintln!("This desktop does not let programs have a bar. Every other program of the suite works here.");
        return;
    }
    let Ok(menu) = Win::overlay("kshell start", WS_EX_TOPMOST, Box::new(start::Start::new())) else { return };
    menu.sign(OWN);
    menu.be_brief(true);
    let _bars = match bar::create(menu) {
        Ok(bars) => bars,
        Err(error) => return eprintln!("There is no bar: {error}"),
    };
    ground::follow();
    keys::follow(menu);
    spawn(&["--thumbnails"]);
    if word == "toggle" {
        menu.post(TAPPED, 0, 0);
    }
    kit::window::run();
}

/// This program, also after an update has put another one in its place.
pub fn own() -> PathBuf {
    let path = std::env::current_exe().unwrap_or_else(|_| "kshell".into());
    let plain = path.to_string_lossy().trim_end_matches(" (deleted)").to_string();
    plain.into()
}

/// Takes note of the end of what the copy before this one had started.
fn bury() {
    while let Ok(Some(_)) = rustix::process::wait(rustix::process::WaitOptions::NOHANG) {}
}

/// Whether a newer package has put another one in its place.
pub fn is_replaced() -> bool {
    std::env::current_exe().is_ok_and(|path| path.to_string_lossy().ends_with(" (deleted)")) && own().exists()
}

/// Becomes a new copy of this program, with whatever the settings say now.
pub fn restart() {
    let error = Command::new(own()).exec();
    eprintln!("The bar could not start again: {error}");
}

/// Runs a part of this program as one of its own, so that nothing it loads stays here.
pub fn spawn(arguments: &[&str]) {
    let _ = kit::begin(Command::new(own()).args(arguments).stdin(Stdio::null()).stdout(Stdio::null()));
}
