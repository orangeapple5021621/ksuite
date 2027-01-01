//! What lies under the hood of Windows. Each of these has a page of its own, reached from the page "Tools".

mod adapters;
pub mod backups;
mod care;
pub mod certificates;
mod checks;
mod controllers;
mod delay;
pub mod devices;
pub mod disks;
mod distant;
mod drawn;
pub mod themes;
mod effects;
mod encryption;
pub mod events;
pub mod features;
mod firewall;
mod folders;
pub mod hidden;
mod indexing;
mod internet;
mod lean;
mod leftovers;
mod mobile;
mod oldparts;
mod parts;
pub mod people;
mod phone;
mod plan;
mod plugged;
mod policies;
mod pools;
mod probe;
mod protection;
mod reflex;
pub mod registry;
mod remote;
mod rescue;
mod repairs;
mod rules;
mod secrets;
pub mod services;
pub mod shares;
pub mod sounds;
mod sources;
mod speech;
mod speed;
mod sync;
pub mod system;
pub mod tasks;
pub mod touch;
pub mod variables;
mod vpn;

use super::{Page, TOOLS};
use crate::admin;
use crate::rows::{Group, Row};
use std::sync::Mutex;

/// Why the last change did not work, until the next one or another page.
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
        complain("That did not work, or it was not allowed");
    }
}

pub fn complain(why: &'static str) {
    *TROUBLE.lock().unwrap() = why;
}

/// Puts what went wrong above a page.
pub fn with_trouble(mut groups: Vec<Group>) -> Vec<Group> {
    let trouble = *TROUBLE.lock().unwrap();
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

    pub fn is_searched(&self) -> bool {
        !self.sought.lock().unwrap().is_empty()
    }

    /// Forgets what was looked for and what is open.
    pub fn reset(&self) {
        self.open("");
        self.sought.lock().unwrap().clear();
    }

    pub fn open(&self, id: &str) {
        *self.open.lock().unwrap() = id.into();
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
        ["adapter", name, what] => adapters::set(name, what),
        ["name adapter", name, new] => adapters::rename(name, new),
        ["address", name, address, mask, router] => adapters::use_address(name, address, mask, router),
        ["reset network"] => adapters::reset(),
        ["disk", number, what] => disks::set_disk(number, what).is_ok(),
        ["part", letter, what, to] => disks::set_part(letter, what, to).is_ok(),
        ["empty log", log] => events::empty(log),
        ["old parts", what, names @ ..] => oldparts::set(what, names),
        ["remove tasks", paths @ ..] => tasks::remove(paths),
        ["feature", name, what] => features::set(name, what),
        ["variable", name, value] => variables::set_for_all(name, value),
        ["person", user, what] => people::set(user, what),
        ["new person", name] => people::add(name),
        ["page file", size] => system::set_page_file(size),
        ["permission", which] => system::set_permission(which),
        ["remote desktop", what] => system::set_remote_desktop(what),
        ["points", what] => system::set_points(what).is_ok(),
        ["list points", to] => system::list_points(to).is_ok(),
        ["start safely", how] => system::start_safely(how),
        ["remove certificate", from, print] => certificates::remove_for_all(from, print),
        ["add certificate", to, file] => certificates::add_for_all(to, file),
        ["printer", name, place] => super::printers::install(name, place).is_ok(),
        ["printer is", name, what, to] => super::printers::set(name, what, to).is_ok(),
        ["printer needs no", what, name] => super::printers::let_go(what, name).is_ok(),
        ["share", how, name, folder] => shares::set(how, name, folder).is_ok(),
        ["index again"] => indexing::start_again().is_ok(),
        ["encryption", letter, what, folder, secret] => encryption::set(letter, what, folder, secret).is_ok(),
        ["protection", ref words @ ..] => protection::run(words),
        ["guard rules", file] => super::guard::add_rules(file).is_ok(),
        ["guard", ref words @ ..] => super::guard::pass_on(words),
        ["repair", what] => repairs::run(what),
        ["pool", what, which, drives] => pools::set(what, which, drives).is_ok(),
        ["rule", what, to] => rules::set(what, to),
        ["upkeep", what] => care::set(what),
        ["dial from", country, area, line, far, how] => phone::set(country, area, line, far, how),
        ["files from the network", what] => sync::set(*what == "on").is_ok(),
        ["card", id, how @ ("quick" | "usual")] => speed::set_card(id, how, "").is_ok(),
        ["card", id, word, to] => speed::set_card(id, word, to).is_ok(),
        ["packets at once", what] => speed::set_packets_at_once(*what == "on"),
        ["packets one by one", what] => speed::set_one_by_one(*what == "on"),
        ["network brake", what] => speed::set_brake(*what == "on"),
        ["download growth", level] => speed::set_growth(level),
        ["line sharing"] => speed::share_as_windows_does(),
        ["test drivers", what] => checks::set(what),
        ["parts for others", what] => parts::set_for_others(*what == "on"),
        ["package", id, what] => parts::set(id, what),
        ["forget database", shelf, name] => sources::forget_for_all(shelf, name),
        ["distant drives", what] => distant::switch(*what == "on"),
        ["distant machine", name, port, what] => distant::set_machine(name, port, what).is_ok(),
        ["distant drive", name, what] => distant::set_drive(name, what).is_ok(),
        ["firewall", what @ ..] => firewall::run(what),
        ["load colours"] => super::display::calibrate::load_at_start(),
        ["repair stick", number] => rescue::make(number),
        ["registry", file, sum] => registry::run(file, sum),
        ["look for devices"] => admin::quietly("pnputil.exe", &["/scan-devices"]),
        _ => false,
    }
}

