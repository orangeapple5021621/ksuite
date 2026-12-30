//! Bookmarks: reads those of other browsers, and adds what is new to ours.

use super::find::{Kind, Profile};
use super::parsed;
use super::store::Store;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{Error, Result};
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mark {
    pub name: String,
    /// Nothing for a folder.
    pub address: Option<String>,
    /// In steps of a millionth of a second since 1601.
    pub added: i64,
    pub inside: Vec<Mark>,
}

/// What stands in the bar, and everything else.
#[derive(Debug, Default)]
pub struct Marks {
    pub bar: Vec<Mark>,
    pub rest: Vec<Mark>,
}

/// Between 1601 and 1970.
pub const EPOCHS: i64 = 11_644_473_600_000_000;
const DEEPEST: usize = 40;

pub fn count(marks: &[Mark]) -> usize {
    marks.iter().map(|mark| mark.address.is_some() as usize + count(&mark.inside)).sum()
}

pub fn read(from: &Profile) -> Result<Marks> {
    match from.kind {
        Kind::Chromium if !from.folder.join("Bookmarks").exists() => Ok(Marks::default()),
        Kind::Chromium => chromium(&parsed(&from.folder.join("Bookmarks")).ok_or(Error::other("the bookmarks can't be read"))?),
        Kind::Firefox => firefox(&Store::read(&from.folder.join("places.sqlite"))?),
    }
}

fn chromium(file: &Value) -> Result<Marks> {
    let roots = file["roots"].as_object().ok_or(Error::other("the bookmarks can't be read"))?;
    let mut marks = Marks::default();
    for (root, place) in roots {
        match root.as_str() {
            "bookmark_bar" => marks.bar.extend(children(place, 0)),
            // Opera has more places, each with a name that isn't meant to be seen.
            "custom_root" => {
                let named = [("speedDial", "Speed Dial"), ("userRoot", "Other bookmarks"), ("unsorted", "Unsorted"), ("pinboard", "Pinboards"), ("shared", "Shared")];
                marks.rest.extend(named.iter().map(|(key, name)| Mark { name: (*name).into(), inside: children(&place[key], 0), ..Default::default() }).filter(|folder| count(&folder.inside) > 0));
            }
            _ => marks.rest.extend(children(place, 0)),
        }
    }
    Ok(marks)
}

fn children(place: &Value, depth: usize) -> Vec<Mark> {
    let all = place["children"].as_array().filter(|_| depth < DEEPEST);
    all.into_iter().flatten().map(|mark| Mark {
        name: mark["name"].as_str().unwrap_or_default().into(),
        address: mark["url"].as_str().map(String::from),
        added: mark["date_added"].as_str().and_then(|time| time.parse().ok()).unwrap_or(0),
        inside: children(mark, depth + 1),
    }).collect()
}

fn firefox(store: &Store) -> Result<Marks> {
    let rows = store.rows("SELECT b.id, b.parent, b.type, coalesce(b.title, p.title, ''), coalesce(p.url, ''), coalesce(b.dateAdded, 0), b.guid FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk ORDER BY b.position")?;
    let root = |guid: &str| rows.iter().find(|row| row[6] == guid).map(|row| below(&rows, &row[0], 0)).unwrap_or_default();
    let rest = [root("menu________"), root("unfiled_____"), root("mobile______")].concat();
    Ok(Marks { bar: root("toolbar_____"), rest })
}

fn below(rows: &[Vec<String>], parent: &str, depth: usize) -> Vec<Mark> {
    let own = rows.iter().filter(|row| row[1] == parent && depth < DEEPEST);
    own.filter_map(|row| {
        let (added, name) = (row[5].parse::<i64>().unwrap_or(0) + EPOCHS, row[3].clone());
        match row[2].as_str() {
            // `place:` is a search within Firefox.
            "1" => (!row[4].is_empty() && !row[4].starts_with("place:")).then(|| Mark { name, address: Some(row[4].clone()), added, inside: Vec::new() }),
            "2" => Some(Mark { name, address: None, added, inside: below(rows, &row[0], depth + 1) }),
            _ => None,
        }
    }).collect()
}

/// Adds what isn't there yet, and tells how many that were. An empty bar becomes the one that came; otherwise all of
/// it goes into a folder with the name `title`.
pub fn add(file: &Path, title: &str, new: Marks) -> Result<Vec<String>> {
    let mut own = if file.exists() { parsed(file).filter(|own| own["roots"].is_object()).ok_or(Error::other("Tangerine's bookmarks can't be read"))? } else { empty() };
    let mut known = HashSet::new();
    let mut next = 0;
    own["roots"].as_object().into_iter().flatten().for_each(|(_, place)| survey(place, &mut known, &mut next));
    let before = known.clone();
    let (bar, rest) = (fresh(new.bar, &mut known), fresh(new.rest, &mut known));
    let added: Vec<String> = known.difference(&before).cloned().collect();
    if added.is_empty() {
        return Ok(added);
    }
    let is_bare = own["roots"]["bookmark_bar"]["children"].as_array().is_none_or(Vec::is_empty);
    let folder = |inside: Vec<Mark>| if inside.is_empty() { Vec::new() } else { vec![Mark { name: title.into(), inside, ..Default::default() }] };
    let (bar, rest) = if is_bare { (bar, folder(rest)) } else { (folder([bar, rest].concat()), Vec::new()) };
    for (root, marks) in [("bookmark_bar", bar), ("other", rest)] {
        let place = &mut own["roots"][root]["children"];
        if !place.is_array() {
            *place = json!([]);
        }
        let written: Vec<Value> = marks.iter().map(|mark| written(mark, &mut next)).collect::<Result<_>>()?;
        place.as_array_mut().into_iter().for_each(|place| place.extend(written.iter().cloned()));
    }
    // The sum over everything is another one now. Without it the engine reads the file all the same.
    own.as_object_mut().map(|own| own.remove("checksum"));
    super::replace(file, serde_json::to_string_pretty(&own)?.as_bytes())?;
    Ok(added)
}

