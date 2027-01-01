//! Finds files and folders by their names while somebody types in Start. No list of them is kept anywhere: it goes
//! through the folders anew, first those in which people keep things, and forgets everything once Start closes.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::os::windows::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM};
use windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};
use windows::Win32::UI::Shell::*;

/// The most that are told about.
const MOST: usize = 8;
/// Nobody has as many, but a broken folder may seem to.
const ENOUGH: usize = 2_000_000;
const TELL_AGAIN: Duration = Duration::from_millis(90);
/// A folder on a network drive that is switched off would hold up all others.
const PATIENCE: Duration = Duration::from_millis(700);
/// Full of what programs keep for themselves.
const DULL: [&str; 3] = ["node_modules", "__pycache__", "site-packages"];
/// Programs put this file into folders that they can fill again at any time.
const CACHE: &str = "CACHEDIR.TAG";
const NOBODY: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub is_folder: bool,
    pub score: i32,
}

/// What was found for which words.
type Answer = Arc<Mutex<(String, Vec<Found>)>>;

pub struct Hunt {
    /// Once this is gone, the hunt is over.
    words: Sender<String>,
    answer: Answer,
}

impl Hunt {
    /// Calls `tell` from another thread whenever there is something new.
    pub fn start(tell: impl Fn() + Send + 'static) -> Self {
        let (words, asked) = channel();
        let answer = Answer::default();
        let into = answer.clone();
        std::thread::spawn(move || Ground::new(roots()).search(&asked, &into, &tell));
        Self { words, answer }
    }

    pub fn ask(&self, words: &str) {
        let _ = self.words.send(words.into());
    }

    /// The best of what is known so far. Until the answer to these words is there, what still fits of the last one.
    pub fn found(&self, words: &str) -> Vec<Found> {
        let answer = self.answer.lock().unwrap();
        let mut found = answer.1.clone();
        if answer.0 != words {
            let sought = Sought::new(words);
            found.retain(|found| found.path.file_name().is_some_and(|name| sought.score(&name.to_string_lossy(), 0).is_some()));
        }
        found
    }
}

/// The words in the form in which names are compared.
struct Sought {
    whole: String,
    words: Vec<String>,
}

impl Sought {
    fn new(text: &str) -> Self {
        let whole = text.trim().to_lowercase();
        Self { words: whole.split_whitespace().map(String::from).collect(), whole }
    }

    /// The same kind of number that programs get. None if the name does not fit.
    fn score(&self, name: &str, depth: u8) -> Option<i32> {
        let letters = self.whole.chars().count();
        if letters < 2 || name.len() < self.whole.len() {
            return None;
        }
        let name = name.to_lowercase();
        let is_start = |at: usize| !name[..at].ends_with(char::is_alphanumeric);
        let quality = match name.find(&self.whole) {
            Some(0) if name.len() == self.whole.len() || name.rfind('.') == Some(self.whole.len()) => 880,
            Some(0) => 560,
            Some(_) if name.match_indices(&self.whole).any(|(at, _)| is_start(at)) => 400,
            Some(_) if letters > 2 => 200,
            None if self.words.len() > 1 && self.words.iter().all(|word| name.contains(word)) => 300,
            _ => return None,
        };
        Some(quality - depth as i32 * 8 - name.chars().count().min(80) as i32 / 2)
    }
}

/// Small, as there can be more than a million of them.
struct Entry {
    /// Where its name begins in `names`.
    from: u32,
    length: u16,
    depth: u8,
    is_folder: bool,
    /// The folder it lies in, as a place in the same list. Those that are entered first have none, and their whole path as a name.
    within: u32,
}

#[derive(Default)]
struct Ground {
    entries: Vec<Entry>,
    names: String,
    /// Folders to look into, the nearest first.
    open: BinaryHeap<Reverse<(u8, u32)>>,
    /// Folders that are not entered from the one they lie in, by their name.
    known: HashMap<String, Vec<PathBuf>>,
}

