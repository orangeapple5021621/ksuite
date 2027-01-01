//! What there is to say about files and folders, instead of the "Properties" of Windows.

mod details;
mod earlier;
mod program;
pub mod rights;
mod shortcut;
mod trust;

use super::tools::{self, complain, hidden, List};
use super::apps::{self, Changer};
use super::Page;
use crate::rows::{Group, Row};
use crate::{dates, picker, worker};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::FSCTL_SET_COMPRESSION;
use windows::Win32::System::SystemServices::{FILE_FILE_COMPRESSION, FILE_SUPPORTS_ENCRYPTION};
use windows::Win32::UI::Shell::*;

/// The files that the window is about.
static CHOSEN: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
/// What takes a while to find out, by its name. Nothing is known yet where there is no answer.
static SLOW: Mutex<Vec<(&str, Option<String>)>> = Mutex::new(Vec::new());
/// What is being done with everything in a folder, or what came out of it.
static WORK: Mutex<Option<(String, bool)>> = Mutex::new(None);
static MORE: List = List::new();

const FOLDER: &str = "\u{E8B7}";
const LOCK: &str = "\u{E72E}";

struct Count {
    files: AtomicUsize,
    folders: AtomicUsize,
    bytes: AtomicU64,
}

static COUNT: Count = Count { files: AtomicUsize::new(0), folders: AtomicUsize::new(0), bytes: AtomicU64::new(0) };

/// Settles what the window is about. A single dash stands for a list that another program hands over, one per line.
pub fn choose(files: &[&str]) {
    let all: Vec<PathBuf> = match files {
        ["-"] => std::io::stdin().lines().map_while(std::result::Result::ok).map(PathBuf::from).collect(),
        _ => files.iter().map(PathBuf::from).collect(),
    };
    *CHOSEN.lock().unwrap() = all.into_iter().map(|path| std::path::absolute(&path).unwrap_or(path)).collect();
}

/// Whether something is being counted or done that the page shows.
pub fn is_busy() -> bool {
    let counts = SLOW.lock().unwrap().iter().any(|(_, found)| found.is_none());
    counts || WORK.lock().unwrap().as_ref().is_some_and(|(_, runs)| *runs)
}

pub fn read() -> Vec<Group> {
    let chosen = CHOSEN.lock().unwrap().clone();
    let mut groups = match &chosen[..] {
        [] => Vec::new(),
        [one] if one.parent().is_none() => drive(one),
        [one] => match one.symlink_metadata() {
            Ok(about) => single(one, &about),
            Err(_) => vec![Group::new("", vec![Row::value("\u{E7BA}", "It is not there anymore", "").note(one.to_string_lossy())])],
        },
        many => several(many),
    };
    if let Some((words, _)) = &*WORK.lock().unwrap() {
        groups.insert(0, Group::new("", vec![Row::value("\u{E895}", words.clone(), "")]));
    }
    tools::with_trouble(groups)
}

fn single(path: &Path, about: &std::fs::Metadata) -> Vec<Group> {
    let mut groups = vec![Group::new("", head(path, about))];
    groups.extend(shortcut::group(path));
    groups.extend(program::group(path));
    groups.push(Group::new("How it is treated", treatment(&[path.into()])));
    if about.is_dir() {
        groups.push(Group::new("Folder", folder(path)));
    }
    let more = trust::rows(path, about.is_dir()).into_iter().chain(details::rows(path)).chain(rights::rows(path));
    groups.push(Group::new("More", more.collect()));
    groups.extend(earlier::group(path, about));
    groups
}

