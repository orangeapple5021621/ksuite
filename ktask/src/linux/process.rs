//! Looks at one process and changes it.

use super::sample::{began, words_of, Line};
use crate::process::{About, Change};
use crate::sample::Process;
use kit::hours;
use rustix::param::clock_ticks_per_second;
use rustix::process::{getpriority_process, kill_process, setpriority_process, Pid, Signal};
use rustix::thread::{sched_getaffinity, sched_setaffinity, CpuSet};
use std::os::unix::fs::MetadataExt;
use std::sync::OnceLock;

/// From patient to pushy, as the kernel counts it.
pub const PRIORITIES: [(&str, i32); 5] = [("Lowest", 19), ("Low", 10), ("Normal", 0), ("Raised", -5), ("High", -10)];

impl About {
    pub fn read(process: &Process, all: &[Process]) -> Self {
        let mut facts = vec![format!("Started {}", moment(process.started))];
        // The id of a parent that is gone may belong to a younger process by now.
        let parent = all.iter().find(|other| other.id == process.parent && other.started <= process.started);
        facts.extend(parent.map(|parent| format!("by {}", parent.file)));
        let folder = format!("/proc/{}", process.id);
        let first = std::fs::File::open(format!("{folder}/exe")).and_then(|mut file| {
            let mut first = [0; 5];
            std::io::Read::read_exact(&mut file, &mut first).map(|()| first)
        });
        facts.extend(first.ok().and_then(|first| bits(&first)).map(String::from));
        if std::fs::metadata(&folder).is_ok_and(|about| about.uid() == 0) {
            facts.push("as administrator".into());
        }
        facts.extend(std::fs::read_dir(format!("{folder}/fd")).ok().map(|open| format!("{} open files", open.count())));
        let mut about = Self {
            title: kit::program::description(&process.path).unwrap_or_default(),
            command: words_of(process.id).iter().map(|word| quoted(word)).collect::<Vec<_>>().join(" "),
            facts: facts.join("  \u{B7}  "),
            ..Default::default()
        };
        about.refresh(process);
        about
    }

    /// Reads again what can change while it is looked at.
    pub fn refresh(&mut self, process: &Process) {
        if let Some(id) = Pid::from_raw(process.id as i32).filter(|_| is_still(process)) {
            self.priority = getpriority_process(Some(id)).ok().map(nearest);
            let mine = sched_getaffinity(Some(id)).ok().map(|set| numbers(&set));
            self.cores = cores().iter().position(|(_, mask)| mine == Some(mask & every()));
        }
    }
}

fn quoted(word: &str) -> String {
    if word.is_empty() || word.contains(char::is_whitespace) { format!("\"{word}\"") } else { word.into() }
}

fn bits(first: &[u8; 5]) -> Option<&'static str> {
    match first {
        [0x7F, b'E', b'L', b'F', 2] => Some("64-bit"),
        [0x7F, b'E', b'L', b'F', 1] => Some("32-bit"),
        _ => None,
    }
}

fn nearest(own: i32) -> usize {
    (0..PRIORITIES.len()).min_by_key(|i| (PRIORITIES[*i].1 - own).abs()).unwrap_or(2)
}

fn numbers(set: &CpuSet) -> usize {
    (0..usize::BITS as usize).filter(|core| set.is_set(*core)).fold(0, |mask, core| mask | 1 << core)
}

/// Every core that is switched on.
fn every() -> usize {
    static EVERY: OnceLock<usize> = OnceLock::new();
    *EVERY.get_or_init(|| said("/sys/devices/system/cpu/online").unwrap_or(usize::MAX))
}

fn said(path: &str) -> Option<usize> {
    std::fs::read_to_string(path).ok().map(|text| listed(&text)).filter(|mask| *mask != 0)
}

/// A list such as "0-3,8".
fn listed(text: &str) -> usize {
    let ends = |part: &str| match part.trim().split_once('-') {
        Some((first, last)) => Some((first.parse::<usize>().ok()?, last.parse::<usize>().ok()?)),
        None => part.trim().parse().ok().map(|one| (one, one)),
    };
    text.split(',').filter_map(ends).flat_map(|(first, last)| first..=last).filter(|core| *core < usize::BITS as usize).fold(0, |mask, core| mask | 1 << core)
}

/// The kinds of core this processor has and which ones they are. Just one entry if they are all alike.
pub fn cores() -> &'static [(&'static str, usize)] {
    static CORES: OnceLock<Vec<(&str, usize)>> = OnceLock::new();
    CORES.get_or_init(|| {
        let kinds = [("Fast", "/sys/devices/cpu_core/cpus"), ("Frugal", "/sys/devices/cpu_atom/cpus")].map(|(name, path)| said(path).map(|mask| (name, mask)));
        let mut all = vec![("All", usize::MAX)];
        if kinds.iter().all(Option::is_some) {
            all.extend(kinds.into_iter().flatten());
        }
        all
    })
}

/// Whether it is still there, and its id belongs to nobody else by now.
pub fn is_still(process: &Process) -> bool {
    Line::of(process.id).is_some_and(|line| line.started == process.started)
}

/// The day and time, or only the time if it is from today.
fn moment(ticks: u64) -> String {
    let (then, now) = (hours::local(began() + ticks * 1000 / clock_ticks_per_second()), hours::local(hours::now()));
    crate::view::moment(&then, &now)
}

/// False if that needs more rights.
pub fn make(process: &Process, change: Change) -> bool {
    let Some(id) = Pid::from_raw(process.id as i32).filter(|_| is_still(process)) else { return false };
    // The kernel keeps both for every thread on its own.
    let threads = || {
        let all = std::fs::read_dir(format!("/proc/{}/task", process.id)).into_iter().flatten().flatten();
        all.filter_map(|one| Pid::from_raw(one.file_name().to_str()?.parse().ok()?))
    };
    match change {
        Change::Priority(to) => PRIORITIES.get(to).is_some_and(|(_, value)| threads().fold(true, |all, id| setpriority_process(Some(id), *value).is_ok() && all)),
        Change::Cores(to) => cores().get(to).is_some_and(|(_, mask)| {
            let mut set = CpuSet::new();
            (0..usize::BITS as usize).filter(|core| mask & every() & 1 << core != 0).for_each(|core| set.set(core));
            threads().fold(true, |all, id| sched_setaffinity(Some(id), &set).is_ok() && all)
        }),
        Change::Pause(on) => kill_process(id, if on { Signal::STOP } else { Signal::CONT }).is_ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_kernel_writes_is_understood() {
        assert_eq!((listed("0-3,8\n"), listed("2"), listed("")), (0b1_0000_1111, 0b100, 0));
        assert_eq!([0, 19, 12, -11, -4].map(nearest), [2, 0, 1, 4, 3]);
        assert_eq!((quoted("a b"), quoted("ab"), bits(&[0x7F, b'E', b'L', b'F', 2]), bits(b"#!/bi")), ("\"a b\"".into(), "ab".into(), Some("64-bit"), None));
        assert!(every() != 0 && every() != usize::MAX);
    }
}
