//! Tells everything about one file.

use super::*;
use std::sync::Mutex;

static FILE: Mutex<String> = Mutex::new(String::new());

pub fn look_at(file: &str) {
    *FILE.lock().unwrap() = file.into();
}

pub fn choose(file: &str) {
    look_at(file);
    crate::worker::go(Page::Inside);
}

pub fn read() -> Vec<Group> {
    let file = FILE.lock().unwrap().clone();
    let mut first = vec![Row::button("\u{E8E5}", if file.is_empty() { "A file" } else { name(&file) }, "Choose", || if let Some(file) = crate::picker::ask(crate::picker::ALL) {
        look_at(&file);
    }).note(if file.is_empty() { "Programs, scripts, documents, shortcuts, packed files" } else { &file })];
    if file.is_empty() {
        return vec![Group::new("", first)];
    }
    let lines = hear(&["look", &file]);
    let of = |kind: &str| lines.iter().filter(|line| line[0] == kind && line.len() >= 3).cloned().collect::<Lines>();
    let (verdict, points) = (field(&lines, "verdict", 1), field(&lines, "verdict", 2));
    first.push(match verdict {
        "bad" => Row::value("\u{E7BA}", "Dangerous", format!("{points} of 100")),
        "odd" => Row::value("\u{E7BA}", "Odd", format!("{points} of 100")).note("Not enough to call it dangerous. Think of where you got it from"),
        "fine" => Row::value("\u{EA18}", "Nothing against it", format!("{points} of 100")),
        _ => Row::value("\u{E7BA}", "It cannot be read", ""),
    });
    if verdict == "bad" || verdict == "odd" {
        let away = file.clone();
        first.push(Row::careful("\u{E8B7}", "End it and put it away", "Put away", move || tell_as_admin(&["away", &away])));
    }
    let reasons = of("reason").into_iter().map(|line| Row::value("", line[2].clone(), line[1].clone())).collect();
    let facts = of("fact").into_iter().map(|line| if line[2].chars().count() > 40 { Row::value("", line[1].clone(), "").note(line[2].clone()) } else { Row::value("", line[1].clone(), line[2].clone()) }).collect();
    vec![Group::new("", first), Group::new("What speaks against it", reasons), Group::new("About it", facts)]
}
