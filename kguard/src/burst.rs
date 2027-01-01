//! Notices when somebody locks files one after the other to ask for money. All of them get a strange ending
//! behind their usual one.

use crate::guard::Guard;
use crate::process::{self, Held};
use crate::{hooks, sniff};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MOST: usize = 25;
const WITHIN: Duration = Duration::from_secs(20);
/// What people would miss.
const DEAR: [&str; 24] = [
    "docx", "doc", "xlsx", "xls", "pptx", "ppt", "pdf", "txt", "jpg", "jpeg", "png", "mp4", "mov", "mp3", "wav", "psd", "blend", "zip", "rbxl", "rbxm", "odt", "csv", "json", "kra",
];
/// Endings that good programs put behind.
const USUAL: [&str; 14] = ["tmp", "bak", "old", "part", "partial", "crdownload", "download", "gz", "zst", "br", "orig", "temp", "swp", "back"];

#[derive(Default)]
pub struct Burst {
    seen: Mutex<HashMap<String, VecDeque<Instant>>>,
    pub held: Mutex<Vec<(PathBuf, Held)>>,
    /// When it was last told that somebody unknown does it.
    puzzled: Mutex<Option<Instant>>,
}

impl Burst {
    /// The strange ending, if this file is one too many.
    fn is_too_many(&self, name: &str, now: Instant) -> Option<String> {
        let mut parts = name.rsplit('.');
        let (last, before) = (parts.next()?.to_lowercase(), parts.next()?.to_lowercase());
        parts.next()?;
        if !DEAR.contains(&before.as_str()) || USUAL.contains(&last.as_str()) || DEAR.contains(&last.as_str()) || sniff::is_risky(name) || sniff::is_dull(name) {
            return None;
        }
        let mut seen = self.seen.lock().unwrap();
        seen.retain(|_, times| times.back().is_some_and(|time| now.duration_since(*time) < WITHIN));
        let times = seen.entry(last.clone()).or_default();
        times.push_back(now);
        while times.front().is_some_and(|time| now.duration_since(*time) > WITHIN) {
            times.pop_front();
        }
        (times.len() >= MOST).then(|| {
            times.clear();
            last
        })
    }
}

/// Whether the user could not decide anything without it.
fn asks(program: &Path) -> bool {
    let of_the_suite = |home: PathBuf| ["kshell.exe", "ksettings.exe"].iter().any(|name| home.join(r"AppData\Local\ksuite").join(name).as_os_str().eq_ignore_ascii_case(program));
    hooks::homes().into_iter().any(of_the_suite)
}

/// Holds whoever writes most right now and is not known to be good. The user decides what comes then.
pub fn look(guard: &Guard, name: &str) {
    let Some(ending) = guard.burst.is_too_many(name, Instant::now()) else { return };
    let before: HashMap<u32, u64> = process::all().into_iter().filter_map(|id| Some((id, process::written(id)?))).collect();
    std::thread::sleep(Duration::from_millis(150));
    let mut busy: Vec<(u64, u32)> = before.into_iter().filter_map(|(id, was)| Some((process::written(id)?.saturating_sub(was), id))).filter(|(written, _)| *written > 0).collect();
    busy.sort_by(|a, b| b.cmp(a));
    for (_, id) in busy.into_iter().take(12) {
        let Some(path) = process::path(id).filter(|path| !process::is_ours(path) && !asks(path) && guard.scanner.signer(path).is_none()) else { continue };
        if let Some(held) = Held::new(id) {
            guard.burst.held.lock().unwrap().push((path.clone(), held));
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            guard.events.add("locking", format!("{name} is locking your files"), format!("Many files got the ending .{ending} within seconds. It stands still until you decide."), path.to_string_lossy());
            return;
        }
    }
    if guard.burst.puzzled.lock().unwrap().replace(Instant::now()).is_some_and(|last| last.elapsed() < Duration::from_secs(60)) {
        return;
    }
    guard.events.add("locking", "Something is locking your files", format!("Many files got the ending .{ending} within seconds, but the program is not known."), "");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_strange_endings_in_a_row_count() {
        let (burst, now) = (Burst::default(), Instant::now());
        let count = |name: &dyn Fn(usize) -> String| (0..60).filter(|i| burst.is_too_many(&name(*i), now).is_some()).count();
        assert_eq!(count(&|i| format!("Letter {i}.docx.lockd")), 2);
        assert_eq!(count(&|i| format!("Letter {i}.docx.tmp")), 0);
        assert_eq!(count(&|i| format!("Letter {i}.docx")), 0);
        assert_eq!(count(&|i| format!("libwindows{i}.rmeta.x")), 0);
        let slowly = (0..60).filter(|i| burst.is_too_many(&format!("a{i}.pdf.slow"), now + Duration::from_secs(2 * *i as u64)).is_some()).count();
        assert_eq!(slowly, 0);
    }
}
