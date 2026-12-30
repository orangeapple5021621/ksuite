//! Every setting of Windows and its programs as it lies in the registry, instead of `regedit`.

use super::{complain, List};
use crate::pages::Page;
use crate::regfile::{self, Step, Value, ROOTS};
use crate::rows::{Group, Row};
use crate::{admin, picker, worker};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows::Win32::System::Registry::*;

/// More keys than this are only shown by searching for them.
const SHOWN: usize = 300;
const FOUND: usize = 200;
/// A value larger than this is not edited in one line.
const EDITABLE: usize = 4096;
const UNDOS: usize = 20;
/// Between the lines of a value that has several.
const BETWEEN: &str = " | ";
const KINDS: [(&str, u32); 5] = [("Text", REG_SZ.0), ("Number", REG_DWORD.0), ("Text with %names%", REG_EXPAND_SZ.0), ("Lines", REG_MULTI_SZ.0), ("Bytes", REG_BINARY.0)];

static LIST: List = List::new();
/// The key that is shown. Nothing means the roots.
static PLACE: Mutex<String> = Mutex::new(String::new());
static BACK: Mutex<Vec<Vec<Step>>> = Mutex::new(Vec::new());
static NEW: Mutex<(usize, String)> = Mutex::new((0, String::new()));
static HITS: Mutex<Option<(String, Vec<Hit>)>> = Mutex::new(None);
/// Goes up with every search, so that an older one notices that it is no longer wanted.
static SEARCH: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone)]
struct Hit {
    key: String,
    what: String,
}

pub fn read() -> Vec<Group> {
    let place = PLACE.lock().unwrap().clone();
    let mut groups = vec![Group::new("", top(&place))];
    if let Some((words, hits)) = HITS.lock().unwrap().clone() {
        groups.push(results(&words, hits));
        return groups;
    }
    if place.is_empty() {
        groups.push(Group::new("", ROOTS.map(|(name, short, _)| key_row(name.into(), name).note(short)).to_vec()));
        return groups;
    }
    let Some((root, rest)) = regfile::root(&place) else { return groups };
    groups.push(Group::new("Values", values(&place, kit::registry::values(root, rest))));
    let mut keys = kit::registry::subkeys(root, rest);
    keys.sort_by_key(|name| name.to_lowercase());
    let count = keys.len();
    keys.retain(|name| LIST.fits(name));
    let mut rows = Vec::new();
    if count > 12 {
        rows.push(LIST.search("Name of a key"));
    }
    let more = keys.len().saturating_sub(SHOWN);
    rows.extend(keys.iter().take(SHOWN).map(|name| key_row(format!("{place}\\{name}"), name)));
    if more > 0 {
        rows.push(Row::value("", format!("And {more} more"), "").note("Type a part of the name above to find them"));
    }
    if !rows.is_empty() {
        groups.push(Group::new(format!("Keys, {count}"), rows));
    }
    groups.push(Group::new("This key", whole(&place)));
    groups
}

fn top(place: &str) -> Vec<Row> {
    let mut rows = vec![Row::field("\u{E8B7}", "Where", place, r"HKCU\Software\...", |text| match address(text) {
        _ if text.trim().is_empty() => go(""),
        Some(path) => go(&path),
        None => complain("There is no such key, or it may not be read"),
    })];
    if !place.is_empty() {
        let above = place.rsplit_once('\\').map_or("", |(above, _)| above).to_string();
        let name = if above.is_empty() { "The roots".into() } else { above.clone() };
        rows.push(Row::button("\u{E74A}", "One up", "Go", move || go(&above)).note(name));
    }
    let about = if place.is_empty() { "In all that belongs to you. Go to a key first to search it instead" } else { "In this key and everything below, in names and in texts" };
    let start = place.to_string();
    rows.push(Row::field("\u{E721}", "Find", "", "Any words", move |text| find(if start.is_empty() { ROOTS[0].0 } else { &start }, text)).note(about));
    if !BACK.lock().unwrap().is_empty() {
        rows.push(Row::button("\u{E7A7}", "Take the last change back", "Undo", || {
            let last = BACK.lock().unwrap().pop();
            if let Some(steps) = last.filter(|steps| !carry_out(steps)) {
                BACK.lock().unwrap().push(steps);
            }
        }));
    }
    if place.is_empty() {
        rows.push(Row::button("\u{E8B5}", "Take in a file", "Choose", || if let Some(path) = picker::ask(picker::REGISTRY) {
            take_in(&path);
        }).note("A .reg file. It says first what is in it"));
        rows.extend(waiting());
    }
    rows
}