fn head(path: &Path, about: &std::fs::Metadata) -> Vec<Row> {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (own, parent) = (path.to_path_buf(), path.parent().unwrap_or(path).to_string_lossy().into_owned());
    let mut rows = vec![
        Row::field("", "Name", name, "A name", { let own = own.clone(); move |name| rename(&own, name) }).icon(picture(path)),
        Row::value("\u{E8EC}", "Kind", kind(path, about)),
        Row::button(FOLDER, "Where", "Show", move || kit::show_in_folder(&own)).note(parent),
    ];
    rows.extend(opener(path, about));
    rows.push(if about.is_dir() { inside(&[path.into()]) } else { size(path, about.len()) });
    for (title, time) in [("Made", about.creation_time()), ("Changed", about.last_write_time()), ("Opened last", about.last_access_time())] {
        rows.push(Row::value("\u{E823}", title, dates::moment(time)));
    }
    rows
}

/// What Windows shows for it: a small version of a photo, or the picture of its kind.
fn picture(path: &Path) -> String {
    format!("{}{}", kit::shelf::FILE, path.display())
}

fn kind(path: &Path, about: &std::fs::Metadata) -> String {
    let mut info = SHFILEINFOW::default();
    let size = size_of::<SHFILEINFOW>() as u32;
    unsafe { SHGetFileInfoW(&HSTRING::from(path), FILE_FLAGS_AND_ATTRIBUTES(0), Some(&mut info), size, SHGFI_TYPENAME) };
    let name = String::from_utf16_lossy(&info.szTypeName).trim_end_matches('\0').to_string();
    match ending(path) {
        Some(ending) if !about.is_dir() => format!("{name} ({ending})"),
        _ => name,
    }
}

/// Such as ".txt".
fn ending(path: &Path) -> Option<String> {
    Some(format!(".{}", path.extension()?.to_string_lossy().to_lowercase()))
}

/// Files that open themselves have no program to choose.
fn opener(path: &Path, about: &std::fs::Metadata) -> Option<Row> {
    const THEMSELVES: [&str; 14] = [".exe", ".com", ".bat", ".cmd", ".lnk", ".url", ".msi", ".scr", ".dll", ".sys", ".cpl", ".pif", ".appref-ms", ".msc"];
    let ending = ending(path).filter(|ending| !about.is_dir() && !THEMSELVES.contains(&ending.as_str()))?;
    let (name, file) = apps::opened_by(&ending);
    let (glyph, title) = ("\u{E7AC}", "Opens with");
    let row = match apps::changer(&ending) {
        Changer::Nobody => Row::value(glyph, title, ""),
        _ => Row::button(glyph, title, "Change\u{2026}", move || apps::choose_opener(&ending)),
    }.note(name);
    Some(if file.is_empty() { row } else { row.icon(file) })
}

fn size(path: &Path, bytes: u64) -> Row {
    let mut high = 0;
    let low = unsafe { GetCompressedFileSizeW(&HSTRING::from(path), Some(&mut high)) };
    let taken = (high as u64) << 32 | low as u64;
    let note = match taken {
        _ if low == INVALID_FILE_SIZE => format!("{} bytes", grouped(bytes)),
        0 if bytes > 0 => format!("{} bytes, none of them on this PC", grouped(bytes)),
        _ if taken < bytes => format!("{} bytes, takes {} on the drive", grouped(bytes), kit::amount(taken)),
        _ => format!("{} bytes", grouped(bytes)),
    };
    Row::value("\u{E9F9}", "Size", kit::amount(bytes)).note(note)
}

/// With a comma after every three digits.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// How much is in these. Goes on counting while the page shows what it has so far.
fn inside(places: &[PathBuf]) -> Row {
    let all = places.to_vec();
    let is_done = slowly("size", move || {
        [&COUNT.files, &COUNT.folders].into_iter().for_each(|number| number.store(0, Relaxed));
        COUNT.bytes.store(0, Relaxed);
        for place in &all {
            match place.symlink_metadata() {
                Ok(about) if about.is_dir() => count(place),
                Ok(about) => add(about.len()),
                Err(_) => {}
            }
        }
        String::new()
    }).is_some();
    let (files, folders, bytes) = (COUNT.files.load(Relaxed), COUNT.folders.load(Relaxed), COUNT.bytes.load(Relaxed));
    let many = |number: usize, one: &str| format!("{} {one}{}", grouped(number as u64), if number == 1 { "" } else { "s" });
    let more = if is_done { "" } else { ", counting on\u{2026}" };
    let folders = if folders > 0 { format!(" and {}", many(folders, "folder")) } else { String::new() };
    let note = format!("{}{folders}, {} bytes{more}", many(files, "file"), grouped(bytes));
    Row::value("\u{E9F9}", "Size", kit::amount(bytes)).note(note)
}

