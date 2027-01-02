//! The pages for Linux, in the order of the sidebar.

pub mod about;
mod apps;
mod bluetooth;
pub mod display;
mod look;
mod network;
mod power;
mod sound;
mod storage;
mod time;

use crate::rows::{Group, Row};
use kit::pages::ROWS;
use std::sync::{LazyLock, Mutex};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Display,
    Sound,
    Network,
    Bluetooth,
    Look,
    Apps,
    Storage,
    Power,
    Time,
    About,
}

const ALL: [Page; 10] = [Page::Display, Page::Sound, Page::Network, Page::Bluetooth, Page::Look, Page::Apps, Page::Storage, Page::Power, Page::Time, Page::About];

/// Each page with what it is called and its sign.
static PAGES: LazyLock<Vec<(Page, &str, &str)>> = LazyLock::new(|| kit::pages::PAGES.iter().filter_map(|(own, name, glyph)| Some((Page::named(own)?, *name, *glyph))).collect());

/// The single settings that can be searched for, each with its page.
pub static INDEX: LazyLock<Vec<(&str, &str, Page)>> = LazyLock::new(|| ROWS.iter().filter_map(|(title, others, page)| Some((*title, *others, Page::named(page)?))).collect());

/// Pictures in place of signs are something that only Windows has.
pub mod art {
    #[derive(Clone, Copy)]
    pub enum Art {}

    pub fn name(art: Art, _: f32) -> String {
        match art {}
    }
}

pub fn is_panel() -> bool {
    false
}

pub fn is_file() -> bool {
    false
}

pub fn sidebar() -> &'static [(Page, &'static str, &'static str)] {
    &PAGES
}

pub fn items(_: impl Fn(&str) -> bool) -> Vec<Row> {
    Vec::new()
}

pub fn row_sent(_: usize) -> Option<&'static str> {
    None
}

pub fn picture(_: Page, _: f32) -> Option<String> {
    None
}

pub fn to_show(what: &str) -> Page {
    Page::named(what).unwrap_or(Page::Display)
}

impl Page {
    pub fn named(name: &str) -> Option<Self> {
        Self::all().find(|page| format!("{page:?}").eq_ignore_ascii_case(name))
    }

    pub fn all() -> impl Iterator<Item = Self> {
        ALL.into_iter()
    }

    pub fn above(self) -> Option<Self> {
        None
    }

    /// Thousandths of a second until its values are old. None where they stay as they are.
    pub fn rests(self) -> Option<u32> {
        match self {
            Self::Bluetooth => Some(1500),
            Self::Network => Some(3000),
            Self::Sound => Some(1000),
            Self::Power => Some(10_000),
            _ => None,
        }
    }

    /// What it is called, and its sign.
    pub fn looks(self) -> (&'static str, &'static str) {
        PAGES.iter().find(|(page, ..)| *page == self).map_or(("", ""), |(_, name, glyph)| (name, glyph))
    }

    /// Asks the system how everything on the page is set. Can take a while.
    pub fn read(self) -> Vec<Group> {
        let mut groups = match self {
            Self::Display => display::read(),
            Self::Sound => sound::read(),
            Self::Network => network::read(),
            Self::Bluetooth => bluetooth::read(),
            Self::Look => look::read(),
            Self::Apps => apps::read(),
            Self::Storage => storage::read(),
            Self::Power => power::read(),
            Self::Time => time::read(),
            Self::About => about::read(),
        };
        let trouble = TROUBLE.lock().unwrap().clone();
        if !trouble.is_empty() {
            groups.insert(0, Group::new("", vec![Row::value("\u{E7BA}", trouble, "")]));
        }
        groups.retain(|group| !group.rows.is_empty());
        groups
    }
}

static TROUBLE: Mutex<String> = Mutex::new(String::new());

/// Says above the page what has just gone wrong, until something goes right again.
pub fn complain(why: &str) {
    *TROUBLE.lock().unwrap() = why.into();
}

/// Says what went wrong, if something did.
fn heed<T>(done: windows::core::Result<T>) -> Option<T> {
    let wrong = done.as_ref().err().map(|error| error.to_string());
    complain(&wrong.unwrap_or_default());
    done.ok()
}

/// Get, where it knows how programs come to this PC.
fn get(glyph: &'static str, title: &str, page: &str) -> Option<Row> {
    let knows = ["apt-get", "pacman", "flatpak"].iter().any(|tool| kit::apps::find(tool).is_some());
    Some(Row::program(glyph, title, kit::sibling("kget").filter(|_| knows)?, page))
}

/// Leads to what this desktop has itself for everything that is not in here: the first of these programs that is there.
fn beyond(glyph: &'static str, title: &str, programs: &[&str]) -> Option<Row> {
    programs.iter().find_map(|command| {
        let (program, words) = command.split_once(' ').unwrap_or((command, ""));
        kit::apps::find(program).map(|path| Row::program(glyph, title, path.to_string_lossy(), words))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Control;

    #[test]
    fn every_setting_stands_on_a_page_that_is_there() {
        assert_eq!(INDEX.len(), ROWS.len());
        assert_eq!((Page::named("about"), Page::named("nothing")), (Some(Page::About), None));
    }

    /// `t.sh ksettings what_the_pages_say --ignored --nocapture`: only reads.
    #[test]
    #[ignore = "asks the real system"]
    fn what_the_pages_say() {
        for page in Page::all() {
            let start = std::time::Instant::now();
            let groups = page.read();
            println!("\n== {}, {:.0} ms", page.looks().0, start.elapsed().as_secs_f64() * 1000.0);
            for group in &groups {
                println!("- {}", group.title);
                for row in group.rows.iter().take(9) {
                    let control = match &row.control {
                        Control::Value(value) | Control::Meter(_, value) => value.clone(),
                        Control::Switch(on) => format!("on: {on}"),
                        Control::Level(at, shown) => shown(*at),
                        Control::Pick { options, chosen } => format!("{} of {}", options[*chosen], options.len()),
                        Control::Colours { chosen, .. } => format!("colour {chosen}"),
                        Control::Button(label) | Control::Careful(label) => format!("[{label}]"),
                        Control::Field { text, hint, .. } => format!("({text}) {hint}"),
                        _ => ">".into(),
                    };
                    println!("    {} | {} | {control}", row.title, row.note);
                }
            }
            for (name, ..) in INDEX.iter().filter(|entry| entry.2 == page) {
                if !groups.iter().flat_map(|group| &group.rows).any(|row| row.title == *name) {
                    println!("    (not on this PC: {name})");
                }
            }
        }
    }
}
