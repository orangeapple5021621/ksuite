//! Reading, sorting, searching and watching folders.

use kit::Win;
use std::cmp::Ordering;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::StrCmpLogicalW;

const MOST_FOUND: usize = 2000;
/// Set on files that would have to be downloaded before they can be read.
const IN_THE_CLOUD: u32 = 0x0040_0000 | 0x0004_0000 | 0x1000;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub folder: bool,
    pub size: u64,
    /// 100 ns steps since 1601, as Windows stores it.
    pub modified: u64,
    pub attributes: u32,
    /// For search results: the folder it was found in, seen from the open one.
    pub within: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    Name,
    Modified,
    Size,
    Type,
}

impl Entry {
    fn read(file: &std::fs::DirEntry) -> Option<Self> {
        // On Windows this comes with the listing and costs nothing extra.
        let about = file.metadata().ok()?;
        let attributes = about.file_attributes();
        Some(Self {
            name: file.file_name().to_string_lossy().into_owned(),
            path: file.path(),
            folder: attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0,
            size: about.file_size(),
            modified: about.last_write_time(),
            attributes,
            within: None,
        })
    }

    pub fn hidden(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_HIDDEN.0 != 0
    }

    /// Windows' own bookkeeping files, never worth showing.
    fn protected(&self) -> bool {
        self.hidden() && self.attributes & FILE_ATTRIBUTE_SYSTEM.0 != 0
    }

    pub fn in_the_cloud(&self) -> bool {
        self.attributes & IN_THE_CLOUD != 0
    }

    pub fn ending(&self) -> String {
        if self.folder { String::new() } else { extension(&self.name).to_lowercase() }
    }

    /// The name people see: shortcuts lose their ending.
    pub fn label(&self) -> &str {
        match extension(&self.name).to_lowercase().as_str() {
            "lnk" | "url" if !self.folder => &self.name[..self.name.len() - 4],
            _ => &self.name,
        }
    }

    pub fn stem_length(&self) -> usize {
        let ending = if self.folder { "" } else { extension(&self.name) };
        self.name.len() - if ending.is_empty() { 0 } else { ending.len() + 1 }
    }
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(stem, ending)| if stem.is_empty() { "" } else { ending })
}

pub fn read(folder: &Path) -> std::io::Result<Vec<Entry>> {
    let files = std::fs::read_dir(folder)?;
    Ok(files.flatten().filter_map(|file| Entry::read(&file)).filter(|e| !e.protected()).collect())
}

/// Folders first, then by the chosen column; names count like people do (2 before 10).
pub fn sort(entries: Vec<Entry>, by: By, down: bool) -> Vec<Entry> {
    let mut named: Vec<_> = entries.into_iter().map(|e| (HSTRING::from(&e.name), e)).collect();
    named.sort_by(|(a_name, a), (b_name, b)| {
        let order = match by {
            By::Name => Ordering::Equal,
            By::Modified => a.modified.cmp(&b.modified),
            By::Size => a.size.cmp(&b.size),
            By::Type => a.ending().cmp(&b.ending()),
        };
        let order = order.then_with(|| unsafe { StrCmpLogicalW(a_name, b_name) }.cmp(&0));
        a.within.is_some().cmp(&b.within.is_some()).then(b.folder.cmp(&a.folder)).then(if down { order.reverse() } else { order })
    });
    named.into_iter().map(|(_, entry)| entry).collect()
}

/// Looks through all subfolders on a thread of its own, one search at a time.
#[derive(Default)]
pub struct Search {
    turn: Arc<AtomicU32>,
    pub found: Arc<Mutex<Vec<Entry>>>,
}

impl Search {
    pub fn stop(&self) {
        self.turn.fetch_add(1, Relaxed);
        self.found.lock().unwrap().clear();
    }

    /// Posts `message` to `win` whenever there are new results.
    pub fn start(&self, folder: PathBuf, text: &str, hidden: bool, win: Win, message: u32) {
        self.stop();
        let (turn, found, text) = (self.turn.clone(), self.found.clone(), text.to_lowercase());
        let (mine, window) = (turn.load(Relaxed), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let win = Win { hwnd: HWND(window as *mut _) };
            let mut left = vec![folder.clone()];
            let mut total = 0;
            while let Some(next) = left.pop() {
                let Ok(entries) = read(&next) else { continue };
                let within = next.strip_prefix(&folder).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
                let mut hits = Vec::new();
                for mut entry in entries.into_iter().filter(|e| hidden || !e.hidden()) {
                    // Links to other folders could lead round in circles.
                    if entry.folder && entry.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                        left.push(entry.path.clone());
                    }
                    if !within.is_empty() && entry.name.to_lowercase().contains(&text) {
                        entry.within = Some(within.clone());
                        hits.push(entry);
                    }
                }
                if turn.load(Relaxed) != mine {
                    return;
                }
                if !hits.is_empty() {
                    total += hits.len();
                    let mut found = found.lock().unwrap();
                    let quiet = found.is_empty();
                    found.append(&mut hits);
                    if quiet {
                        win.post(message, mine as usize, 0);
                    }
                }
                if total >= MOST_FOUND {
                    return;
                }
            }
        });
    }
}