pub fn read_one(page: Page) -> Vec<Group> {
    with_trouble(match page {
        Page::Drivers => devices::read(),
        Page::Disks => disks::read(),
        Page::Adapters => adapters::read(),
        Page::Sounds => sounds::read(),
        Page::System => system::read(),
        Page::Services => services::read(),
        Page::Tasks => tasks::read(),
        Page::Events => events::read(),
        Page::Features => features::read(),
        Page::Variables => variables::read(),
        Page::People => people::read(),
        Page::Pointers => super::pointers::read(),
        Page::Controllers => controllers::read(),
        Page::Plan => plan::read(),
        Page::Effects => effects::read(),
        Page::Secrets => secrets::read(),
        Page::Certificates => certificates::read(),
        Page::Encryption => encryption::read(),
        Page::Shares => shares::read(),
        Page::Plugged => plugged::read(),
        Page::Folders => folders::read(),
        Page::Indexing => indexing::read(),
        Page::Repairs => repairs::read(),
        Page::Backups => backups::read(),
        Page::Pools => pools::read(),
        Page::Protection => protection::read(),
        Page::Registry => registry::read(),
        Page::Rules => rules::read(),
        Page::Policies => policies::read(),
        Page::Lean => lean::read(),
        Page::Leftovers => leftovers::read(),
        Page::Care => care::read(),
        Page::Internet => internet::read(),
        Page::Remote => remote::read(),
        Page::Sync => sync::read(),
        Page::Phone => phone::read(),
        Page::Speech => speech::read(),
        Page::Touch => touch::read(),
        Page::Speed => speed::read(),
        Page::Delay => delay::read(),
        Page::Checks => checks::read(),
        Page::Parts => parts::read(),
        Page::Sources => sources::read(),
        Page::Distant => distant::read(),
        Page::Firewall => firewall::read(),
        Page::Calibrate => super::display::calibrate::read(),
        Page::Mobile => mobile::read(),
        Page::Drawn => drawn::read(),
        Page::Themes => themes::read(),
        _ => Vec::new(),
    })
}

/// Whether something is being measured whose result a page waits for.
pub fn is_measuring() -> bool {
    probe::is_busy() || reflex::state().busy.is_some()
}

/// The part of the page about adapters that a VPN takes.
#[cfg(test)]
pub fn vpn_page() -> Vec<Group> {
    vec![Group::new("", vpn::draft()), Group::new("", vpn::rows())]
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