impl Ground {
    /// Each folder with how far away it counts as.
    fn new(roots: Vec<(PathBuf, u8)>) -> Self {
        let mut ground = Self::default();
        // Nobody looks for a part of Windows, and the suite keeps those that it has replaced.
        let place = |name| std::env::var_os(name).map(PathBuf::from);
        let (windows, kept) = (place("SystemRoot"), place("ProgramFiles").map(|programs| programs.join("K Suite")));
        for root in roots.iter().map(|(root, _)| root).chain(&windows).chain(&kept) {
            let name = root.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
            ground.known.entry(name).or_default().push(root.clone());
        }
        roots.iter().for_each(|(root, depth)| ground.add(&root.to_string_lossy(), NOBODY, *depth, true));
        ground
    }

    fn add(&mut self, name: &str, within: u32, depth: u8, is_folder: bool) {
        if is_folder {
            self.open.push(Reverse((depth, self.entries.len() as u32)));
        }
        self.entries.push(Entry { from: self.names.len() as u32, length: name.len() as u16, depth, is_folder, within });
        self.names.push_str(name);
    }

    fn name(&self, entry: &Entry) -> &str {
        &self.names[entry.from as usize..][..entry.length as usize]
    }

    fn path(&self, at: u32) -> PathBuf {
        let entry = &self.entries[at as usize];
        if entry.within == NOBODY { self.name(entry).into() } else { self.path(entry.within).join(self.name(entry)) }
    }

    fn judge(&self, at: u32, sought: &Sought) -> Option<(i32, u32)> {
        let entry = &self.entries[at as usize];
        let name = self.name(entry).rsplit('\\').next().unwrap_or_default();
        sought.score(name, entry.depth).map(|score| (score, at))
    }

    /// Reads one more folder. False if none is left.
    fn step(&mut self) -> bool {
        let Some(Reverse((depth, at))) = self.open.pop().filter(|_| self.entries.len() < ENOUGH) else { return false };
        let inside: Vec<_> = std::fs::read_dir(self.path(at)).into_iter().flatten().flatten().collect();
        if inside.iter().any(|entry| entry.file_name() == CACHE) {
            return true;
        }
        for entry in inside {
            let Ok(about) = entry.metadata() else { continue };
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_hidden = about.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 || name.starts_with(['.', '$']);
            let lower = name.to_lowercase();
            let is_known = || self.known.get(&lower).is_some_and(|roots| roots.iter().any(|root| root.as_os_str().eq_ignore_ascii_case(entry.path())));
            if is_hidden || DULL.contains(&lower.as_str()) || is_known() {
                continue;
            }
            // Links to other folders do not count as folders. They would lead around in circles.
            self.add(&name, at, depth.saturating_add(1), about.is_dir());
        }
        true
    }

    fn search(mut self, asked: &Receiver<String>, answer: &Answer, tell: &impl Fn()) {
        let (mut words, mut sought) = (String::new(), Sought::new(""));
        let (mut best, mut seen): (Vec<(i32, u32)>, usize) = (Vec::new(), 0);
        let (mut is_new, mut is_done, mut told) = (false, false, Instant::now() - TELL_AGAIN);
        loop {
            let next = if is_done && !is_new { asked.recv().map_err(|_| TryRecvError::Disconnected) } else { asked.try_recv() };
            match next {
                Ok(next) => {
                    (words, sought) = (next.clone(), Sought::new(&next));
                    (best, seen, is_new) = (Vec::new(), 0, true);
                    continue;
                }
                Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            }
            let fresh = (seen..self.entries.len()).filter_map(|at| self.judge(at as u32, &sought));
            let before = best.clone();
            best.extend(fresh);
            best.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            best.truncate(MOST);
            seen = self.entries.len();
            is_new |= best != before;
            if is_new && (is_done || told.elapsed() >= TELL_AGAIN) {
                let found = best.iter().map(|(score, at)| Found { path: self.path(*at), is_folder: self.entries[*at as usize].is_folder, score: *score });
                *answer.lock().unwrap() = (words.clone(), found.collect());
                tell();
                (is_new, told) = (false, Instant::now());
            }
            is_done = is_done || !self.step();
        }
    }
}