fn add(bytes: u64) {
    COUNT.files.fetch_add(1, Relaxed);
    COUNT.bytes.fetch_add(bytes, Relaxed);
}

/// Counts what is in a folder. Does not follow links, as what they lead to is somewhere else.
fn count(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(about) if about.is_dir() => {
                COUNT.folders.fetch_add(1, Relaxed);
                count(&entry.path());
            }
            Ok(about) => add(about.len()),
            Err(_) => {}
        }
    }
}

fn rename(path: &Path, name: &str) {
    let new = path.with_file_name(name);
    if name.is_empty() || new == path {
        return;
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) {
        return complain("A name cannot have any of these: \\ / : * ? \" < > |");
    }
    // Windows would replace a file that has this name already.
    let is_other = new.exists() && new.to_string_lossy().to_lowercase() != path.to_string_lossy().to_lowercase();
    if is_other {
        return complain("Something else there has this name already");
    }
    match std::fs::rename(path, &new) {
        Ok(()) => *CHOSEN.lock().unwrap() = vec![new],
        Err(_) => complain("It could not be renamed. It may be in use, or belong to somebody else"),
    }
}

/// What files and folders can be told to be.
#[derive(Clone, Copy, PartialEq)]
enum Treat {
    Locked,
    Hidden,
    Found,
    Small,
    Private,
}

impl Treat {
    fn is_on(self, attributes: u32) -> bool {
        match self {
            Self::Locked => attributes & FILE_ATTRIBUTE_READONLY.0 != 0,
            Self::Hidden => attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0,
            Self::Found => attributes & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED.0 == 0,
            Self::Small => attributes & FILE_ATTRIBUTE_COMPRESSED.0 != 0,
            Self::Private => attributes & FILE_ATTRIBUTE_ENCRYPTED.0 != 0,
        }
    }

    fn set(self, path: &Path, on: bool) -> Result<()> {
        let name = HSTRING::from(path);
        let about = path.symlink_metadata()?;
        let flag = match self {
            Self::Locked => FILE_ATTRIBUTE_READONLY,
            Self::Hidden => FILE_ATTRIBUTE_HIDDEN,
            Self::Found => FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
            Self::Small => return compress(path, on),
            Self::Private => return unsafe { if on { EncryptFileW(&name) } else { DecryptFileW(&name, None) } },
        }.0;
        let sets = on != (self == Self::Found);
        let attributes = if sets { about.file_attributes() | flag } else { about.file_attributes() & !flag };
        // Only these may be set this way.
        let allowed = (FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED | FILE_ATTRIBUTE_OFFLINE).0;
        let attributes = Some(attributes & allowed).filter(|left| *left != 0).unwrap_or(FILE_ATTRIBUTE_NORMAL.0);
        unsafe { SetFileAttributesW(&name, FILE_FLAGS_AND_ATTRIBUTES(attributes)) }
    }

    /// Does the same to everything in it. Returns how many it worked for, and how many not.
    fn set_all(self, path: &Path, on: bool) -> (usize, usize) {
        if self == Self::Private {
            return hidden::each(path, on);
        }
        let Ok(about) = path.symlink_metadata() else { return (0, 1) };
        if about.file_type().is_symlink() {
            return (0, 0);
        }
        // A folder that is locked only looks different, so that is for the files.
        let is_right = self.is_on(about.file_attributes()) == on || self == Self::Locked && about.is_dir();
        let worked = is_right || self.set(path, on).is_ok();
        let mut count = (worked as usize, !worked as usize);
        if about.is_dir() {
            for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
                let (done, left) = self.set_all(&entry.path(), on);
                count = (count.0 + done, count.1 + left);
            }
        }
        count
    }
}

