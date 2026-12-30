//! What the snipping tool does by itself. Its settings are lines of `name = value`, which it writes too.

use crate::picker;
use crate::rows::Row;
use kit::registry::{number, set_number, USER};
use std::path::PathBuf;

const KEYBOARD: &str = r"Control Panel\Keyboard";
const PRINT: &str = "PrintScreenKeyForSnippingEnabled";
const SPEEDS: [&str; 3] = ["30", "60", "120"];

pub fn rows() -> Vec<Row> {
    if kit::sibling("ksnip.exe").is_none() {
        return Vec::new();
    }
    let text = std::fs::read_to_string(path()).unwrap_or_default();
    let switch = |glyph, title: &str, name: &'static str, usual| Row::switch(glyph, title, value(&text, name).map_or(usual, |word| word == "on"), move |on| keep(name, if on { "on" } else { "off" }));
    let speed = value(&text, "speed").and_then(|now| SPEEDS.iter().position(|speed| *speed == now)).unwrap_or(1);
    let folder = value(&text, "folder").filter(|folder| !folder.is_empty()).map(String::from);
    let mut place = Row::button("\u{E8B7}", "Folder for pictures", "Choose", || picker::folder().iter().for_each(|folder| keep("folder", folder)));
    place = place.note(folder.clone().unwrap_or_else(|| "Screenshots, in your pictures".into()));
    let mut rows = vec![
        Row::switch("\u{E8C6}", "Print Screen takes a part of the screen", number(USER, KEYBOARD, PRINT) != Some(0), |on| set_number(KEYBOARD, PRINT, on as u32)).note("Win+Shift+S always does. Win+Shift+R films, Win+Shift+T copies text"),
        switch("\u{E74E}", "Save every picture", "saves", true),
        switch("\u{E8C8}", "Copy every picture", "copies", true),
        place,
    ];
    rows.extend(folder.map(|_| Row::button("\u{E7A7}", "Use the usual folder again", "Reset", || keep("folder", ""))));
    rows.extend([
        Row::pick("\u{E714}", "Pictures a second in films", SPEEDS.map(String::from).to_vec(), speed, |i| keep("speed", SPEEDS[i])),
        switch("\u{E767}", "Films with the sound of the PC", "sound", true),
        switch("\u{E720}", "Films with your microphone", "microphone", false),
    ]);
    rows
}

fn path() -> PathBuf {
    kit::settings::folder().join("snip.txt")
}

fn value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().filter_map(|line| line.split_once('=')).find(|(own, _)| own.trim() == name).map(|(_, value)| value.trim())
}

fn keep(name: &str, value: &str) {
    let _ = std::fs::write(path(), changed(&std::fs::read_to_string(path()).unwrap_or_default(), name, value));
}

fn changed(text: &str, name: &str, value: &str) -> String {
    let others = text.lines().filter(|line| line.split_once('=').is_none_or(|(own, _)| own.trim() != name));
    others.map(|line| format!("{line}\n")).collect::<String>() + &format!("{name} = {value}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_changes_and_the_others_stay() {
        let text = "saves = on\nspeed = 60\nfolder = \n";
        let new = changed(text, "speed", "120");
        assert_eq!((value(&new, "speed"), value(&new, "saves"), value(&new, "folder"), value(&new, "delay")), (Some("120"), Some("on"), Some(""), None));
        assert_eq!(new.lines().count(), 3);
        assert_eq!(changed("", "copies", "off"), "copies = off\n");
    }
}
