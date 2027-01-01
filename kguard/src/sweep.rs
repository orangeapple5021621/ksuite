//! Looks through the whole PC, or only where trouble usually sits.

use crate::guard::{edition, Guard};
use crate::process;
use crate::scanner::{Scanner, Verdict};
use crate::{clock, journal, sniff};
use std::collections::BTreeSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT};
use windows::Win32::System::Threading::IDLE_PRIORITY_CLASS;

#[derive(Default)]
pub struct Sweep {
    is_running: AtomicBool,
    is_stopping: AtomicBool,
    seen: AtomicU64,
    checked: AtomicU64,
    bad: AtomicU64,
    odd: AtomicU64,
    now: Mutex<String>,
}

impl Sweep {
    /// What the pages of Settings show.
    pub fn line(&self) -> Vec<String> {
        let number = |value: &AtomicU64| value.load(Relaxed).to_string();
        vec!["sweep".into(), (self.is_running.load(Relaxed) as u8).to_string(), number(&self.seen), number(&self.checked), number(&self.bad), number(&self.odd), self.now.lock().unwrap().clone()]
    }

    pub fn stop(&self) {
        self.is_stopping.store(true, Relaxed);
    }
}

/// `what` is `quick`, `full` or a path. False if one runs already.
pub fn start(guard: &Arc<Guard>, what: &str) -> bool {
    let sweep = &guard.sweep;
    if sweep.is_running.swap(true, Relaxed) {
        return false;
    }
    sweep.is_stopping.store(false, Relaxed);
    [&sweep.seen, &sweep.checked, &sweep.bad, &sweep.odd].iter().for_each(|count| count.store(0, Relaxed));
    let (guard, what) = (guard.clone(), what.to_string());
    std::thread::spawn(move || {
        run(&guard, &what);
        let sweep = &guard.sweep;
        let count = |value: &AtomicU64| value.load(Relaxed);
        let (bad, odd, checked) = (count(&sweep.bad), count(&sweep.odd), count(&sweep.checked));
        let title = match (sweep.is_stopping.load(Relaxed), bad) {
            (true, _) => "The scan was stopped".into(),
            (_, 0) => "The scan found nothing dangerous".into(),
            (_, 1) => "The scan found one dangerous file".into(),
            _ => format!("The scan found {bad} dangerous files"),
        };
        let doubts = match odd {
            0 => String::new(),
            1 => ". One of them looks odd".into(),
            _ => format!(". {odd} of them look odd"),
        };
        guard.events.add("scan", title, format!("{checked} files looked at{doubts}"), &what);
        if !sweep.is_stopping.load(Relaxed) && ["quick", "full"].contains(&what.as_str()) {
            clock::note(&guard);
        }
        let _ = guard.known.save(&edition(&guard.home));
        sweep.now.lock().unwrap().clear();
        sweep.is_running.store(false, Relaxed);
    });
    true
}

fn run(guard: &Arc<Guard>, what: &str) {
    let options = guard.options();
    // Reading waits for the disk most of the time, so even the quiet way uses two.
    let cores = std::thread::available_parallelism().map_or(4, |cores| cores.get());
    let threads = match options.get("speed") {
        "fast" => cores.saturating_sub(1).max(2),
        "normal" => (cores / 2).max(2),
        _ => 2,
    };
    let (queue, files) = sync_channel::<PathBuf>(256);
    let files = Arc::new(Mutex::new(files));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let files = files.clone();
            scope.spawn(move || work(guard, &files));
        }
        let mut offer = |path: PathBuf| {
            guard.sweep.seen.fetch_add(1, Relaxed);
            !guard.sweep.is_stopping.load(Relaxed) && queue.send(path).is_ok()
        };
        for place in places(what) {
            if place.is_dir() { walk(&place, &mut offer); } else { offer(place); }
        }
        drop(queue);
    });
}

