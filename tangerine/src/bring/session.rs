//! The tabs that were open when another Chromium was closed. It writes down every step in a list, and the last one
//! of each kind counts.

use super::find::{Kind, Profile};
use super::marks::Mark;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const HEAD: &[u8] = b"SNSS";
/// What the steps are about.
const WINDOW_OF_TAB: u8 = 0;
const PAGE: u8 = 6;
const CHOSEN_PAGE: u8 = 7;
const TAB_CLOSED: u8 = 16;
const WINDOW_CLOSED: u8 = 17;

#[derive(Default)]
struct Tab {
    window: i32,
    chosen: i32,
    pages: BTreeMap<i32, (String, String)>,
}

pub fn read(from: &Profile) -> Vec<Mark> {
    if from.kind != Kind::Chromium {
        return Vec::new();
    }
    // The browser begins a new list with every start, so the newest one with pages is the one that counts.
    lists(&from.folder).iter().rev().filter_map(|list| std::fs::read(list).ok()).map(|list| tabs(&list)).find(|tabs| !tabs.is_empty()).unwrap_or_default()
}

/// The lists of a profile, the newest one last.
fn lists(profile: &Path) -> Vec<PathBuf> {
    let mut lists: Vec<_> = std::fs::read_dir(profile.join("Sessions")).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("Session_"))).collect();
    lists.sort();
    lists
}

/// How many windows there were when this browser was closed last, without those that only had a new tab.
pub fn windows(profile: &Path) -> usize {
    lists(profile).last().map_or(0, |list| windows_in(list))
}

fn windows_in(list: &Path) -> usize {
    let is_new = |address: &str| address == crate::home::ADDRESS || address.contains("://newtab") || address == "about:blank";
    let tabs = left(&std::fs::read(list).unwrap_or_default());
    let used = tabs.values().filter(|tab| tab.pages.values().any(|(address, _)| !is_new(address)));
    used.map(|tab| tab.window).collect::<BTreeSet<_>>().len()
}

/// What was open in this browser's own newest list.
pub fn addresses(profile: &Path) -> Vec<String> {
    let newest = lists(profile).last().and_then(|list| std::fs::read(list).ok()).unwrap_or_default();
    tabs(&newest).into_iter().filter_map(|tab| tab.address).collect()
}

/// Takes the newest list away if nothing is in it, so that the one before counts.
pub fn forget_unused(profile: &Path) {
    if let [_, .., last] = &lists(profile)[..] {
        if windows_in(last) == 0 {
            let _ = std::fs::remove_file(last);
        }
    }
}

fn tabs(list: &[u8]) -> Vec<Mark> {
    let shown = |tab: Tab| tab.pages.get(&tab.chosen).or(tab.pages.values().last()).cloned();
    left(list).into_values().filter_map(shown).filter(|(address, _)| address.starts_with("http")).map(|(address, name)| Mark { name: if name.is_empty() { address.clone() } else { name }, address: Some(address), ..Default::default() }).collect()
}

/// The tabs that were still open at the end of a list.
fn left(list: &[u8]) -> BTreeMap<i32, Tab> {
    let mut tabs = BTreeMap::<i32, Tab>::new();
    let mut rest = list.strip_prefix(HEAD).and_then(|rest| rest.get(4..)).unwrap_or_default();
    while let Some(size) = rest.get(..2).map(|size| u16::from_le_bytes([size[0], size[1]]) as usize) {
        let Some([kind, step @ ..]) = rest.get(2..2 + size) else { break };
        rest = &rest[2 + size..];
        let mut step = Reader(step);
        match *kind {
            WINDOW_OF_TAB => if let (Some(window), Some(tab)) = (step.number(), step.number()) { tabs.entry(tab).or_default().window = window },
            PAGE => _ = page(&mut step, &mut tabs),
            CHOSEN_PAGE => if let (Some(tab), Some(at)) = (step.number(), step.number()) { tabs.entry(tab).or_default().chosen = at },
            TAB_CLOSED => _ = step.number().map(|tab| tabs.remove(&tab)),
            WINDOW_CLOSED => _ = step.number().map(|window| tabs.retain(|_, tab| tab.window != window)),
            _ => {}
        }
    }
    tabs
}