/// Posts a message to the window soon after anything in the watched folder changes.
pub struct Watch {
    stop: HANDLE,
}

impl Watch {
    pub fn new(folder: &Path, win: Win, message: u32) -> Option<Self> {
        Self::of(folder, win, message, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE)
    }

    /// Tells when the folder itself may have been moved away or renamed, of which it knows nothing.
    pub fn above(folder: &Path, win: Win, message: u32) -> Option<Self> {
        Self::of(folder.parent()?, win, message, FILE_NOTIFY_CHANGE_DIR_NAME)
    }

    fn of(folder: &Path, win: Win, message: u32, wanted: FILE_NOTIFY_CHANGE) -> Option<Self> {
        unsafe {
            let changes = FindFirstChangeNotificationW(&HSTRING::from(folder.as_os_str()), false, wanted).ok()?;
            let stop = CreateEventW(None, true, false, None).ok()?;
            let handles = [changes.0 as isize, stop.0 as isize];
            let window = win.hwnd.0 as isize;
            std::thread::spawn(move || {
                let [changes, stop] = handles.map(|h| HANDLE(h as *mut _));
                while WaitForMultipleObjects(&[stop, changes], false, INFINITE).0 == 1 {
                    // Copies and downloads change a folder many times a second.
                    if WaitForSingleObject(stop, 250) == WAIT_OBJECT_0 {
                        break;
                    }
                    let is_there = FindNextChangeNotification(changes).is_ok();
                    Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
                    if !is_there {
                        break;
                    }
                }
                let _ = FindCloseChangeNotification(changes);
                let _ = CloseHandle(stop);
            });
            Some(Self { stop })
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.stop) };
    }
}

pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let digits = if unit == 0 || value >= 100.0 { 0 } else if value >= 10.0 { 1 } else { 2 };
    format!("{value:.digits$} {}", UNITS[unit])
}

pub fn date(stamp: u64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let stamp = FILETIME { dwLowDateTime: stamp as u32, dwHighDateTime: (stamp >> 32) as u32 };
    let (mut utc, mut at) = Default::default();
    unsafe {
        if FileTimeToSystemTime(&stamp, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut at)).is_err() {
            return String::new();
        }
    }
    let now = unsafe { GetLocalTime() };
    if (at.wYear, at.wMonth, at.wDay) == (now.wYear, now.wMonth, now.wDay) {
        return format!("Today {:02}:{:02}", at.wHour, at.wMinute);
    }
    format!("{} {} {}", at.wDay, MONTHS[(at.wMonth as usize).clamp(1, 12) - 1], at.wYear)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, folder: bool, size: u64) -> Entry {
        Entry { name: name.into(), path: name.into(), folder, size, modified: size, attributes: 0, within: None }
    }

    #[test]
    fn folders_come_first_and_numbers_count() {
        let all = vec![entry("b10.txt", false, 1), entry("b2.txt", false, 9), entry("zoo", true, 0), entry("a.txt", false, 5)];
        let names = |all: &[Entry]| all.iter().map(|e| e.name.clone()).collect::<Vec<_>>();
        let all = sort(all, By::Name, false);
        assert_eq!(names(&all), ["zoo", "a.txt", "b2.txt", "b10.txt"]);
        let all = sort(all, By::Size, true);
        assert_eq!(names(&all), ["zoo", "b2.txt", "a.txt", "b10.txt"]);
    }

    #[test]
    fn names_and_sizes_read_well() {
        assert_eq!(entry("Game.lnk", false, 0).label(), "Game");
        assert_eq!(entry("photo.final.png", false, 0).stem_length(), 11);
        assert_eq!((entry(".gitignore", false, 0).stem_length(), entry("v1.2", true, 0).stem_length()), (10, 4));
        assert_eq!((size(512).as_str(), size(1500).as_str(), size(20 << 30).as_str()), ("512 bytes", "1.46 KB", "20.0 GB"));
    }

    #[test]
    fn search_looks_into_subfolders_only_for_new_names() {
        let base = std::env::temp_dir().join(format!("kfiles-search-{}", std::process::id()));
        std::fs::create_dir_all(base.join("one/two")).unwrap();
        for file in ["Here-note.txt", "one/note A.txt", "one/two/NOTE b.txt", "one/other.txt"] {
            std::fs::write(base.join(file), "x").unwrap();
        }
        let search = Search::default();
        search.start(base.clone(), "note", false, Win { hwnd: HWND::default() }, 0);
        let mut found = Vec::new();
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            found.append(&mut search.found.lock().unwrap());
        }
        let mut names: Vec<_> = found.iter().map(|e| (e.name.as_str(), e.within.as_deref().unwrap())).collect();
        names.sort();
        assert_eq!(names, [("NOTE b.txt", "one\\two"), ("note A.txt", "one")]);
        std::fs::remove_dir_all(base).unwrap();
    }
}
