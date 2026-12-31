//! The Control Panel: every item that Windows' own has, under the names people know, by what they are for.

mod others;

use super::Page;
use crate::rows::{Group, Row};
use crate::worker;
use kit::art::Art;
use kit::panel::{items, Item, Kind, To, KINDS};

/// The sidebar.
pub const PAGES: [(Page, &str, &str); 12] = [
    (Page::Panel, "Control Panel", "\u{E80F}"),
    (Page::PanelSafety, "System and Security", "\u{EA18}"),
    (Page::PanelNetwork, "Network and Internet", "\u{E774}"),
    (Page::PanelHardware, "Hardware and Sound", "\u{E7F5}"),
    (Page::PanelPrograms, "Programs", "\u{E71D}"),
    (Page::PanelPeople, "User Accounts", "\u{E716}"),
    (Page::PanelLook, "Appearance", "\u{E771}"),
    (Page::PanelClock, "Clock and Region", "\u{E823}"),
    (Page::PanelEase, "Ease of Access", "\u{E776}"),
    (Page::PanelTools, "Windows Tools", "\u{E90F}"),
    (Page::PanelOthers, "Other programs", "\u{E74C}"),
    (Page::PanelAll, "All items", "\u{E8A9}"),
];

/// How many items a category shows on the front page.
const SHOWN: usize = 3;

/// The picture of a page in the sidebar.
pub fn art(page: Page) -> Art {
    const WHOLE: Art = ("imageres.dll", 27);
    const OTHERS: Art = ("imageres.dll", 15);
    const ALL: Art = ("imageres.dll", 5308);
    match page {
        Page::PanelOthers => OTHERS,
        Page::PanelAll => ALL,
        page => kind(page).map_or(WHOLE, |kind| kind.art),
    }
}

fn kind(page: Page) -> Option<&'static Kind> {
    KINDS.iter().find(|kind| page.is(kind.page))
}

fn tile(item: &'static Item) -> Row {
    let row = match item.to {
        To::Page(page, row) => Row::lead(item.glyph, item.name, known(page), row),
        To::Program(file, told) => Row::program(item.glyph, item.name, kit::sibling(file).unwrap_or(file.into()), told),
    };
    row.note(item.about).art(item.art)
}

fn known(page: &str) -> Page {
    Page::named(page).unwrap_or(Page::Panel)
}

/// A way to a page is only offered where that page has something to say.
fn is_here(item: &Item) -> bool {
    !matches!(item.to, To::Page("touch", _)) || super::tools::touch::is_there()
}

fn tiles(kind: &'static Kind) -> impl Iterator<Item = Row> {
    kind.items.iter().filter(|item| is_here(item)).map(tile)
}

/// The front page: each category with what people look for most.
fn front() -> Vec<Group> {
    let card = |(page, name, glyph): &(Page, &'static str, &'static str)| {
        let kind = kind(*page)?;
        let links = kind.items.iter().take(SHOWN).map(|item| {
            let To::Page(page, row) = item.to else { unreachable!("the first items are pages") };
            (item.name, known(page), row)
        });
        Some(Row::card(glyph, *name, *page, links.collect()).art(kind.art))
    };
    vec![Group::cards(PAGES.iter().filter_map(card).collect())]
}

pub fn read(page: Page) -> Vec<Group> {
    match page {
        Page::Panel => front(),
        Page::PanelOthers => vec![Group::tiles("", others::read())],
        Page::PanelAll => {
            let mut all: Vec<Row> = KINDS.iter().flat_map(tiles).chain(others::read()).collect();
            all.sort_by_key(|row| row.title.to_lowercase());
            vec![Group::tiles("", all)]
        }
        page => kind(page).map(|kind| Group::tiles("", tiles(kind).collect())).into_iter().collect(),
    }
}

/// The category that a page belongs to.
pub fn above(page: Page) -> Option<Page> {
    let leads = |item: &Item| matches!(item.to, To::Page(own, _) if page.is(own));
    KINDS.iter().find(|kind| kind.items.iter().any(leads)).map(|kind| known(kind.page))
}

