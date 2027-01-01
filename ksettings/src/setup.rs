//! What `ksetup` does to Windows, as switches. It writes down what was there before, and that
//! record is what tells whether they are on.

use crate::rows::{Control, Row};
use std::path::PathBuf;

pub fn retired() -> Option<Row> {
    row("\u{E7B8}", "Retire Windows' own versions", "replace").map(|row| row.note("Its Start, search, notifications, Notepad, Paint and more"))
}

/// Windows' own Settings, Control Panel and consoles.
pub fn screens() -> Option<Row> {
    row("\u{E713}", "Remove Windows' own Settings", "screens").map(|row| row.note("And its Control Panel, consoles and small tools. Whatever opens them comes here"))
}

/// Our own guard. It works beside what Windows has for the same, which stays as it is.
pub fn guard() -> Option<Row> {
    row("\u{EA18}", "K Suite's guard", "protect").map(|row| row.note("Works beside Windows' own protection and changes nothing about it"))
}

/// The suite's own desktop and all that belongs to it, now and after every sign-in.
pub fn explorer() -> Option<Row> {
    let program = kit::sibling("kshell.exe")?;
    let now = kit::registry::string(kit::registry::USER, r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "Shell").unwrap_or_default();
    let is_on = now.to_lowercase().contains("kshell.exe");
    Some(Row::switch("\u{E7F4}", "Leave out Explorer", is_on, move |on| {
        let _ = std::process::Command::new(&program).args(["--desktop", if on { "on" } else { "off" }]).status();
    }).note("Your own desktop from sign-in on. The Store and other apps of its kind need Explorer"))
}

/// Settled when Explorer leaves, unless the administrator was not asked then or said no.
pub fn links() -> Option<Row> {
    let is_needed = explorer().is_some_and(|row| matches!(row.control, Control::Switch(true))) && !is_on("screens");
    is_needed.then(|| row("\u{E71B}", "Let programs open Settings", "links")).flatten().map(|row| row.note("Those that open Windows' own get stuck without Explorer"))
}

pub fn lean() -> Option<Row> {
    row("\u{EC4A}", "Keep Windows lean", "tune").map(|row| row.note("No reports to Microsoft, ads or background extras"))
}

pub fn cleared() -> Option<Row> {
    row("\u{E74D}", "Remove Windows' extra apps", "apps").map(|row| row.note("Edge, Xbox, ads, and what you never opened"))
}

/// The suite's own mouse pointers.
pub fn pointers() -> Option<Row> {
    let program = kit::sibling("ksetup.exe")?;
    let now = kit::registry::string(kit::registry::USER, r"Control Panel\Cursors", "Arrow").unwrap_or_default();
    let is_on = now.to_lowercase().contains(r"\ksuite\pointers\");
    Some(Row::switch("\u{E8B0}", "K Suite's pointers", is_on, move |on| {
        let _ = std::process::Command::new(&program).args(["--pointers", if on { "on" } else { "off" }]).status();
    }).note("Off brings back those from before"))
}

pub fn bare() -> Option<Row> {
    row("\u{E72E}", "Clear lock and sign-in screens", "signin").map(|row| row.note("No address, network button, notifications or widgets there"))
}

/// The effect that lets the Soundboard into the microphone.
pub fn soundboard() -> Option<Row> {
    row("\u{E720}", "Your mic can hear the Soundboard", "sound").map(|row| row.note("Without another program. Your voice stays as it is until you go live"))
}

/// Whether `ksetup` has written down what was there before.
pub fn is_on(part: &str) -> bool {
    std::env::var_os("ProgramFiles").is_some_and(|programs| PathBuf::from(programs).join(format!(r"K Suite\{part} before.txt")).exists())
}

fn row(glyph: &'static str, title: &str, part: &'static str) -> Option<Row> {
    let program = kit::sibling("ksetup.exe")?;
    Some(Row::switch(glyph, title, is_on(part), move |on| {
        let _ = std::process::Command::new(&program).args([format!("--{part}").as_str(), if on { "on" } else { "off" }]).status();
    }))
}