fn compress(path: &Path, on: bool) -> Result<()> {
    // Folders only open with this flag.
    let file = std::fs::OpenOptions::new().access_mode(GENERIC_READ.0 | GENERIC_WRITE.0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0).open(path)?;
    let how = if on { COMPRESSION_FORMAT_DEFAULT.0 } else { COMPRESSION_FORMAT_NONE.0 } as u16;
    let mut given = 0;
    unsafe { DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_SET_COMPRESSION, Some((&raw const how).cast()), 2, None, 0, Some(&mut given), None) }
}

fn treatment(paths: &[PathBuf]) -> Vec<Row> {
    let all: Vec<_> = paths.iter().filter_map(|path| Some((path.clone(), path.symlink_metadata().ok()?))).collect();
    let folders = all.iter().any(|(_, about)| about.is_dir());
    let can = paths.first().map_or(0, |path| abilities(path));
    // Windows does not start anymore if its own files are squeezed or locked.
    let is_free = paths.iter().all(|path| hidden::may_be_encrypted(path));
    let switch = |glyph, title: &str, note: &str, what: Treat| {
        let on = !all.is_empty() && all.iter().all(|(_, about)| what.is_on(about.file_attributes()));
        let paths = paths.to_vec();
        Row::switch(glyph, title, on, move |on| treat(&paths, what, on)).note(note)
    };
    let mut rows = vec![switch("\u{ED1A}", "Hidden", "Only seen where hidden files are shown", Treat::Hidden)];
    if folders && !is_free {
        return rows;
    }
    if folders {
        for (title, label, on) in [("Protect the files in it", "Protect", true), ("Let the files in it be changed", "Allow", false)] {
            let paths = paths.to_vec();
            let row = Row::button(LOCK, title, label, move || treat(&paths, Treat::Locked, on));
            rows.push(if on { row.note("Programs then can only read them") } else { row });
        }
    } else {
        rows.push(switch(LOCK, "Protected", "Programs can only read it", Treat::Locked));
    }
    rows.push(switch("\u{E721}", "Search looks into it", "The search of Windows also finds what is written in it", Treat::Found));
    if can & FILE_FILE_COMPRESSION != 0 && is_free {
        rows.push(switch("\u{E73F}", "Takes less room", "Windows squeezes it on the drive. It opens a little slower", Treat::Small));
    }
    if can & FILE_SUPPORTS_ENCRYPTION != 0 && is_free {
        rows.push(switch("\u{E8D7}", "Only for you", "Encrypted, so that nobody else can open it. Keep a copy of the key: Settings, Tools, Encryption", Treat::Private));
    }
    rows
}

/// What the drive of a file can do.
fn abilities(path: &Path) -> u32 {
    let (mut root, mut flags) = ([0; 260], 0);
    unsafe {
        let found = GetVolumePathNameW(&HSTRING::from(path), &mut root).and_then(|_| GetVolumeInformationW(PCWSTR(root.as_ptr()), None, None, None, Some(&mut flags), None));
        if found.is_ok() { flags } else { 0 }
    }
}

/// A folder is hidden by itself; anything else is done to all that is in it.
fn treat(paths: &[PathBuf], what: Treat, on: bool) {
    let is_plain = what == Treat::Hidden || paths.iter().all(|path| !path.is_dir()) && what != Treat::Small;
    if is_plain {
        if paths.iter().any(|path| what.set(path, on).is_err()) {
            complain("That did not work. It may be in use, or belong to somebody else");
        }
        return;
    }
    let paths = paths.to_vec();
    work("Working on it\u{2026}", move || {
        let (done, left) = paths.iter().map(|path| what.set_all(path, on)).fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1));
        match left {
            0 => String::new(),
            _ => format!("Done for {}, but not for {} that are in use or belong to somebody else", grouped(done as u64), grouped(left as u64)),
        }
    });
}

