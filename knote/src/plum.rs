//! Brings along the notes from Microsoft's Sticky Notes. They are copied, and stay there as they are.

use crate::stick::{folder, Stick, COLOURS};
use kit::sqlite::Database;
use std::path::PathBuf;

/// Written once they were looked for, so notes that were thrown away don't come back.
const DONE: &str = "brought";

fn theirs() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Packages\Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe\LocalState\plum.sqlite")
}

pub fn bring() {
    let done = folder().join(DONE);
    if done.exists() || std::fs::create_dir_all(folder()).is_err() {
        return;
    }
    for (i, (text, colour)) in read(&theirs().to_string_lossy()).into_iter().enumerate() {
        let mut note = Stick::new(colour);
        // Made at the same moment, they still need names of their own.
        note.id += &format!("{i:03}");
        note.is_open = false;
        if note.keep_text(&text).is_ok() {
            note.keep_look();
        }
    }
    let _ = std::fs::write(done, "");
}

/// The text and the colour of each, the oldest first.
fn read(file: &str) -> Vec<(String, usize)> {
    if !std::path::Path::new(file).exists() {
        return Vec::new();
    }
    let notes = Database::open(file).and_then(|notes| notes.ask("SELECT Text, Theme FROM Note WHERE DeletedAt IS NULL ORDER BY CreatedAt", |row| (plain(&row.text(0)), row.text(1))));
    let colour = |theme: &str| COLOURS.iter().position(|(name, ..)| *name == theme).unwrap_or(if matches!(theme, "Gray" | "Charcoal") { COLOURS.len() - 1 } else { 0 });
    notes.unwrap_or_default().into_iter().filter(|(text, _)| !text.trim().is_empty()).map(|(text, theme)| (text, colour(&theme))).collect()
}

/// Their text without its marks: every line starts with an id, and `\b` and the like say how letters look.
fn plain(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let line = line.strip_prefix("\\id=").map_or(line, |rest| rest.split_once(' ').map_or("", |(_, text)| text));
        let (mut plain, mut rest) = (String::new(), line);
        while let Some((before, after)) = rest.split_once('\\') {
            plain += before;
            if let Some(after) = after.strip_prefix('\\') {
                plain.push('\\');
                rest = after;
                continue;
            }
            // A mark ends with one space, which belongs to it.
            let end = after.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(after.len());
            rest = after[end..].strip_prefix(' ').unwrap_or(&after[end..]);
        }
        plain + rest
    });
    lines.collect::<Vec<_>>().join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_left_out() {
        let text = "\\id=0b1c-22 Milk and \\b bread\\b0 \n\\id=9 \n\\id=7f-1 C:\\\\Users \\i now\\i0 !";
        assert_eq!(plain(text), "Milk and bread\r\n\r\nC:\\Users now!");
        assert_eq!(plain("no marks"), "no marks");
    }

    /// `PLUM` names a database that was made for this.
    #[test]
    #[ignore]
    fn their_notes_are_read() {
        let notes = read(&std::env::var("PLUM").unwrap());
        assert_eq!(notes, [("Buy milk\r\nand bread".to_string(), 0), ("Call Sam".to_string(), 4), ("Grey one".to_string(), 6)]);
    }
}
