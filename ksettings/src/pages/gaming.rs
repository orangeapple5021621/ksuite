//! What Windows does while a game runs, and which graphics card a program uses.

use crate::admin;
use crate::picker;
use crate::rows::{Group, Row};
use kit::registry::{forget, number, set_number, set_text, text, values, USER};
use std::path::Path;

const BAR: &str = r"Software\Microsoft\GameBar";
const RECORDER: &str = r"Software\Microsoft\Windows\CurrentVersion\GameDVR";
const STORE: &str = r"System\GameConfigStore";
const CHOICES: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
/// The value that holds for every game; those of single programs are named after their files.
const ALL: &str = "DirectXUserGlobalSettings";
const CARD: &str = "GpuPreference";

pub fn read() -> Vec<Group> {
    let mode = number(USER, BAR, "AutoGameModeEnabled") != Some(0);
    let records = number(USER, STORE, "GameDVR_Enabled") != Some(0) && number(USER, RECORDER, "AppCaptureEnabled") != Some(0);
    let mut rows = vec![
        Row::switch("\u{E7FC}", "Game Mode", mode, |on| {
            set_number(BAR, "AutoGameModeEnabled", on as u32);
            set_number(BAR, "AllowAutoGameMode", on as u32);
        }).note("Games come first, updates and other work wait"),
        Row::switch("\u{E7C8}", "Record games in the background", records, |on| {
            set_number(STORE, "GameDVR_Enabled", on as u32);
            set_number(RECORDER, "AppCaptureEnabled", on as u32);
        }).note("Costs frames, even when nothing is saved"),
        option("\u{E737}", "Fast picture in a window", "SwapEffectUpgradeEnable").note("Older games in a window react as fast as in full screen"),
        option("\u{E916}", "Changing refresh rate in a window", "VRROptimizeEnable").note("For screens with G-Sync or FreeSync"),
        option("\u{E706}", "Turn normal games into HDR", "AutoHDREnable").note("Only while HDR is on"),
    ];
    if let Some(now) = admin::number("gpu scheduling") {
        rows.push(Row::switch("\u{E950}", "Graphics card plans its own work", now == 2, |on| {
            admin::set_number("gpu scheduling", 1 + on as u32);
        }).note("Less delay on newer cards. Counts after a restart"));
    }

    let mut programs: Vec<Row> = values(USER, CHOICES).into_iter().filter(|name| name.contains(['\\', '!'])).map(program).collect();
    programs.push(Row::button("\u{E710}", "Add a program", "Choose", || {
        if let Some(path) = picker::ask(picker::PROGRAMS) {
            set_text(CHOICES, &path, &with("", CARD, "2"));
        }
    }).note("Matters on PCs with two graphics cards, such as laptops"));
    vec![Group::new("While you play", rows), Group::new("Graphics card for a program", programs)]
}

fn option(glyph: &'static str, title: &str, name: &'static str) -> Row {
    let on = value(&text(USER, CHOICES, ALL).unwrap_or_default(), name) == Some("1");
    Row::switch(glyph, title, on, move |on| {
        let all = text(USER, CHOICES, ALL).unwrap_or_default();
        set_text(CHOICES, ALL, &with(&all, name, if on { "1" } else { "0" }));
    })
}

fn program(path: String) -> Row {
    let now = text(USER, CHOICES, &path).unwrap_or_default();
    let chosen = value(&now, CARD).and_then(|card| card.parse().ok()).unwrap_or(0usize).min(2);
    let name = Path::new(&path).file_stem().map_or(path.clone(), |name| name.to_string_lossy().into_owned());
    let options = ["Automatic", "Saves power", "Fastest", "Remove from the list"].map(String::from).to_vec();
    let key = path.clone();
    Row::pick("\u{E7FC}", name, options, chosen, move |i| match i {
        3 => forget(CHOICES, &key),
        i => set_text(CHOICES, &key, &with(&now, CARD, &i.to_string())),
    }).icon(path)
}

/// One of the settings in a text such as `A=1;B=0;`.
fn value<'a>(all: &'a str, name: &str) -> Option<&'a str> {
    all.split(';').filter_map(|part| part.split_once('=')).find(|(found, _)| *found == name).map(|(_, value)| value)
}

fn with(all: &str, name: &str, value: &str) -> String {
    let others = all.split(';').filter(|part| !part.is_empty() && part.split_once('=').is_none_or(|(found, _)| found != name));
    others.map(|part| format!("{part};")).collect::<String>() + &format!("{name}={value};")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_setting_changes_and_the_others_stay() {
        assert_eq!(value("A=1;B=0;", "B"), Some("0"));
        assert_eq!(value("AB=1;", "B"), None);
        assert_eq!(with("A=1;B=0;C=3;", "B", "1"), "A=1;C=3;B=1;");
        assert_eq!(with("", "A", "0"), "A=0;");
    }
}
