//! What Windows has read beforehand to find it faster, instead of "Indexing Options".

use super::{ask, services, List};
use crate::picker;
use crate::rows::{Group, Row};
use windows::core::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::Search::*;

const SERVICE: &str = "WSearch";
const FILES: &str = "file:///";

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    if !services::is_running(SERVICE) {
        return vec![Group::new("", vec![
            Row::button("\u{E721}", "The index is switched off", "Switch on", || ask(&["service", SERVICE, "on"]))
                .note("Start and Files search without it. Outlook and a few other programs find more with it, and it costs some work of the drive"),
        ])];
    }
    let mut groups = vec![Group::new("", state())];
    if let Ok(places) = places() {
        let (with, without): (Vec<Place>, Vec<Place>) = places.into_iter().partition(|place| place.is_in);
        let mut rows: Vec<Row> = with.iter().flat_map(one).collect();
        rows.push(Row::button("\u{E710}", "One more folder", "Choose", || if let Some(folder) = picker::folder() {
            let _ = add(&folder);
        }));
        groups.push(Group::new("Folders in it", rows));
        if !without.is_empty() {
            groups.push(Group::new("Left out", without.iter().flat_map(one).collect()));
        }
    }
    groups
}

fn state() -> Vec<Row> {
    let mut rows = Vec::new();
    if let Ok((known, waiting)) = counts() {
        let note = if waiting > 0 { format!("{waiting} are still to be read") } else { "Everything is read".into() };
        rows.push(Row::value("\u{E721}", "Files and mails in the index", known.to_string()).note(note));
    }
    rows.push(Row::careful("\u{E72C}", "Read everything again", "Start", || ask(&["index again"])).note("When something is not found although it is there. Takes a while"));
    rows.push(Row::button("\u{E7E8}", "Do without the index", "Switch off", || ask(&["service", SERVICE, "off"])).note("Start and Files search without it. Backups need it, and make no new copies then"));
    rows
}

struct Place {
    address: String,
    is_in: bool,
}

impl Place {
    /// `file:///C:\Users\` as people know it. Some have the drive's own name in front: `file:///C:\[…]\Users\`.
    fn shown(&self) -> String {
        let path = self.address.trim_start_matches(FILES);
        match (path.find('['), path.find(']')) {
            (Some(from), Some(to)) if from < to => format!("{}{}", &path[..from], path[to + 1..].trim_start_matches('\\')),
            _ => path.into(),
        }
    }
}

fn one(place: &Place) -> Vec<Row> {
    let shown = place.shown();
    LIST.entry(&place.address, "\u{E8B7}", shown.clone(), "", || {
        let (own, is_in) = (place.address.clone(), place.is_in);
        vec![
            Row::link("", "Open the folder", shown.trim_end_matches('*')),
            Row::button("", if is_in { "Do not read it any more" } else { "Read it again after all" }, if is_in { "Leave out" } else { "Take in" }, move || {
                let _ = change(|scope| unsafe { scope.AddUserScopeRule(&HSTRING::from(&own), !is_in, true, 0) });
            }),
        ]
    })
}

fn catalog() -> Result<ISearchCatalogManager> {
    unsafe { CoCreateInstance::<_, ISearchManager>(&CSearchManager, None, CLSCTX_LOCAL_SERVER)?.GetCatalog(w!("SystemIndex")) }
}

fn counts() -> Result<(i32, i32)> {
    let (catalog, mut left, mut told, mut urgent) = (catalog()?, 0, 0, 0);
    unsafe {
        catalog.NumberOfItemsToIndex(&mut left, &mut told, &mut urgent)?;
        Ok((catalog.NumberOfItems()?, left + told + urgent))
    }
}

/// Only whole folders of drives. Windows has more rules, such as for the leftovers of programs, which nobody made.
fn places() -> Result<Vec<Place>> {
    let mut places = Vec::new();
    unsafe {
        let rules = catalog()?.GetCrawlScopeManager()?.EnumerateScopeRules()?;
        loop {
            let (mut rule, mut count) = ([None], 0);
            if rules.Next(&mut rule, &mut count).is_err() || count == 0 {
                return Ok(places);
            }
            let Some(rule) = rule[0].take() else { return Ok(places) };
            let words = rule.PatternOrURL()?;
            let address = words.to_string().unwrap_or_default();
            CoTaskMemFree(Some(words.0.cast()));
            let is_in = rule.IsIncluded()?.as_bool();
            if address.starts_with(FILES) && !address.contains('*') && (is_in || !rule.IsDefault()?.as_bool()) {
                places.push(Place { address, is_in });
            }
        }
    }
}

fn add(folder: &str) -> Result<()> {
    let address = HSTRING::from(format!("{FILES}{}\\", folder.trim_end_matches('\\')));
    change(|scope| unsafe { scope.AddUserScopeRule(&address, true, true, 0) })
}

fn change(how: impl FnOnce(&ISearchCrawlScopeManager) -> Result<()>) -> Result<()> {
    unsafe {
        let scope = catalog()?.GetCrawlScopeManager()?;
        how(&scope)?;
        scope.SaveAll()
    }
}

/// This runs with administrator rights.
pub fn start_again() -> Result<()> {
    unsafe { catalog()?.Reset() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_look_like_folders() {
        let shown = |address: &str| Place { address: address.into(), is_in: true }.shown();
        assert_eq!(shown(r"file:///C:\Users\"), r"C:\Users\");
        assert_eq!(shown(r"file:///C:\[6bb9ac49-1111]\Users\"), r"C:\Users\");
        assert_eq!(shown(r"file:///D:\Odd ] name [\"), r"D:\Odd ] name [\");
    }
}