fn page(step: &mut Reader, tabs: &mut BTreeMap<i32, Tab>) -> Option<()> {
    let _size = step.number()?;
    let (tab, at) = (step.number()?, step.number()?);
    let length = step.number()?;
    let address = String::from_utf8_lossy(step.take(length as usize)?).into_owned();
    let length = step.number()?;
    let units: Vec<u16> = step.take((length as usize).checked_mul(2)?)?.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
    tabs.entry(tab).or_default().pages.insert(at, (address, String::from_utf16_lossy(&units)));
    Some(())
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn number(&mut self) -> Option<i32> {
        self.take(4).map(|four| i32::from_le_bytes([four[0], four[1], four[2], four[3]]))
    }

    /// Everything begins at a multiple of four.
    fn take(&mut self, length: usize) -> Option<&'a [u8]> {
        let own = self.0.get(..length)?;
        self.0 = self.0.get(length.next_multiple_of(4)..).unwrap_or_default();
        Some(own)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(kind: u8, content: &[u8]) -> Vec<u8> {
        [&(content.len() as u16 + 1).to_le_bytes()[..], &[kind], content].concat()
    }

    fn numbers(all: &[i32]) -> Vec<u8> {
        all.iter().flat_map(|number| number.to_le_bytes()).collect()
    }

    fn visit(tab: i32, at: i32, address: &str, name: &str) -> Vec<u8> {
        let padded = |mut bytes: Vec<u8>| { bytes.resize(bytes.len().next_multiple_of(4), 0); bytes };
        let units: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        step(PAGE, &[numbers(&[0, tab, at, address.len() as i32]), padded(address.into()), numbers(&[name.encode_utf16().count() as i32]), padded(units), numbers(&[1, 2, 3])].concat())
    }

    #[test]
    fn windows_are_counted_and_unused_lists_forgotten() {
        let profile = std::env::temp_dir().join(format!("tangerine lists {}", std::process::id()));
        std::fs::create_dir_all(profile.join("Sessions")).unwrap();
        let write = |name: &str, steps: &[Vec<u8>]| std::fs::write(profile.join("Sessions").join(name), [b"SNSS\x03\0\0\0".to_vec(), steps.concat()].concat()).unwrap();
        assert_eq!(windows(&profile), 0);
        let tab = |window: i32, tab: i32, address: &str| [step(WINDOW_OF_TAB, &numbers(&[window, tab])), visit(tab, 0, address, "")].concat();
        write("Session_1", &[tab(1, 10, "https://a.example/"), tab(1, 11, "https://b.example/"), tab(2, 12, "https://c.example/"), tab(3, 13, "tangerine://home/")]);
        forget_unused(&profile);
        assert_eq!(windows(&profile), 2, "a window that only has a new tab doesn't count, and the only list stays");
        write("Session_2", &[tab(1, 10, "chrome://newtab/")]);
        assert_eq!(windows(&profile), 0);
        forget_unused(&profile);
        assert_eq!(windows(&profile), 2);
        std::fs::remove_dir_all(profile).unwrap();
    }

    #[test]
    fn the_last_page_of_every_open_tab_is_found() {
        let list = [
            b"SNSS\x03\0\0\0".to_vec(),
            step(WINDOW_OF_TAB, &numbers(&[1, 10])),
            step(WINDOW_OF_TAB, &numbers(&[1, 11])),
            step(WINDOW_OF_TAB, &numbers(&[2, 12])),
            visit(10, 0, "https://a.example/", "A"),
            visit(10, 1, "https://a.example/two", "Zwei \u{E4}"),
            visit(10, 2, "https://a.example/three", ""),
            step(CHOSEN_PAGE, &numbers(&[10, 1])),
            visit(11, 0, "https://closed.example/", "x"),
            step(TAB_CLOSED, &numbers(&[11, 0, 0])),
            visit(12, 0, "https://gone.example/", "x"),
            step(WINDOW_CLOSED, &numbers(&[2, 0, 0])),
            visit(13, 0, "brave://newtab", "New Tab"),
            visit(14, 0, "https://b.example/", ""),
        ].concat();
        let found = tabs(&list);
        assert_eq!(found.iter().map(|tab| (tab.name.as_str(), tab.address.as_deref().unwrap())).collect::<Vec<_>>(), [("Zwei \u{E4}", "https://a.example/two"), ("https://b.example/", "https://b.example/")]);
        (0..list.len()).for_each(|end| _ = tabs(&list[..end]));
        assert!(tabs(b"").is_empty() && tabs(b"something else entirely").is_empty() && tabs(&[&list[..8], &[255; 90][..]].concat()).is_empty());
    }
}