/// Does something in the background and then shows what came out of it, if it has anything to say.
fn work(what: &str, act: impl FnOnce() -> String + Send + 'static) {
    *WORK.lock().unwrap() = Some((what.into(), true));
    std::thread::spawn(move || {
        worker::prepare();
        let result = act();
        *WORK.lock().unwrap() = Some((result, false)).filter(|(words, _)| !words.is_empty());
        worker::load(Page::File);
    });
}

/// Finds something out in the background, once. Returns nothing until it is known.
fn slowly(what: &'static str, find: impl FnOnce() -> String + Send + 'static) -> Option<String> {
    let mut slow = SLOW.lock().unwrap();
    if let Some((_, found)) = slow.iter().find(|(name, _)| *name == what) {
        return found.clone();
    }
    slow.push((what, None));
    std::thread::spawn(move || {
        worker::prepare();
        let found = find();
        if let Some(entry) = SLOW.lock().unwrap().iter_mut().find(|(name, _)| *name == what) {
            entry.1 = Some(found);
        }
        worker::load(Page::File);
    });
    None
}

/// What was found out, without looking for it now.
fn known(what: &str) -> Option<Option<String>> {
    SLOW.lock().unwrap().iter().find(|(name, _)| *name == what).map(|(_, found)| found.clone())
}

fn folder(path: &Path) -> Vec<Row> {
    let own = path.to_path_buf();
    let mut rows = vec![
        Row::button("\u{E8B9}", "A picture of its own", "Choose\u{2026}", { let own = own.clone(); move || if let Some(file) = picker::ask(picker::ICONS) {
            dress(&own, &file);
        } }).note("From an icon or a program"),
    ];
    if path.join("desktop.ini").exists() {
        rows.push(Row::button("\u{E8B7}", "The usual picture", "Back", move || dress(&own, "")));
    }
    rows.extend(elsewhere("\u{E968}", "Share it in the network", "Shares"));
    rows
}

/// Gives a folder the picture in a file, or takes its own one away.
fn dress(folder: &Path, file: &str) {
    let mut name: Vec<u16> = file.encode_utf16().chain([0]).collect();
    let mut wanted = SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: PWSTR(name.as_mut_ptr()),
        ..Default::default()
    };
    let worked = unsafe { SHGetSetFolderCustomSettings(&mut wanted, &HSTRING::from(folder), FCS_FORCEWRITE) };
    if worked.is_err() {
        complain("Windows did not let the folder have that picture");
    }
}

/// Leads to a page of Settings.
fn elsewhere(glyph: &'static str, title: &str, page: &'static str) -> Option<Row> {
    let settings = kit::sibling("ksettings.exe")?;
    Some(Row::program(glyph, title, settings, page))
}

fn drive(root: &Path) -> Vec<Group> {
    let shown = format!("{}\\", root.to_string_lossy().trim_end_matches('\\'));
    let place = HSTRING::from(&shown);
    let (mut label, mut system, mut total, mut free) = ([0; 64], [0; 32], 0, 0);
    let is_there = unsafe {
        GetVolumeInformationW(&place, Some(&mut label), None, None, None, Some(&mut system)).and_then(|_| GetDiskFreeSpaceExW(&place, None, Some(&mut total), Some(&mut free)))
    };
    if is_there.is_err() {
        return vec![Group::new("", vec![Row::value("\u{EDA2}", format!("Nothing is in {shown}"), "")])];
    }
    let text = |units: &[u16]| String::from_utf16_lossy(units).trim_end_matches('\0').to_string();
    let full = 1.0 - free as f32 / total.max(1) as f32;
    let name = match shown.strip_suffix(":\\") {
        Some(letter) => {
            let letter = letter.to_uppercase();
            Row::field("", "Name", text(&label), "No name", move |name| tools::ask(&["part", &letter, "name", name]))
        }
        None => Row::value("", text(&label), "").note(shown.clone()),
    };
    let head = vec![
        name.icon(picture(root)),
        Row::meter("\u{EDA2}", "Used", full, format!("{:.0}%", full * 100.0)).note(format!("{} free of {}", kit::amount(free), kit::amount(total))),
        Row::value("\u{E8EC}", "Kept as", text(&system)),
    ];
    let more = [("\u{E74D}", "Clean it up", "Storage"), ("\u{EDA2}", "Letter, size, checking and formatting", "Disks"), ("\u{E72E}", "Encrypt it", "Encryption")];
    vec![Group::new("", head), Group::new("More", more.into_iter().filter_map(|(glyph, title, page)| elsewhere(glyph, title, page)).collect())]
}

