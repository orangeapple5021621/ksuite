//! What Windows does on its own that nobody asked for, by topic, and what of it is turned off. `ksetup` does the work
//! and knows what was there before.

use super::{complain, oldparts, List};
use crate::pages::{storage, Page};
use crate::rows::{Group, Row};
use std::os::windows::process::CommandExt;
use std::process::Command;

const NO_WINDOW: u32 = 0x0800_0000;

struct Topic {
    name: &'static str,
    glyph: &'static str,
    title: &'static str,
    about: &'static str,
}

const TOPICS: [Topic; 8] = [
    Topic { name: "reports", glyph: "\u{E9D9}", title: "Reports to Microsoft", about: "What is installed, used and typed, and what has crashed" },
    Topic { name: "ads", glyph: "\u{E789}", title: "Ads and suggestions", about: "In Start, search, Settings and notifications" },
    Topic { name: "ai", glyph: "\u{E99A}", title: "Copilot, Recall and other AI", about: "Also in Paint, Notepad and Settings" },
    Topic { name: "background", glyph: "\u{E823}", title: "Work in the background", about: "Services, tasks and records that nobody needs" },
    Topic { name: "devices", glyph: "\u{E8EA}", title: "Links to phones and other PCs", about: "Listening for them, and copies of your apps for the next PC" },
    Topic { name: "makers", glyph: "\u{E7B8}", title: "Reports to other makers", about: "Of graphics cards, Office, developer tools and the PC itself" },
    Topic { name: "doors", glyph: "\u{E72E}", title: "Open doors", about: "What others in the same network, or a stick, can do unasked" },
    Topic { name: "speed", glyph: "\u{E945}", title: "What slows down games", about: "Brakes for games and for programs that start with Windows" },
];

static LIST: List = List::new();

#[derive(PartialEq, Debug)]
struct Item<'a> {
    topic: &'a str,
    state: &'a str,
    name: &'a str,
    about: &'a str,
}

impl<'a> Item<'a> {
    fn read(line: &'a str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (topic, state, _kind) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Self { topic, state, name: parts.next()?, about: parts.next()? })
    }

    fn is_open(&self) -> bool {
        matches!(self.state, "on" | "back")
    }

    /// What is worth a look comes first.
    fn rank(&self) -> usize {
        ["back", "on", "locked", "stays"].iter().position(|state| *state == self.state).unwrap_or(4)
    }

    fn row(&self) -> Row {
        let state = match self.state {
            "off" => "Off",
            "back" => "On again",
            "stays" => "Left alone",
            "locked" => "Windows keeps it",
            _ => "On",
        };
        Row::value("", self.name, state).note(self.about)
    }
}

pub fn read() -> Vec<Group> {
    let text = list();
    let items: Vec<Item> = text.lines().filter_map(Item::read).collect();
    let is_lean = crate::setup::is_on("tune");
    let top = crate::setup::lean().into_iter().chain(is_lean.then(|| still_on(&items)).flatten()).collect();
    let mut groups = vec![Group::new("", top)];
    if !items.is_empty() {
        groups.push(Group::new("What it turns off", TOPICS.iter().flat_map(|topic| rows(topic, &items)).collect()));
    }
    groups.push(Group::new("What can go", LIST.entry("old parts", "\u{E9F5}", "Old parts of Windows", oldparts::summary(), oldparts::rows).into_iter().chain(crate::setup::cleared()).chain([
        Row::inside("\u{E74D}", "What programs have left behind", Page::Leftovers).note("Entries of programs that are not there anymore"),
        Row::inside("\u{EDA2}", "Files that nobody needs", Page::Storage).note(storage::ABOUT),
    ]).collect()));
    groups
}

fn rows(topic: &'static Topic, items: &[Item]) -> Vec<Row> {
    let mut own: Vec<&Item> = items.iter().filter(|item| item.topic == topic.name).collect();
    if own.is_empty() {
        return Vec::new();
    }
    own.sort_by_key(|item| item.rank());
    let (open, off) = (own.iter().filter(|item| item.is_open()).count(), own.iter().filter(|item| item.state == "off").count());
    LIST.entry(topic.name, topic.glyph, topic.title, format!("{}  \u{B7}  {}", summary(open, off), topic.about), || {
        let switch = Row::switch("", "Turned off", off > 0, |on| turn(on, topic.name)).note("Off gives everything back as it was");
        std::iter::once(switch).chain(own.iter().map(|item| item.row())).collect()
    })
}

fn summary(open: usize, off: usize) -> String {
    match (open, off) {
        (0, 0) => "Left alone here".into(),
        (0, 1) => "Off".into(),
        (0, off) => format!("All {off} off"),
        (_, 0) => "On".into(),
        (open, off) => format!("{off} of {} off", open + off),
    }
}

/// Things that are on although their topic is turned off.
fn still_on(items: &[Item]) -> Option<Row> {
    let is_wanted = |item: &&Item| items.iter().any(|other| other.topic == item.topic && other.state == "off");
    let open: Vec<&Item> = items.iter().filter(|item| item.is_open()).filter(is_wanted).collect();
    let back = open.iter().filter(|item| item.state == "back").count();
    let new = open.len() - back;
    let note = match (back, new) {
        (0, 0) => return None,
        (_, 0) => "Turned on again by hand, or by Windows".into(),
        (0, _) => "K Suite has learned to turn them off since then".into(),
        _ => format!("Turned on again: {back}. New in K Suite: {new}"),
    };
    let mut topics: Vec<&str> = open.iter().map(|item| item.topic).collect();
    topics.dedup();
    let topics = topics.join(",");
    let title = if open.len() == 1 { "1 thing is on".into() } else { format!("{} things are on", open.len()) };
    Some(Row::button("\u{E7BA}", title, "Turn off", move || turn(true, &topics)).note(note))
}

fn turn(on: bool, topics: &str) {
    let done = setup(&["--tune", if on { "on" } else { "off" }, topics]).is_some_and(|mut setup| setup.status().is_ok_and(|status| status.success()));
    if !done {
        complain("Not everything could be changed, or it was not allowed");
    }
}

fn list() -> String {
    setup(&["--tune", "list"]).and_then(|mut setup| setup.output().ok()).map(|said| String::from_utf8_lossy(&said.stdout).into_owned()).unwrap_or_default()
}

fn setup(arguments: &[&str]) -> Option<Command> {
    let mut command = Command::new(kit::sibling("ksetup.exe")?);
    command.args(arguments).creation_flags(NO_WINDOW);
    Some(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_setup_says_is_understood() {
        let text = "ads\toff\tvalue\tEnabled\tSoftware\\A\nads\tback\ttask\tb\t\\c\nai\ton\tservice\tWSAIFabricSvc\t\nbroken\toff\n";
        let items: Vec<Item> = text.lines().filter_map(Item::read).collect();
        assert_eq!(items.len(), 3);
        assert_eq!((items[1].name, items[1].about, items[2].about), ("b", r"\c", ""));
        // The topic of the third is not turned off at all, so nothing is missing there.
        let row = still_on(&items).unwrap();
        assert_eq!((row.title.as_str(), row.note.as_str()), ("1 thing is on", "Turned on again by hand, or by Windows"));
        assert!(still_on(&items[..1]).is_none());
        assert_eq!((summary(0, 5), summary(1, 4), summary(3, 0)), ("All 5 off".into(), "4 of 5 off".into(), "On".into()));
        assert!(items[1].rank() < items[2].rank() && items[2].rank() < items[0].rank());
    }
}