fn address(text: &str) -> Option<String> {
    regfile::spelled(&regfile::tidy(text)?)
}

fn go(path: &str) {
    SEARCH.fetch_add(1, Relaxed);
    *HITS.lock().unwrap() = None;
    *PLACE.lock().unwrap() = path.into();
    LIST.reset();
}

fn key_row(path: String, name: &str) -> Row {
    Row::fold("\u{E8B7}", name, false, move || go(&path))
}

fn values(place: &str, mut names: Vec<String>) -> Vec<Row> {
    names.sort_by_key(|name| name.to_lowercase());
    let mut rows: Vec<Row> = names.iter().filter_map(|name| Some(one(place, name, regfile::get(place, name)?))).flatten().collect();
    let (kind, _) = *NEW.lock().unwrap();
    rows.push(Row::pick("\u{E710}", "A new value of the kind", KINDS.map(|(name, _)| name.to_string()).to_vec(), kind, |kind| NEW.lock().unwrap().0 = kind));
    let place = place.to_string();
    rows.push(Row::field("", "Its name", "", "Then it can be opened above", move |name| if !name.is_empty() {
        if regfile::get(&place, name).is_some() {
            return complain("There is a value with this name already");
        }
        let kind = KINDS[NEW.lock().unwrap().0].1;
        let bytes = if kind == REG_DWORD.0 { vec![0; 4] } else if kind == REG_BINARY.0 { Vec::new() } else { regfile::text_bytes("") };
        change(vec![Step::Set(place.clone(), name.into(), Value { kind, bytes })]);
        LIST.open(name);
    }));
    rows
}

fn one(place: &str, name: &str, value: Value) -> Vec<Row> {
    let title = if name.is_empty() { "(Default)" } else { name };
    let shown = shown(&value);
    let short: String = shown.chars().take(300).collect();
    LIST.entry(name, "\u{E8A5}", title, if short.is_empty() { "Empty".into() } else { short }, || {
        let own = (place.to_string(), name.to_string());
        let mut rows = Vec::new();
        if value.bytes.len() <= EDITABLE && can_be_edited(&value) {
            let (own, kind) = (own.clone(), value.kind);
            rows.push(Row::field("", kind_name(value.kind), shown.clone(), "Nothing", move |text| match parsed(kind, text) {
                Some(bytes) => _ = change(vec![Step::Set(own.0.clone(), own.1.clone(), Value { kind, bytes })]),
                None => complain("That does not fit into a value of this kind"),
            }).note(hint(kind)));
        } else {
            rows.push(Row::value("", kind_name(value.kind), format!("{} bytes", value.bytes.len())));
        }
        rows.push(Row::button("", "Copy it", "Copy", move || kit::input::copy(&shown)));
        rows.push(Row::careful("", "Remove this value", "Delete", move || _ = change(vec![Step::ValueGone(own.0.clone(), own.1.clone())])));
        rows
    })
}

fn kind_name(kind: u32) -> String {
    KINDS.iter().find(|(_, own)| *own == kind).map_or_else(|| if kind == REG_QWORD.0 { "Large number".into() } else { format!("Kind {kind}") }, |(name, _)| name.to_string())
}

fn hint(kind: u32) -> &'static str {
    match REG_VALUE_TYPE(kind) {
        REG_DWORD | REG_QWORD => "As it is, or with 0x in front",
        REG_MULTI_SZ => "Lines with | between them",
        REG_SZ | REG_EXPAND_SZ => "",
        _ => "Two digits from 0 to f for each byte",
    }
}

pub fn shown(value: &Value) -> String {
    match (REG_VALUE_TYPE(value.kind), value.bytes.as_slice()) {
        (REG_SZ | REG_EXPAND_SZ, bytes) => regfile::as_text(bytes),
        (REG_MULTI_SZ, bytes) => regfile::as_text(bytes).split('\0').collect::<Vec<_>>().join(BETWEEN),
        (REG_DWORD, &[a, b, c, d]) => u32::from_le_bytes([a, b, c, d]).to_string(),
        (REG_QWORD, bytes) if bytes.len() == 8 => u64::from_le_bytes(std::array::from_fn(|i| bytes[i])).to_string(),
        (_, bytes) => bytes.iter().take(EDITABLE).map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" "),
    }
}

