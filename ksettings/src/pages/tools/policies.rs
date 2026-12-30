//! Every rule that Windows and its programs can be given, instead of `gpedit.msc`. Windows Home has them, too.

use super::{complain, registry, List};
use crate::pages::Page;
use crate::policy::{book, Book, Kind, Part, Rule, State, BETWEEN};
use crate::regfile::Step;
use crate::rows::{Group, Row};
use crate::worker;
use std::sync::Mutex;
use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};

const FOUND: usize = 200;
/// How long a program may take to hear about a change, in milliseconds.
const PATIENCE: u32 = 200;
const STATES: [&str; 3] = ["Not set", "On", "Off"];

static LIST: List = List::new();
/// The group that is shown, and the rule in it.
static SHOWN: Mutex<(Option<String>, Option<usize>)> = Mutex::new((None, None));

pub fn read() -> Vec<Group> {
    let book = book();
    if book.rules.is_empty() {
        return vec![Group::new("", vec![Row::value("\u{E9F9}", "Windows does not have its list of rules", "").note("It should be in Windows\\PolicyDefinitions")])];
    }
    let (place, rule) = SHOWN.lock().unwrap().clone();
    if let Some(rule) = rule.and_then(|at| book.rules.get(at)) {
        return about(rule);
    }
    let mut groups = vec![Group::new("", top(book, place.as_deref()))];
    if LIST.is_searched() {
        groups.push(found(book));
        return groups;
    }
    let mut places: Vec<_> = book.places.iter().filter(|other| other.above.as_deref().filter(|above| book.place(above).is_some()) == place.as_deref()).collect();
    places.sort_by_key(|place| place.name.to_lowercase());
    let places: Vec<Row> = places.into_iter().map(|place| {
        let id = place.id.clone();
        Row::fold("\u{E8B7}", place.name.clone(), false, move || *SHOWN.lock().unwrap() = (Some(id.clone()), None))
    }).collect();
    if !places.is_empty() {
        groups.push(Group::new("", places));
    }
    let rules = |fits: &dyn Fn(&Rule) -> bool| sorted(book, book.rules.iter().enumerate().filter(|(_, rule)| fits(rule)).map(|(at, _)| at).collect());
    let (title, rows) = match &place {
        Some(id) => ("Rules", rules(&|rule| rule.place == *id)),
        None => ("Set now", rules(&|rule| rule.state() != State::Unset)),
    };
    if !rows.is_empty() {
        groups.push(Group::new(title, rows));
    }
    groups
}

/// Shows one rule.
pub fn show(rule: usize) {
    *SHOWN.lock().unwrap() = (book().rules.get(rule).map(|rule| rule.place.clone()), Some(rule));
    worker::go(Page::Policies);
}

pub fn state_of(rule: &Rule) -> &'static str {
    STATES[rule.state() as usize]
}

fn top(book: &Book, place: Option<&str>) -> Vec<Row> {
    let mut rows = vec![LIST.search("Any words")];
    if let Some(place) = place.and_then(|id| book.place(id)) {
        let above = place.above.clone().filter(|above| book.place(above).is_some());
        rows.insert(0, Row::button("\u{E74A}", place.name.clone(), "One up", move || *SHOWN.lock().unwrap() = (above.clone(), None)));
    }
    rows
}

fn found(book: &Book) -> Group {
    let mut hits: Vec<usize> = book.rules.iter().enumerate().filter(|(_, rule)| LIST.fits(&rule.name)).map(|(at, _)| at).collect();
    // The words of the explanations only help when no name has them.
    if hits.is_empty() {
        hits = book.rules.iter().enumerate().filter(|(_, rule)| LIST.fits(&rule.about)).map(|(at, _)| at).collect();
    }
    let count = hits.len();
    hits.truncate(FOUND);
    let title = match count {
        0 => return Group::new("", vec![Row::value("", "No rule has these words", "")]),
        1..=FOUND => format!("Found, {count}"),
        _ => format!("The first {FOUND} of {count}"),
    };
    Group::new(title, sorted(book, hits))
}

fn sorted(book: &Book, mut rules: Vec<usize>) -> Vec<Row> {
    rules.sort_by_key(|at| book.rules[*at].name.to_lowercase());
    rules.into_iter().map(|at| {
        let rule = &book.rules[at];
        let row = Row::fold("\u{E8A5}", rule.name.clone(), false, move || SHOWN.lock().unwrap().1 = Some(at));
        let place = book.place(&rule.place).map_or("", |place| place.name.as_str());
        match rule.state() {
            State::Unset => row.note(if LIST.is_searched() { place } else { "" }),
            _ => row.note(format!("{}  \u{B7}  {place}", state_of(rule))),
        }
    }).collect()
}

fn about(rule: &'static Rule) -> Vec<Group> {
    let state = rule.state();
    let mut rows = vec![Row::button("\u{E74A}", rule.name.clone(), "Back", || SHOWN.lock().unwrap().1 = None).note(if rule.is_for_user { "For you alone" } else { "For everybody on this PC" })];
    if rule.is_only_parts() {
        rows.push(Row::value("", "It is", state_of(rule)).note("On as soon as something is filled in below"));
        if state == State::On {
            rows.push(Row::button("", "Do without it", "Clear", || do_all(rule.steps(State::Unset))));
        }
    } else {
        let count = if rule.can_be_off() || state == State::Off { 3 } else { 2 };
        let states = [State::Unset, State::On, State::Off];
        rows.push(Row::pick("", "It is", STATES[..count].iter().map(|name| name.to_string()).collect(), state as usize, move |to| do_all(rule.steps(states[to]))));
    }
    let mut groups = vec![Group::new("", rows)];
    if !rule.parts.is_empty() && (state == State::On || rule.is_only_parts()) {
        groups.push(Group::new("Its settings", rule.parts.iter().map(|part| part_row(rule, part)).collect()));
    }
    let mut words: Vec<Row> = Vec::new();
    if !rule.about.is_empty() {
        words.push(Row::value("", "What it does", "").note(rule.about.clone()));
    }
    if !rule.needs.is_empty() {
        words.push(Row::value("", "Works on", "").note(rule.needs.clone()));
    }
    groups.push(Group::new("In Windows' own words", words));
    groups
}

fn part_row(rule: &'static Rule, part: &'static Part) -> Row {
    let label = part.label.clone();
    match &part.kind {
        Kind::Switch { .. } => Row::switch("", label, rule.is_on(part), move |on| do_all(rule.switch(part, on))),
        Kind::Choice { all, .. } => {
            let mut names: Vec<String> = all.iter().map(|(name, _)| name.clone()).collect();
            let chosen = rule.chosen(part).unwrap_or_else(|| {
                names.push("Nothing chosen".into());
                names.len() - 1
            });
            Row::pick("", label, names, chosen, move |which| do_all(rule.choose(part, which)))
        }
        kind => {
            let note = match kind {
                Kind::Number { least, most, .. } => format!("From {least} to {most}"),
                Kind::List { has_names: true, .. } => format!("Name = text, and {BETWEEN} between several"),
                Kind::List { .. } | Kind::Lines => format!("With {BETWEEN} between several"),
                _ => String::new(),
            };
            Row::field("", label, rule.text(part), "Nothing", move |text| match rule.write(part, text) {
                Some(steps) => do_all(steps),
                None => complain("That does not fit here"),
            }).note(note)
        }
    }
}

fn do_all(steps: Vec<Step>) {
    if registry::change(steps) {
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("Policy").as_ptr() as isize), SMTO_ABORTIFHUNG, PATIENCE, None) };
    }
}
