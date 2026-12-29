//! What lies under the hood of Windows. Each of these has a page of its own, reached from the page "Tools".

pub mod devices;
pub mod services;
pub mod tasks;

use super::{Page, TOOLS};
use crate::admin;
use crate::rows::{Group, Row};
use std::sync::Mutex;

/// Why the last change did not work, until the page is read again.
static TROUBLE: Mutex<&str> = Mutex::new("");

pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (page, name, glyph, about, group) in TOOLS {
        let row = Row::inside(glyph, name, page).note(about);
        match groups.iter_mut().find(|known| known.title == group) {
            Some(known) => known.rows.push(row),
            None => groups.push(Group::new(group, vec![row])),
        }
    }
    groups
}

/// Has a change made with administrator rights and remembers if it did not work.
pub fn ask(arguments: &[&str]) {
    if !admin::ask(arguments) {
        *TROUBLE.lock().unwrap() = "That did not work, or it was not allowed";
    }
}

/// Puts what went wrong above a page, once.
pub fn with_trouble(mut groups: Vec<Group>) -> Vec<Group> {
    let trouble = std::mem::take(&mut *TROUBLE.lock().unwrap());
    if !trouble.is_empty() {
        groups.insert(0, Group::new("", vec![Row::value("\u{E7BA}", trouble, "")]));
    }
    groups
}

/// A long list that can be searched and shows more about one entry at a time.
pub struct List {
    open: Mutex<String>,
    sought: Mutex<String>,
}

impl List {
    pub const fn new() -> Self {
        Self { open: Mutex::new(String::new()), sought: Mutex::new(String::new()) }
    }

    pub fn search(&'static self, hint: &'static str) -> Row {
        Row::field("\u{E721}", "Find", self.sought.lock().unwrap().clone(), hint, |text| *self.sought.lock().unwrap() = text.to_lowercase())
    }

    /// Whether an entry with these words is among what is looked for.
    pub fn fits(&self, words: &str) -> bool {
        let (sought, words) = (self.sought.lock().unwrap(), words.to_lowercase());
        sought.split_whitespace().all(|part| words.contains(part))
    }

    pub fn is_open(&self, id: &str) -> bool {
        *self.open.lock().unwrap() == id
    }

    /// An entry, and below it what `more` tells while it is open.
    pub fn entry(&'static self, id: &str, glyph: &'static str, title: impl Into<String>, note: impl Into<String>, more: impl FnOnce() -> Vec<Row>) -> Vec<Row> {
        let is_open = self.is_open(id);
        let id = id.to_string();
        let mut rows = vec![Row::fold(glyph, title, is_open, move || {
            let mut open = self.open.lock().unwrap();
            *open = if *open == id { String::new() } else { id.clone() };
        }).note(note)];
        if is_open {
            rows.extend(more());
        }
        rows
    }
}

/// What the copy with administrator rights does.
pub fn run(arguments: &[&str]) -> bool {
    match arguments {
        ["service", name, what] => services::set(name, what),
        ["task", path, what] => tasks::set(path, what).is_ok(),
        ["new task", name, program, when] => tasks::add(name, program, when).is_ok(),
        ["device", id, what] => devices::set(id, what),
        ["drivers from", folder] => devices::take_from(folder),
        ["look for devices"] => admin::quietly("pnputil.exe", &["/scan-devices"]),
        _ => false,
    }
}

pub fn read_one(page: Page) -> Vec<Group> {
    with_trouble(match page {
        Page::Drivers => devices::read(),
        Page::Services => services::read(),
        Page::Tasks => tasks::read(),
        _ => Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_opens_one_entry_and_can_be_searched() {
        static LIST: List = List::new();
        let entry = |id: &str| LIST.entry(id, "", id, "", || vec![Row::value("", "more", "")]);
        assert_eq!(entry("a").len(), 1);
        entry("a")[0].act.as_ref().unwrap()(crate::rows::Change::Press);
        assert_eq!((entry("a").len(), entry("b").len()), (2, 1));
        entry("b")[0].act.as_ref().unwrap()(crate::rows::Change::Press);
        assert_eq!((entry("a").len(), entry("b").len()), (1, 2));
        LIST.search("").act.unwrap()(crate::rows::Change::Text("Net Card".into()));
        assert!(LIST.fits("Intel network CARD") && !LIST.fits("network"));
    }

    #[test]
    fn nothing_else_is_done_with_administrator_rights() {
        assert!(!run(&["service", "no such service", "start"]) && !run(&["service", "RpcSs", "never"]) && !run(&["device", "x y", "off"]) && !run(&["anything"]));
    }
}
