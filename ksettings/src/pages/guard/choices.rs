//! How the guard behaves.

use super::*;

const ACT: &[(&str, &str)] = &[("away", "Put it away"), ("stop", "Only stop it"), ("tell", "Only tell me")];
const ODD: &[(&str, &str)] = &[("tell", "Tell me"), ("away", "Put it away"), ("quiet", "Say nothing")];
const CARE: &[(&str, &str)] = &[("normal", "As usual"), ("strict", "Strict"), ("calm", "Only when sure")];
const DAILY: &[(&str, &str)] = &[("quick", "The usual places"), ("full", "Everything"), ("off", "Never")];
const HOUR: &[(&str, &str)] = &[("0", "0:00"), ("3", "3:00"), ("6", "6:00"), ("9", "9:00"), ("12", "12:00"), ("15", "15:00"), ("18", "18:00"), ("21", "21:00")];
const SPEED: &[(&str, &str)] = &[("quiet", "Unnoticed"), ("normal", "Half the PC"), ("fast", "As fast as it can")];

pub fn read() -> Vec<Group> {
    let state = hear(&["state"]);
    let mut groups = vec![
        Group::new("When something is found", vec![
            pick(&state, "\u{E7BA}", "Dangerous", "act", ACT).note("What was put away can come back"),
            pick(&state, "\u{E9CE}", "Odd", "odd", ODD),
            pick(&state, "\u{E9E9}", "How sure it has to be", "care", CARE).note("Strict finds more and is wrong more often"),
            switch(&state, "\u{E769}", "Unknown programs wait", "hold").note("They stand still for the moment that looking at them takes"),
        ]),
        Group::new("By itself", vec![
            pick(&state, "\u{E823}", "Look through every day", "daily", DAILY),
            pick(&state, "\u{E917}", "From", "hour", HOUR).note("Later if you are playing, or if the PC was off"),
            pick(&state, "\u{EC4A}", "How fast", "speed", SPEED),
            switch(&state, "\u{E8FF}", "Look behind every name", "deep").note("Also into pictures, films and texts, in case they are something else"),
        ]),
        Group::new("What it knows", rules(&state)),
    ];
    let mut skipped = vec![
        Row::button("\u{E710}", "A folder", "Choose", || if let Some(folder) = crate::picker::folder() { tell_as_admin(&["set", "skip", &folder]) }).note("For places where you build or keep such files yourself"),
        Row::field("\u{E710}", "An ending", "", "Such as *.log", |ending| if ending.starts_with("*.") && ending.len() > 2 { tell_as_admin(&["set", "skip", ending]) }),
    ];
    skipped.extend(entries(&state, "skip", "\u{E8B7}"));
    groups.push(Group::new("Nobody looks here", skipped));
    groups.push(Group::new("Brought back, so left alone", entries(&state, "allow", "\u{E8FB}")));
    groups
}

fn rules(state: &Lines) -> Vec<Row> {
    let edition = match field(state, "guard", 2) {
        "own" => "Not there yet",
        edition => edition,
    };
    vec![
        Row::button("\u{E896}", "Collection of known malware", if knows_little(state) { "Fetch" } else { "Look for a newer one" }, fetch).note(format!("YARA Forge  \u{B7}  {edition}")),
        switch(state, "\u{E895}", "Fetch it every day", "fetch"),
        Row::button("\u{E70F}", "Your own rules", "Use a file", || if let Some(file) = crate::picker::ask(crate::picker::RULES) { ask(&["guard rules", &file]) }).note("In the language of YARA, for whoever wants to look for something special"),
    ]
}

fn entries(state: &Lines, list: &'static str, glyph: &'static str) -> Vec<Row> {
    state.iter().filter(|line| line[0] == list && line.len() == 2).map(|line| {
        let entry = line[1].clone();
        Row::careful(glyph, entry.clone(), "Remove", move || match list {
            "skip" => tell(&["unset", list, &entry]),
            _ => tell_as_admin(&["unset", list, &entry]),
        })
    }).collect()
}
