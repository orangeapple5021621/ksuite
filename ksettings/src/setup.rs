//! What `ksetup` does to Windows, as switches. It writes down what was there before, and that
//! record is what tells whether they are on.

use crate::rows::Row;
use std::path::PathBuf;

pub fn retired() -> Option<Row> {
    row("\u{E7B8}", "Retire Windows' own versions", "replace").map(|row| row.note("Its Start, search, notifications, Notepad, Paint and more"))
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

fn row(glyph: &'static str, title: &str, part: &'static str) -> Option<Row> {
    let program = kit::sibling("ksetup.exe")?;
    let record = PathBuf::from(std::env::var_os("ProgramFiles")?).join(format!(r"K Suite\{part} before.txt"));
    Some(Row::switch(glyph, title, record.exists(), move |on| {
        let _ = std::process::Command::new(&program).args([format!("--{part}").as_str(), if on { "on" } else { "off" }]).status();
    }))
}
