//! What happens when a stick, a card or a disc is put in, instead of "AutoPlay".

use crate::rows::{Group, Row};
use kit::registry::{self, set_number, set_text, MACHINE, USER};
use windows::core::HSTRING;
use windows::Win32::UI::Shell::SHLoadIndirectString;

const OWN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers";
const OFF: &str = "DisableAutoplay";
const ASKS: &str = "MSPromptEachTime";
/// What can be put in, its sign, and Windows' names for it.
const KINDS: [(&str, &str, &[&str]); 9] = [
    ("Sticks and drives", "\u{E88E}", &["StorageOnArrival", "UnknownContentOnArrival"]),
    ("Pictures", "\u{E91B}", &["ShowPicturesOnArrival"]),
    ("Videos", "\u{E714}", &["PlayVideoFilesOnArrival"]),
    ("Music", "\u{E8D6}", &["PlayMusicFilesOnArrival"]),
    ("Music discs", "\u{E958}", &["PlayCDAudioOnArrival"]),
    ("DVDs", "\u{E958}", &["PlayDVDMovieOnArrival"]),
    ("Blu-ray discs", "\u{E958}", &["PlayBluRayOnArrival"]),
    ("Empty discs", "\u{E958}", &["HandleCDBurningOnArrival", "HandleDVDBurningOnArrival", "HandleBDBurningOnArrival"]),
    ("Phones and cameras", "\u{E8EA}", &["WPD\\ImageSource", "VideoCameraArrival"]),
];
/// These are only told apart where somebody asks for it.
const CONTENTS: [&str; 3] = ["Pictures", "Videos", "Music"];
const ALWAYS: [(&str, &str); 3] = [(ASKS, "Ask me"), ("MSOpenFolder", "Open it in Files"), ("MSTakeNoAction", "Nothing")];

pub fn read() -> Vec<Group> {
    let is_on = registry::number(USER, OWN, OFF) != Some(1);
    let mut groups = vec![Group::new("", vec![
        Row::switch("\u{E88E}", "Do something when a device is put in", is_on, |on| set_number(OWN, OFF, !on as u32)).note("Programs on it never start by themselves, whatever is chosen"),
    ])];
    if is_on {
        groups.push(Group::new("What to do", KINDS.iter().map(kind).collect()));
    }
    groups
}

fn kind((name, glyph, events): &'static (&str, &str, &[&str])) -> Row {
    let like_others = CONTENTS.contains(name).then_some(("", "As for every drive"));
    let mut all: Vec<(String, String)> = like_others.iter().chain(&ALWAYS).map(|(id, name)| (id.to_string(), name.to_string())).collect();
    for event in *events {
        for id in registry::values(MACHINE, &format!(r"{OWN}\EventHandlers\{event}")) {
            if !id.starts_with("MS") && !all.iter().any(|(own, _)| *own == id) {
                all.extend(words(&id).map(|words| (id, words)));
            }
        }
    }
    let now = events.iter().find_map(|event| registry::text(USER, &format!(r"{OWN}\UserChosenExecuteHandlers\{event}"), "")).filter(|now| !now.is_empty());
    let chosen = now.map_or(Some(0), |now| all.iter().position(|(id, _)| *id == now));
    let mut names: Vec<String> = all.iter().map(|(_, name)| name.clone()).collect();
    names.extend(chosen.is_none().then(|| "Something else".to_string()));
    let chosen = chosen.unwrap_or(all.len());
    Row::pick(glyph, *name, names, chosen, move |i| if let Some((id, _)) = all.get(i) {
        for event in *events {
            for place in ["UserChosenExecuteHandlers", "EventHandlersDefaultSelection"] {
                set_text(&format!(r"{OWN}\{place}\{event}"), "", id);
            }
        }
    })
}

/// What a program says that it does, and its name.
fn words(id: &str) -> Option<String> {
    let read = |name: &str| registry::text(MACHINE, &format!(r"{OWN}\Handlers\{id}"), name).map(|text| translated(&text)).filter(|text| !text.is_empty());
    let does = read("Action")?;
    Some(read("Provider").map_or(does.clone(), |who| format!("{does}, {who}")))
}

fn translated(text: &str) -> String {
    if !text.starts_with('@') {
        return text.into();
    }
    let mut words = [0u16; 260];
    let done = unsafe { SHLoadIndirectString(&HSTRING::from(text), &mut words, None) };
    if done.is_ok() { String::from_utf16_lossy(words.split(|unit| *unit == 0).next().unwrap_or_default()) } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Control;

    #[test]
    fn every_kind_offers_at_least_the_usual() {
        for row in KINDS.iter().map(kind) {
            let Control::Pick { options, chosen } = row.control else { panic!("{}", row.title) };
            assert!(options.len() >= ALWAYS.len() && chosen < options.len() && options.iter().all(|option| !option.starts_with('@')), "{options:?}");
        }
    }
}