/// Where people keep things, then everything else of theirs, then all drives. Few look for a file of a program.
fn roots() -> Vec<(PathBuf, u8)> {
    let own = [&FOLDERID_Desktop, &FOLDERID_Documents, &FOLDERID_Downloads, &FOLDERID_Pictures, &FOLDERID_Videos, &FOLDERID_Music];
    let programs = ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(std::env::var_os).map(PathBuf::from);
    let letters = unsafe { GetLogicalDrives() };
    let drives = (0..26).filter(|at| letters >> at & 1 == 1).map(|at| format!("{}:\\", (b'A' + at) as char));
    let here = drives.filter(|drive| [DRIVE_FIXED, DRIVE_REMOVABLE].contains(&unsafe { GetDriveTypeW(&HSTRING::from(drive)) }));
    let near = own.into_iter().filter_map(kit::folder::known).map(|root| (root, 0)).chain(kit::folder::known(&FOLDERID_Profile).map(|root| (root, 2)));
    let mut all: Vec<(PathBuf, u8)> = near.chain(here.map(|drive| (drive.into(), 3))).chain(programs.map(|root| (root, 9))).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    all.dedup_by(|later, first| later.0 == first.0);
    let there = kit::in_time(PATIENCE, all.clone(), |(root, _)| root.is_dir());
    all.into_iter().zip(there).filter(|(_, there)| *there == Some(true)).map(|(root, _)| root).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_names_come_first() {
        let sought = Sought::new("tax 2026");
        let score = |name| sought.score(name, 1);
        let order = [score("Tax 2026.pdf"), score("tax 2026 draft.pdf"), score("My tax 2026.pdf"), score("2026 income tax.pdf")];
        assert!(order.is_sorted_by(|a, b| a > b && b.is_some()), "{order:?}");
        assert_eq!((score("tax.pdf"), Sought::new("t").score("tax.pdf", 0), Sought::new("ax").score("tax.pdf", 0)), (None, None, None));
        assert!(Sought::new("report").score("report.docx", 1) > Sought::new("report").score("report.docx", 6));
    }

    #[test]
    fn it_goes_through_the_folders() {
        let home = std::env::temp_dir().join(format!("kshell hunt {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for folder in [r"Letters\Old", r"build\deep", "node_modules", "Letters"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
            std::fs::write(home.join(folder).join("garden plan.txt"), "").unwrap();
        }
        std::fs::write(home.join("build").join(CACHE), "").unwrap();
        let (told, heard) = channel();
        let (words, asked) = channel();
        let answer = Answer::default();
        words.send("gard".to_string()).unwrap();
        words.send("garden".to_string()).unwrap();
        let (ground, into) = (Ground::new(vec![(home.join("Letters"), 0), (home.clone(), 2)]), answer.clone());
        let worker = std::thread::spawn(move || ground.search(&asked, &into, &move || _ = told.send(())));
        let wanted = [r"Letters\garden plan.txt", r"Letters\Old\garden plan.txt"].map(|file| home.join(file));
        let found = || answer.lock().unwrap().1.iter().map(|found| found.path.clone()).collect::<Vec<_>>();
        while found() != wanted {
            heard.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        words.send("old".to_string()).unwrap();
        while answer.lock().unwrap().0 != "old" {
            heard.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        assert!(answer.lock().unwrap().1[0].is_folder);
        drop(words);
        worker.join().unwrap();
        std::fs::remove_dir_all(home).unwrap();
    }

    /// `cargo test --release -p kshell hunt_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn hunt_speed() {
        let begin = Instant::now();
        let (mut ground, mut reached) = (Ground::new(roots()), 0);
        while ground.step() {
            let next = ground.open.peek().map_or(u8::MAX, |next| next.0.0);
            if next > reached {
                println!("{reached} steps away: {} entries after {:.1?}", ground.entries.len(), begin.elapsed());
                reached = next;
            }
        }
        println!("{} KB for them", (ground.entries.capacity() * size_of::<Entry>() + ground.names.capacity()) >> 10);
        let (begin, sought) = (Instant::now(), Sought::new("report"));
        let count = (0..ground.entries.len() as u32).filter_map(|at| ground.judge(at, &sought)).count();
        println!("{count} fit, after {:.1?}", begin.elapsed());
    }
}
