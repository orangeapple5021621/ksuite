//! How a program is started: with which rights, and as which Windows it sees this one.

use crate::rows::{Group, Row};
use kit::registry::{forget, set_text, text, USER};
use std::path::Path;

/// Where Windows looks for that, by the path of the program.
const LAYERS: &str = r"Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers";

const ADMIN: &str = "RUNASADMIN";
const PLAIN_SCREEN: &str = "DISABLEDXMAXIMIZEDWINDOWEDMODE";
const SMALL: &str = "640X480";
const SHARPNESS: [(&str, &str); 4] = [("As it was made", ""), ("By itself", "HIGHDPIAWARE"), ("By Windows", "DPIUNAWARE"), ("By Windows, with sharp text", "GDIDPISCALING DPIUNAWARE")];
const WINDOWS: [(&str, &str); 7] = [
    ("This Windows", ""),
    ("Windows 8", "WIN8RTM"),
    ("Windows 7", "WIN7RTM"),
    ("Windows Vista", "VISTASP2"),
    ("Windows XP", "WINXPSP3"),
    ("Windows 98", "WIN98"),
    ("Windows 95", "WIN95"),
];
const COLOURS: [(&str, &str); 3] = [("All", ""), ("65,536", "16BITCOLOR"), ("256", "256COLOR")];

pub fn group(path: &Path) -> Option<Group> {
    let program = path.extension().filter(|ending| ending.eq_ignore_ascii_case("exe")).map(|_| path.to_string_lossy().into_owned())?;
    let words = read(&program);
    let has = |word: &str| words.iter().any(|known| known == word);
    let switch = |glyph, title: &str, note: &str, on: bool, word: &'static str, when: bool| {
        let program = program.clone();
        Row::switch(glyph, title, on, move |on| change(&program, &[word], if on == when { word } else { "" })).note(note)
    };
    let pick = |glyph, title: &str, all: &'static [(&str, &str)]| {
        let program = program.clone();
        let chosen = all.iter().rposition(|(_, wanted)| wanted.split_whitespace().all(has)).unwrap_or(0);
        Row::pick(glyph, title, all.iter().map(|(name, _)| name.to_string()).collect(), chosen, move |i| {
            let others: Vec<&str> = all.iter().flat_map(|(_, words)| words.split_whitespace()).collect();
            change(&program, &others, all[i].1);
        })
    };
    Some(Group::new("When it runs", vec![
        switch("\u{EA18}", "As an administrator", "It may change everything on this PC, and asks each time", has(ADMIN), ADMIN, true),
        switch("\u{E7FC}", "Full-screen optimisation", "Off if a game stutters or flickers in full screen", !has(PLAIN_SCREEN), PLAIN_SCREEN, false),
        pick("\u{E799}", "Made larger on sharp screens", &SHARPNESS),
        pick("\u{E81C}", "Sees this Windows as", &WINDOWS).note("For old programs that do not start"),
        pick("\u{E790}", "Colours", &COLOURS),
        switch("\u{E73F}", "In 640 \u{D7} 480", "For very old games", has(SMALL), SMALL, true),
    ]))
}

fn read(program: &str) -> Vec<String> {
    text(USER, LAYERS, program).unwrap_or_default().split_whitespace().filter(|word| *word != "~").map(str::to_uppercase).collect()
}

/// Takes the words in `out` away and puts in others. What anybody else has set there stays.
fn change(program: &str, out: &[&str], put_in: &str) {
    let mut words = read(program);
    words.retain(|word| !out.contains(&word.as_str()));
    words.extend(put_in.split_whitespace().map(String::from));
    if words.is_empty() { forget(LAYERS, program) } else { set_text(LAYERS, program, &format!("~ {}", words.join(" "))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::{Change, Control};

    #[test]
    #[ignore = "writes to the registry"]
    fn a_program_keeps_what_others_have_set() {
        let program = r"C:\ksettings test\game.exe";
        set_text(LAYERS, program, "~ SOMETHINGELSE WIN7RTM");
        let row = |title: &str| group(Path::new(program)).unwrap().rows.into_iter().find(|row| row.title == title).unwrap();
        let act = |title: &str, change: Change| row(title).act.unwrap()(change);
        assert!(matches!(row("Sees this Windows as").control, Control::Pick { chosen: 2, .. }));
        act("As an administrator", Change::On(true));
        act("Full-screen optimisation", Change::On(false));
        act("Made larger on sharp screens", Change::Pick(3));
        assert!(matches!(row("Made larger on sharp screens").control, Control::Pick { chosen: 3, .. }));
        act("Made larger on sharp screens", Change::Pick(2));
        act("Sees this Windows as", Change::Pick(0));
        assert_eq!(text(USER, LAYERS, program).as_deref(), Some("~ SOMETHINGELSE RUNASADMIN DISABLEDXMAXIMIZEDWINDOWEDMODE DPIUNAWARE"));
        act("As an administrator", Change::On(false));
        act("Full-screen optimisation", Change::On(true));
        act("Made larger on sharp screens", Change::Pick(0));
        assert_eq!(text(USER, LAYERS, program).as_deref(), Some("~ SOMETHINGELSE"));
        forget(LAYERS, program);
        assert!(group(Path::new("a.txt")).is_none());
    }
}