/// The items where every word of the search begins one of theirs.
pub fn found(fits: impl Fn(&str) -> bool) -> Vec<Row> {
    items().filter(|item| is_here(item) && fits(&format!("{} {} {}", item.name, item.about, item.words))).map(tile).collect()
}

/// An item by its name: its place among all of them, its page and the row on it.
pub fn named(name: &str) -> Option<(usize, Page, &'static str)> {
    items().enumerate().find_map(|(at, item)| match item.to {
        To::Page(page, row) if item.name.eq_ignore_ascii_case(name) => Some((at, known(page), row)),
        _ => None,
    })
}

/// The row that the item at this place lights up.
pub fn row_of(at: usize) -> Option<&'static str> {
    items().nth(at).and_then(|item| if let To::Page(_, row) = item.to { Some(row) } else { None })
}

/// Shows a page and lights up one of its rows.
pub fn go(page: Page, row: &'static str) {
    worker::seek(row);
    worker::go(page);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    /// The names in Windows' own, as they stand in a Windows 11 of 2026.
    #[test]
    fn everything_from_windows_own_is_here() {
        const THEIRS: [&str; 34] = [
            "AutoPlay", "Backup and Restore", "BitLocker Drive Encryption", "Color Management", "Credential Manager", "Date and Time", "Default Programs",
            "Device Manager", "Devices and Printers", "Ease of Access Center", "File Explorer Options", "File History", "Fonts", "Indexing Options",
            "Internet Options", "Keyboard", "Mouse", "Network and Sharing Center", "Phone and Modem", "Power Options", "Programs and Features", "Recovery",
            "Region", "RemoteApp and Desktop Connections", "Security and Maintenance", "Sound", "Speech Recognition", "Storage Spaces", "Sync Center", "System",
            "Taskbar and Navigation", "Troubleshooting", "User Accounts", "Windows Defender Firewall",
        ];
        for name in THEIRS {
            assert!(items().any(|item| item.name == name), "{name}");
        }
        assert!(PAGES.iter().any(|(_, name, _)| *name == "Windows Tools"));
    }

    #[test]
    fn no_item_is_there_twice_and_every_category_has_enough() {
        let names: HashSet<&str> = items().map(|item| item.name).collect();
        assert_eq!(names.len(), items().count());
        assert!(KINDS.iter().all(|kind| kind.items.len() >= SHOWN && kind.items[..SHOWN].iter().all(|item| matches!(item.to, To::Page(..)))));
        assert_eq!(front()[0].rows.len(), KINDS.len());
    }

    #[test]
    fn every_item_leads_somewhere() {
        crate::pages::belong_to(crate::Program::Panel);
        for item in items() {
            if let To::Page(page, _) = item.to {
                assert!(Page::named(page).is_some(), "{}", item.name);
                assert!(named(item.name).is_some_and(|(at, _, row)| row_of(at) == Some(row)));
            }
        }
        assert!(KINDS.iter().all(|kind| Page::named(kind.page).is_some_and(|page| PAGES.iter().any(|entry| entry.0 == page))));
    }

    /// Reads every page that an item leads to.
    #[test]
    #[ignore = "takes a while"]
    fn the_rows_that_light_up_are_there() {
        crate::worker::prepare();
        for item in items() {
            if let To::Page(page, row) = item.to {
                if !row.is_empty() && !known(page).read().iter().flat_map(|group| &group.rows).any(|there| there.title == row) {
                    println!("{}: no \"{row}\" on \"{page}\"", item.name);
                }
            }
        }
    }

    #[test]
    fn a_page_belongs_to_the_first_category_that_has_it() {
        crate::pages::belong_to(crate::Program::Panel);
        assert_eq!(above(Page::Sounds), Some(Page::PanelHardware));
        assert_eq!(above(Page::Registry), Some(Page::PanelTools));
        assert_eq!(above(Page::Panel), None);
    }

    #[test]
    fn items_are_found_by_their_old_names_too() {
        let named = |word: &str| found(|text| text.to_lowercase().contains(word)).into_iter().map(|row| row.title).collect::<Vec<_>>();
        assert_eq!(named("appwiz"), ["Programs and Features"]);
        assert_eq!(named("inetcpl"), ["Internet Options"]);
        assert!(named("nothing is called this").is_empty());
    }
}
