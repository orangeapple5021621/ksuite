//! What the guard has seen and done.

use super::*;
use crate::pages::tools::List;

static LIST: List = List::new();
const MOST: usize = 80;

pub fn read() -> Vec<Group> {
    let mut all: Lines = hear(&["events", "0"]).into_iter().filter(|event| event.len() == 6 && event[2] != "cleared").collect();
    all.reverse();
    all.retain(|event| LIST.fits(&event[3..].join(" ")));
    let (loud, quiet): (Lines, Lines) = all.into_iter().partition(|event| ["bad", "script", "locking", "ask", "off"].contains(&event[2].as_str()));
    let rows = |events: Lines| events.into_iter().take(MOST).flat_map(one).collect::<Vec<Row>>();
    let mut loud = rows(loud);
    if loud.is_empty() {
        loud.push(Row::value("\u{EA18}", "Nothing dangerous", ""));
    }
    vec![
        Group::new("", vec![LIST.search("A file or a word"), Row::careful("\u{E74D}", "Forget all of it", "Forget", || tell_as_admin(&["clear"]))]),
        Group::new("Dangerous", loud),
        Group::new("Also seen", rows(quiet)),
    ]
}

fn one(event: Vec<String>) -> Vec<Row> {
    let glyph = match event[2].as_str() {
        "bad" | "script" | "locking" => "\u{E7BA}",
        "ask" => "\u{E774}",
        "change" | "noted" => "\u{E823}",
        "scan" => "\u{E721}",
        _ => "\u{E946}",
    };
    LIST.entry(&event[0], glyph, event[3].clone(), when(&event[1]), || {
        let mut rows = Vec::new();
        if !event[4].is_empty() {
            rows.push(Row::value("", event[4].clone(), ""));
        }
        let about = event[5].clone();
        if about.contains(":\\") {
            rows.push(Row::value("", about.clone(), ""));
        }
        rows.extend(match event[2].as_str() {
            "ask" => vec![wall::may(about, "", "")],
            "bad" if std::path::Path::new(&about).exists() => vec![Row::careful("", "It still lies there", "Put away", move || tell_as_admin(&["away", &about]))],
            "bad" => vec![Row::inside("", "Get it back, or delete it for good", Page::Kept)],
            "change" | "noted" => vec![Row::careful("", "Do not let it start by itself", "Take out", move || tell_as_admin(&["unhook", &about]))],
            "locking" => {
                let other = about.clone();
                vec![
                    Row::careful("", "End it", "End", move || tell(&["held", &about, "end"])),
                    Row::careful("", "Let it go on", "Go on", move || tell_as_admin(&["held", &other, "go"])),
                ]
            }
            _ => Vec::new(),
        });
        rows
    })
}
