//! What is shown of files and folders, instead of "File Explorer Options".

use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use std::path::PathBuf;
use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const OWN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const RECENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer";

pub fn read() -> Vec<Group> {
    let flag = |glyph, title: &'static str, key: &'static str, name: &'static str, [on, off]: [u32; 2], usual: u32| {
        Row::switch(glyph, title, number(USER, key, name).unwrap_or(usual) == on, move |is_on| {
            set_number(key, name, if is_on { on } else { off });
            // Open windows look again.
            unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
        })
    };
    let shows_hidden = number(USER, OWN, "Hidden") == Some(1);
    vec![
        Group::new("In Files and in every window for opening and saving", vec![
            Row::switch("\u{E7B3}", "Show hidden files", shows_hidden, |on| {
                set_number(OWN, "Hidden", if on { 1 } else { 2 });
                show_in_files(on);
                unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
            }).note("Mostly settings of programs"),
        ]),
        Group::new("In windows of other programs", vec![
            flag("\u{E8A5}", "Show the endings of names", OWN, "HideFileExt", [0, 1], 1).note("Such as .txt or .exe. A picture that ends in .exe is none"),
            flag("\u{E72E}", "Show files that Windows needs", OWN, "ShowSuperHidden", [1, 0], 0).note("Better left alone"),
            flag("\u{E8B7}", "Open every folder in a program of its own", OWN, "SeparateProcess", [1, 0], 0).note("One that hangs then leaves the others alone"),
        ]),
        Group::new("What is remembered", vec![
            flag("\u{E81C}", "Files that you opened lately", RECENT, "ShowRecent", [1, 0], 1),
            flag("\u{E734}", "Folders that you open often", RECENT, "ShowFrequent", [1, 0], 1),
        ]),
    ]
}

/// Files keeps in one line how it looks. The second word is about hidden ones.
fn show_in_files(on: bool) {
    let file: PathBuf = kit::settings::folder().join("files.txt");
    let before = std::fs::read_to_string(&file).unwrap_or_default();
    let _ = std::fs::write(file, with_hidden(&before, on));
}

fn with_hidden(line: &str, on: bool) -> String {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    if words.is_empty() {
        words.push("list");
    }
    let word = if on { "hidden" } else { "visible" };
    match words.get_mut(1) {
        Some(second) => *second = word,
        None => words.push(word),
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_word_about_hidden_files_changes() {
        assert_eq!(with_hidden("grid visible name up 900 600", true), "grid hidden name up 900 600");
        assert_eq!(with_hidden("list hidden name up 900 600", false), "list visible name up 900 600");
        assert_eq!(with_hidden("", true), "list hidden");
    }
}