fn several(paths: &[PathBuf]) -> Vec<Group> {
    let parent = paths[0].parent().filter(|parent| paths.iter().all(|path| path.parent() == Some(*parent)));
    let head = vec![
        Row::value("\u{E8B3}", format!("{} chosen", paths.len()), ""),
        Row::value(FOLDER, "Where", "").note(parent.map_or("In different folders".into(), |parent| parent.to_string_lossy().into_owned())),
        inside(paths),
    ];
    vec![Group::new("", head), Group::new("How they are treated", treatment(paths))]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("ksettings {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        std::fs::write(folder.join("a.txt"), "x".repeat(200_000)).unwrap();
        std::fs::write(folder.join("inside/b.txt"), "text").unwrap();
        folder
    }

    #[test]
    fn numbers_are_grouped() {
        assert_eq!([0, 12, 999, 1000, 1234567].map(grouped), ["0", "12", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn files_are_treated_as_told_and_back() {
        let folder = place("treats");
        let (one, is) = (folder.join("a.txt"), |path: &Path, what: Treat| what.is_on(path.symlink_metadata().unwrap().file_attributes()));
        for what in [Treat::Locked, Treat::Hidden, Treat::Found] {
            let before = is(&one, what);
            what.set(&one, !before).unwrap();
            assert_eq!(is(&one, what), !before);
            what.set(&one, before).unwrap();
            assert_eq!(is(&one, what), before);
        }
        if abilities(&folder) & FILE_FILE_COMPRESSION != 0 {
            assert_eq!(Treat::Small.set_all(&folder, true), (4, 0));
            assert!(is(&one, Treat::Small) && is(&folder.join("inside/b.txt"), Treat::Small));
            assert_eq!(Treat::Small.set_all(&folder, false), (4, 0));
            assert!(!is(&one, Treat::Small) && !is(&folder, Treat::Small));
        }
        assert_eq!(Treat::Locked.set_all(&folder, true), (4, 0));
        assert!(std::fs::write(&one, "new").is_err() && !is(&folder, Treat::Locked));
        Treat::Locked.set_all(&folder, false);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_folder_gets_a_picture_and_loses_it() {
        worker::prepare();
        let folder = place("dressed");
        let note = || std::fs::read(folder.join("desktop.ini")).map(|bytes| String::from_utf8_lossy(&bytes).replace('\0', "")).unwrap_or_default();
        dress(&folder, r"C:\Windows\System32\shell32.dll");
        assert!(note().contains("shell32.dll"));
        dress(&folder, "");
        assert!(!note().contains("shell32.dll"), "{}", note());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_page_says_what_is_there() {
        let folder = place("pages");
        let titles = |path: &Path| single(path, &path.symlink_metadata().unwrap()).iter().flat_map(|group| group.rows.iter().map(|row| row.title.clone())).collect::<Vec<_>>();
        let file = titles(&folder.join("a.txt"));
        assert!(["Name", "Kind", "Where", "Opens with", "Size", "Changed", "Protected"].iter().all(|title| file.iter().any(|has| has == title)), "{file:?}");
        assert!(titles(&folder).iter().any(|title| title == "A picture of its own"));
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert_eq!(treatment(&[windows]).len(), 1, "what is in it is left alone");
        count(&folder);
        assert!(COUNT.files.load(Relaxed) >= 2 && COUNT.bytes.load(Relaxed) >= 200_004);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