/// Only what comes out of the field again as it went in.
fn can_be_edited(value: &Value) -> bool {
    parsed(value.kind, &shown(value)).is_some_and(|bytes| Value { kind: value.kind, bytes } == *value)
}

fn parsed(kind: u32, text: &str) -> Option<Vec<u8>> {
    let number = |text: &str| text.strip_prefix("0x").map_or_else(|| text.parse().ok(), |digits| u64::from_str_radix(digits, 16).ok());
    match REG_VALUE_TYPE(kind) {
        REG_SZ | REG_EXPAND_SZ => Some(regfile::text_bytes(text)),
        REG_MULTI_SZ => Some(if text.is_empty() { vec![0; 2] } else { regfile::text_bytes(&(text.split('|').map(str::trim).collect::<Vec<_>>().join("\0") + "\0")) }),
        REG_DWORD => Some(u32::try_from(number(&text.to_lowercase())?).ok()?.to_le_bytes().to_vec()),
        REG_QWORD => Some(number(&text.to_lowercase())?.to_le_bytes().to_vec()),
        _ => {
            let digits: Vec<u8> = text.bytes().filter(|byte| !byte.is_ascii_whitespace() && *byte != b',').collect();
            (digits.len() % 2 == 0).then(|| digits.chunks(2).map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()).collect()).flatten()
        }
    }
}

fn whole(place: &str) -> Vec<Row> {
    let [add, copy, save, gone] = [(); 4].map(|_| place.to_string());
    let mut rows = vec![
        Row::field("\u{E710}", "A new key in it", "", "Its name", move |name| if !name.is_empty() {
            if name.contains('\\') {
                return complain("A name cannot have a \\ in it");
            }
            change(vec![Step::Key(format!("{add}\\{name}"))]);
        }),
        Row::button("\u{E8C8}", "Copy its address", "Copy", move || kit::input::copy(&copy)),
        Row::button("\u{E74E}", "Save it as a file", "Save", move || save_as_file(&save)).note("With everything below it, in Documents. Taking the file in brings it back"),
    ];
    if regfile::may_go(place) {
        rows.push(Row::careful("\u{E74D}", "Remove this key", "Delete", move || {
            if change(vec![Step::KeyGone(gone.clone())]) {
                go(gone.rsplit_once('\\').map_or("", |(above, _)| above));
            }
        }).note("With everything below it. Programs and Windows itself may need it"));
    }
    rows
}

fn save_as_file(place: &str) {
    let Some(steps) = regfile::all_of(place) else { return complain("That is too much for one file") };
    let name: String = place.rsplit('\\').next().unwrap_or(place).chars().map(|c| if c.is_alphanumeric() || " -_.".contains(c) { c } else { '_' }).collect();
    let folder = std::path::Path::new(&std::env::var_os("USERPROFILE").unwrap_or_default()).join("Documents");
    let file = (1..).map(|i| folder.join(if i == 1 { format!("{name}.reg") } else { format!("{name} {i}.reg") })).find(|file| !file.exists()).unwrap_or_default();
    match save(&file, &steps) {
        Ok(()) => crate::open(&folder.to_string_lossy(), ""),
        Err(_) => complain("The file could not be written"),
    }
}