fn empty() -> Value {
    let place = |id: &str, guid: &str, name: &str| json!({ "children": [], "date_added": "0", "guid": guid, "id": id, "name": name, "type": "folder" });
    json!({ "version": 1, "roots": {
        "bookmark_bar": place("1", "0bc5d13f-2cba-5d74-951f-3f233fe6c908", "Bookmarks bar"),
        "other": place("2", "82b081ec-3dd3-529c-8475-ab6c344590dd", "Other bookmarks"),
        "synced": place("3", "4cf2e351-0e85-532b-bb37-df045d8f8d0f", "Mobile bookmarks"),
    } })
}

/// Which addresses there are, and the highest number that is taken.
fn survey(mark: &Value, known: &mut HashSet<String>, highest: &mut u64) {
    known.extend(mark["url"].as_str().map(String::from));
    *highest = (*highest).max(mark["id"].as_str().and_then(|id| id.parse().ok()).unwrap_or(0));
    mark["children"].as_array().into_iter().flatten().for_each(|mark| survey(mark, known, highest));
}

fn fresh(marks: Vec<Mark>, known: &mut HashSet<String>) -> Vec<Mark> {
    marks.into_iter().filter_map(|mut mark| match &mark.address {
        Some(address) => known.insert(address.clone()).then_some(mark),
        None => {
            mark.inside = fresh(mark.inside, known);
            (!mark.inside.is_empty()).then_some(mark)
        }
    }).collect()
}

fn written(mark: &Mark, highest: &mut u64) -> Result<Value> {
    *highest += 1;
    let guid = format!("{:?}", unsafe { windows::Win32::System::Com::CoCreateGuid() }?).to_lowercase();
    let mut all = json!({ "date_added": mark.added.to_string(), "guid": guid, "id": highest.to_string(), "name": mark.name });
    match &mark.address {
        Some(address) => (all["type"], all["url"]) = ("url".into(), address.as_str().into()),
        None => {
            let inside: Vec<Value> = mark.inside.iter().map(|mark| written(mark, highest)).collect::<Result<_>>()?;
            (all["type"], all["children"]) = ("folder".into(), inside.into());
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(address: &str) -> Mark {
        Mark { name: address.into(), address: Some(address.into()), added: 13_400_000_000_000_000, inside: Vec::new() }
    }

    fn folder(name: &str, inside: Vec<Mark>) -> Mark {
        Mark { name: name.into(), inside, ..Default::default() }
    }

    #[test]
    fn only_new_ones_are_added_and_only_once() {
        let file = std::env::temp_dir().join(format!("tangerine marks {}", std::process::id()));
        let marks = || Marks { bar: vec![page("https://a.example/"), folder("News", vec![page("https://b.example/")])], rest: vec![page("https://c.example/")] };
        assert_eq!(add(&file, "Brave", marks()).unwrap().len(), 3);
        let bar = chromium(&parsed(&file).unwrap()).unwrap();
        assert_eq!((bar.bar, bar.rest), (marks().bar, vec![folder("Brave", marks().rest)]));
        assert!(add(&file, "Brave", marks()).unwrap().is_empty(), "nothing comes twice");
        let more = Marks { bar: vec![page("https://a.example/"), page("https://d.example/")], rest: vec![folder("Old", vec![page("https://b.example/")])] };
        assert_eq!(add(&file, "Opera", more).unwrap(), ["https://d.example/"]);
        let now = chromium(&parsed(&file).unwrap()).unwrap();
        assert_eq!((now.bar.len(), now.bar.last()), (3, Some(&folder("Opera", vec![page("https://d.example/")]))));
        let text = std::fs::read_to_string(&file).unwrap();
        let ids: Vec<&str> = text.lines().filter_map(|line| line.trim().strip_prefix("\"id\": ")).collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len(), "every number is used once");
        std::fs::write(&file, "broken").unwrap();
        assert!(add(&file, "Opera", marks()).is_err() && std::fs::read(&file).unwrap() == b"broken", "what can't be read is left alone");
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn operas_other_places_come_along_without_its_bin() {
        let file = json!({ "roots": { "bookmark_bar": { "children": [] }, "custom_root": { "speedDial": { "children": [{ "type": "url", "name": "a", "url": "https://a.example/", "date_added": "5" }] }, "trash": { "children": [{ "type": "url", "name": "x", "url": "https://x.example/" }] } } } });
        let marks = chromium(&file).unwrap();
        assert_eq!((marks.rest.len(), marks.rest[0].name.as_str(), count(&marks.rest)), (1, "Speed Dial", 1));
        assert!(chromium(&json!({})).is_err());
    }
}
