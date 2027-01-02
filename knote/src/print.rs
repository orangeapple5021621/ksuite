//! Hands texts to the suite's own printing.

use crate::document::Document;
use std::path::Path;
use std::process::Command;

/// Returns what went wrong, if anything did.
pub fn print(document: &Document, name: &str, font: &str) -> Option<&'static str> {
    let folder = std::env::temp_dir().join("K Suite print");
    let file = folder.join(format!("{}.txt", std::process::id()));
    let text = document.lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>().join("\n");
    match std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&file, text)) {
        Ok(()) => start(&["--once", "--name", name, "--font", font], &file),
        Err(_) => Some("It could not be printed"),
    }
}

/// Prints without showing the text here.
pub fn file(path: &Path) -> Option<&'static str> {
    start(&[], path)
}

fn start(how: &[&str], file: &Path) -> Option<&'static str> {
    let Some(program) = kit::sibling("kprint.exe") else { return Some("The part of K Suite that prints is missing") };
    kit::begin(Command::new(program).args(how).arg(file)).err().map(|_| "It could not be printed")
}