pub fn save(file: &std::path::Path, steps: &[Step]) -> std::io::Result<()> {
    let units: Vec<u8> = std::iter::once(0xFEFF).chain(regfile::write(steps).encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(file, units)
}

/// Carries it out and remembers how to take it back.
pub fn change(steps: Vec<Step>) -> bool {
    let back = regfile::undo(&steps);
    let done = carry_out(&steps);
    if let Some(back) = back.filter(|_| done) {
        let mut all = BACK.lock().unwrap();
        all.push(back);
        let old = all.len().saturating_sub(UNDOS);
        all.drain(..old);
    }
    done
}

fn carry_out(steps: &[Step]) -> bool {
    // Windows guards some keys against the person they belong to.
    let done = regfile::is_own(steps) && regfile::apply(steps).is_ok() || with_rights(&regfile::write(&regfile::by_owner(steps))).unwrap_or(false);
    if !done {
        complain("That did not work, or it was not allowed");
    }
    done
}

/// The change waits in a file for the copy with administrator rights. Another program could write into that file
/// meanwhile, so what has to be in it is said on the way that no other program can change.
fn with_rights(text: &str) -> Option<bool> {
    let file = std::env::temp_dir().join(format!("ksettings {}.reg", std::process::id()));
    std::fs::write(&file, text).ok()?;
    let done = admin::ask(&["registry", file.to_str()?, &sum(text.as_bytes())?]);
    let _ = std::fs::remove_file(file);
    Some(done)
}

/// This runs with administrator rights.
pub fn run(file: &str, expected: &str) -> bool {
    let Ok(text) = std::fs::read(file) else { return false };
    let steps = sum(&text).filter(|sum| sum == expected).and_then(|_| regfile::read(std::str::from_utf8(&text).ok()?));
    steps.is_some_and(|steps| regfile::apply(&steps).is_ok())
}

fn sum(bytes: &[u8]) -> Option<String> {
    let mut sum = [0; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut sum) }.ok().ok()?;
    Some(sum.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Opens the page at this key.
pub fn show(path: &str) {
    go(path);
    worker::go(Page::Registry);
}

/// A file that waits for a yes: its name and what is in it.
static FILE: Mutex<Option<(String, Vec<Step>)>> = Mutex::new(None);

/// Reads a file and asks whether to take it in.
pub fn take_in(path: &str) {
    let text = std::fs::read(path).ok().map(|bytes| match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => regfile::as_text(rest),
        bytes => String::from_utf8_lossy(bytes).into_owned(),
    });
    match text.and_then(|text| regfile::read(&text)) {
        Some(steps) => *FILE.lock().unwrap() = Some((path.into(), steps)),
        None => complain("That is no file for the registry"),
    }
}

fn waiting() -> Vec<Row> {
    let Some((path, steps)) = FILE.lock().unwrap().clone() else { return Vec::new() };
    let count = |fits: fn(&Step) -> bool| steps.iter().filter(|step| fits(step)).count();
    let (set, gone) = (count(|step| matches!(step, Step::Set(..))), count(|step| matches!(step, Step::KeyGone(_) | Step::ValueGone(..))));
    let mut places: Vec<&str> = steps.iter().map(Step::key).collect();
    places.dedup();
    let more = if places.len() > 3 { format!(" and {} more", places.len() - 3) } else { String::new() };
    let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
    let does = match (set, gone) {
        (0, _) => format!("Removes {}", some(gone, "thing")),
        (_, 0) => format!("Writes {}", some(set, "value")),
        _ => format!("Writes {} and removes {}", some(set, "value"), some(gone, "thing")),
    };
    let first = places.iter().take(3).copied().collect::<Vec<_>>().join(", ");
    vec![
        Row::careful("\u{E8B5}", format!("Take in {name}"), "Take in", move || {
            if change(steps.clone()) {
                *FILE.lock().unwrap() = None;
                if let Some(Step::Set(key, ..)) = steps.iter().find(|step| matches!(step, Step::Set(..))) {
                    go(key);
                }
            }
        }).note(format!("{does} in {first}{more}. Only take in what you trust")),
        Row::button("", "Leave it", "Forget", || *FILE.lock().unwrap() = None),
    ]
}

fn some(count: usize, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

fn find(start: &str, words: &str) {
    let words = words.trim().to_lowercase();
    if words.is_empty() {
        return;
    }
    if let Some(path) = address(&words) {
        return go(&path);
    }
    let turn = SEARCH.fetch_add(1, Relaxed) + 1;
    *HITS.lock().unwrap() = Some((format!("Looks for \u{201C}{words}\u{201D}\u{2026}"), Vec::new()));
    let start = start.to_string();
    std::thread::spawn(move || {
        let hits = search(&start, &words, &|| SEARCH.load(Relaxed) == turn);
        if SEARCH.load(Relaxed) == turn {
            let title = match hits.len() {
                0 => format!("Nothing with \u{201C}{words}\u{201D} in {start}"),
                FOUND => format!("The first {FOUND} places with \u{201C}{words}\u{201D}"),
                count => format!("\u{201C}{words}\u{201D}, {count}"),
            };
            *HITS.lock().unwrap() = Some((title, hits));
            worker::load(Page::Registry);
        }
    });
}

fn search(start: &str, words: &str, goes_on: &dyn Fn() -> bool) -> Vec<Hit> {
    let (mut hits, mut waiting) = (Vec::new(), vec![start.to_string()]);
    while let Some(path) = waiting.pop().filter(|_| hits.len() < FOUND && goes_on()) {
        let Some((root, rest)) = regfile::root(&path) else { continue };
        if path != start && path.rsplit('\\').next().is_some_and(|name| name.to_lowercase().contains(words)) {
            hits.push(Hit { key: path.clone(), what: "The key itself".into() });
        }
        for name in kit::registry::values(root, rest) {
            let Some(value) = regfile::get(&path, &name) else { continue };
            let is_text = [REG_SZ.0, REG_EXPAND_SZ.0, REG_MULTI_SZ.0].contains(&value.kind);
            let text = if is_text { shown(&value) } else { String::new() };
            if name.to_lowercase().contains(words) || text.to_lowercase().contains(words) {
                let name = if name.is_empty() { "(Default)".into() } else { name };
                hits.push(Hit { key: path.clone(), what: format!("{name}: {}", shown(&value).chars().take(120).collect::<String>()) });
            }
        }
        waiting.extend(kit::registry::subkeys(root, rest).into_iter().rev().map(|name| format!("{path}\\{name}")));
    }
    hits.truncate(FOUND);
    hits
}

fn results(title: &str, hits: Vec<Hit>) -> Group {
    let mut rows = vec![Row::button("\u{E711}", "Back to the key", "Close", || {
        SEARCH.fetch_add(1, Relaxed);
        *HITS.lock().unwrap() = None;
    })];
    rows.extend(hits.into_iter().map(|hit| {
        let name = hit.what.clone();
        Row::fold("\u{E8B7}", hit.key.clone(), false, move || go(&hit.key)).note(name)
    }));
    Group::new(title, rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_shown_can_be_typed() {
        let same = |kind: REG_VALUE_TYPE, bytes: &[u8], text: &str| {
            assert_eq!(shown(&Value { kind: kind.0, bytes: bytes.to_vec() }), text);
            assert_eq!(parsed(kind.0, text).as_deref(), Some(bytes), "{text}");
        };
        same(REG_DWORD, &[255, 0, 0, 0], "255");
        same(REG_QWORD, &[0, 0, 0, 0, 1, 0, 0, 0], "4294967296");
        same(REG_BINARY, &[1, 0xAB], "01 ab");
        same(REG_SZ, &regfile::text_bytes("C:\\x \"y\""), "C:\\x \"y\"");
        same(REG_MULTI_SZ, &regfile::text_bytes("one\0two\0"), "one | two");
        same(REG_MULTI_SZ, &[0, 0], "");
        assert_eq!(parsed(REG_DWORD.0, "0xFF"), Some(vec![255, 0, 0, 0]));
        for (kind, wrong) in [(REG_DWORD, "4294967296"), (REG_DWORD, "-1"), (REG_BINARY, "abc"), (REG_BINARY, "zz")] {
            assert_eq!(parsed(kind.0, wrong), None, "{wrong}");
        }
        assert!(!can_be_edited(&Value { kind: REG_MULTI_SZ.0, bytes: regfile::text_bytes("a|b\0") }), "it would come out as two lines");
    }

    #[test]
    fn the_search_finds_names_and_texts() {
        let start = r"HKEY_CURRENT_USER\Software\ksuite test\search";
        let set = |key: &str, name: &str, text: &str| Step::Set(format!("{start}{key}"), name.into(), Value { kind: 1, bytes: regfile::text_bytes(text) });
        regfile::apply(&[set("", "Orange", "1"), set(r"\deep\ORANGES", "x", "y"), set(r"\deep", "x", "an orange")]).unwrap();
        let hits = search(start, "orange", &|| true);
        assert_eq!(hits.len(), 3);
        assert!(search(start, "orange", &|| false).is_empty() && search(start, "apple", &|| true).is_empty());
        regfile::apply(&[Step::KeyGone(start.into())]).unwrap();
    }

    #[test]
    fn the_copy_with_rights_only_takes_what_was_meant() {
        let file = std::env::temp_dir().join(format!("ksettings test {}.reg", std::process::id()));
        let (own, empty) = (file.to_str().unwrap(), "Windows Registry Editor Version 5.00");
        std::fs::write(&file, empty).unwrap();
        let expected = sum(empty.as_bytes()).unwrap();
        assert!(run(own, &expected) && !run(own, "") && !run("no such file", &expected));
        std::fs::write(&file, format!("{empty}\r\n[HKEY_CURRENT_USER\\Software\\ksuite test\\smuggled]")).unwrap();
        assert!(!run(own, &expected) && !regfile::exists(r"HKEY_CURRENT_USER\Software\ksuite test\smuggled"));
        std::fs::remove_file(file).unwrap();
    }
}