fn work(guard: &Guard, files: &Mutex<Receiver<PathBuf>>) {
    let options = guard.options();
    let (engine, rules) = guard.patient.parts();
    let scanner = Scanner::new(engine, rules, IDLE_PRIORITY_CLASS);
    loop {
        let Ok(path) = files.lock().unwrap().recv() else { return };
        if guard.sweep.is_stopping.load(Relaxed) || path.starts_with(&guard.home) || options.is_skipped(&path) || !sniff::is_worth_it(&path, options.is("deep")) {
            continue;
        }
        *guard.sweep.now.lock().unwrap() = path.to_string_lossy().into_owned();
        match guard.check(&path, &scanner) {
            Some(Verdict::Bad) => _ = guard.sweep.bad.fetch_add(1, Relaxed),
            Some(Verdict::Odd) => _ = guard.sweep.odd.fetch_add(1, Relaxed),
            _ => {}
        }
        guard.sweep.checked.fetch_add(1, Relaxed);
        if options.get("speed") == "quiet" {
            std::thread::sleep(Duration::from_millis(3));
        }
    }
}

fn places(what: &str) -> Vec<PathBuf> {
    match what {
        "full" => journal::disks().into_iter().map(|letter| PathBuf::from(format!("{letter}:\\"))).collect(),
        "quick" => {
            let running: BTreeSet<PathBuf> = process::all().into_iter().filter_map(process::path).collect();
            let users = std::fs::read_dir(PathBuf::from(std::env::var_os("SystemDrive").unwrap_or("C:".into())).join("\\Users")).into_iter().flatten().flatten();
            let homes: Vec<PathBuf> = users.map(|user| user.path()).filter(|path| path.is_dir()).collect();
            let inner = ["Downloads", "Desktop", r"AppData\Local\Temp", r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup"];
            let mut all: Vec<PathBuf> = running.into_iter().collect();
            all.extend(crate::hooks::programs());
            all.extend(homes.iter().flat_map(|home| inner.iter().map(move |place| home.join(place))));
            // Thieves settle right here, one folder below everything else that belongs there.
            all.extend(homes.iter().flat_map(|home| [home.join(r"AppData\Roaming"), home.join(r"AppData\Local"), home.join("AppData\\LocalLow")]).flat_map(|folder| programs_near(&folder)));
            all.push(PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Startup"));
            all
        }
        path => vec![path.into()],
    }
}

/// Programs and scripts in a folder and in the folders right below it.
fn programs_near(folder: &Path) -> Vec<PathBuf> {
    let list = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect::<Vec<_>>();
    let near = list(folder);
    let below: Vec<PathBuf> = near.iter().filter(|path| path.is_dir()).flat_map(|path| list(path)).collect();
    near.into_iter().chain(below).filter(|path| path.file_name().is_some_and(|name| sniff::is_risky(&name.to_string_lossy()))).collect()
}

/// Links are not followed, or some folders would never end, and files that only lie in the cloud stay there.
fn walk(folder: &Path, offer: &mut dyn FnMut(PathBuf) -> bool) -> bool {
    let mut folders = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(about) = entry.metadata() else { continue };
        if about.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0) != 0 {
            continue;
        }
        match about.is_dir() {
            true => folders.push(entry.path()),
            false => if !offer(entry.path()) { return false },
        }
    }
    folders.iter().all(|folder| walk(folder, offer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_is_offered_until_somebody_says_stop() {
        let place = std::env::temp_dir().join(format!("kguard walk {}", std::process::id()));
        std::fs::create_dir_all(place.join("a").join("b")).unwrap();
        for file in ["1.exe", "a/2.exe", "a/b/3.txt"] {
            std::fs::write(place.join(file), "x").unwrap();
        }
        let mut seen = 0;
        assert!(walk(&place, &mut |_| { seen += 1; true }) && seen == 3);
        assert!(!walk(&place, &mut |_| false));
        assert_eq!(programs_near(&place).len(), 2);
        std::fs::remove_dir_all(place).unwrap();
    }
}
