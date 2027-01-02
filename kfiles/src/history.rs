//! What was done with files, so that it can be undone from any window and from the desktop.

use crate::native::bin::holds;
use crate::native::record;
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How much can be undone.
const KEPT: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Was at the first place and is at the second now.
    Moved(PathBuf, PathBuf),
    /// Was not there before.
    Made(PathBuf),
    /// Was at the first place and is in the bin under the second.
    Binned(PathBuf, PathBuf),
}

impl Step {
    /// What comes out of the bin is there anew.
    pub fn moved(from: PathBuf, to: PathBuf) -> Self {
        if holds(&from) { Self::Made(to) } else { Self::Moved(from, to) }
    }

    fn end(&self) -> &Path {
        let (Self::Moved(_, end) | Self::Made(end) | Self::Binned(_, end)) = self;
        end
    }

    pub fn write(&self) -> String {
        match self {
            Self::Moved(from, to) => format!("moved\t{}\t{}\n", record::written(from), record::written(to)),
            Self::Made(path) => format!("made\t{}\n", record::written(path)),
            Self::Binned(from, inside) => format!("binned\t{}\t{}\n", record::written(from), record::written(inside)),
        }
    }

    pub fn read(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let (word, mut path) = (parts.next()?, || parts.next().map(record::named));
        Some(match word {
            "moved" => Self::Moved(path()?, path()?),
            "made" => Self::Made(path()?),
            "binned" => Self::Binned(path()?, path()?),
            _ => return None,
        })
    }
}

/// Without what went along inside a folder that is listed itself.
pub fn outermost(steps: Vec<Step>) -> Vec<Step> {
    let ends: std::collections::HashSet<PathBuf> = steps.iter().map(|step| step.end().to_path_buf()).collect();
    steps.into_iter().filter(|step| !step.end().ancestors().skip(1).any(|above| ends.contains(above))).collect()
}

#[derive(Debug, Default, PartialEq)]
struct History {
    done: Vec<Vec<Step>>,
    undone: Vec<Vec<Step>>,
}

impl History {
    fn list(&mut self, undone: bool) -> &mut Vec<Vec<Step>> {
        if undone { &mut self.undone } else { &mut self.done }
    }

    fn write(&self, start: u64) -> String {
        let deeds = |word: &str, list: &[Vec<Step>]| -> String {
            let from = list.len().saturating_sub(KEPT);
            list[from..].iter().map(|steps| format!("{word}\n{}", steps.iter().map(Step::write).collect::<String>())).collect()
        };
        format!("start\t{start}\n{}{}", deeds("done", &self.done), deeds("undone", &self.undone))
    }

    /// Empty if it comes from before the PC was started, when nobody remembers any more what was done last.
    fn read(text: &str, start: u64) -> Self {
        let mut history = Self::default();
        let mut lines = text.lines();
        let same = lines.next().and_then(|line| line.strip_prefix("start\t")?.parse::<u64>().ok()).is_some_and(|then| then.abs_diff(start) < 120);
        let mut undone = false;
        for line in lines.filter(|_| same) {
            match line {
                "done" | "undone" => {
                    undone = line == "undone";
                    history.list(undone).push(Vec::new());
                }
                _ => {
                    if let (Some(step), Some(steps)) = (Step::read(line), history.list(undone).last_mut()) {
                        steps.push(step);
                    }
                }
            }
        }
        history
    }
}

/// When the PC was started, in seconds.
fn start() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    now.saturating_sub(record::running_for()).as_secs()
}

fn file() -> PathBuf {
    kit::settings::folder().join("files undo.txt")
}

/// Opens the list for one window at a time.
fn open(path: &Path) -> Option<File> {
    const PATIENCE: Duration = Duration::from_millis(10);
    (0..200).find_map(|_| {
        let file = record::open_alone(path);
        if file.is_none() {
            std::thread::sleep(PATIENCE);
        }
        file
    })
}

fn change<T>(path: &Path, job: impl FnOnce(&mut History) -> T) -> Option<T> {
    let mut file = open(path)?;
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let start = start();
    let mut history = History::read(&text, start);
    let result = job(&mut history);
    file.set_len(0).ok()?;
    file.rewind().ok()?;
    file.write_all(history.write(start).as_bytes()).ok()?;
    Some(result)
}

/// Notes something new. What was undone before cannot be done again after that.
pub fn keep(steps: Vec<Step>) {
    if !steps.is_empty() {
        change(&file(), |history| {
            history.done.push(steps);
            history.undone.clear();
        });
    }
}

/// Takes what was done last, or what was undone last, off its list.
pub fn take(undone: bool) -> Option<Vec<Step>> {
    change(&file(), |history| history.list(undone).pop())?
}

pub fn put_back(steps: Vec<Step>, undone: bool) {
    change(&file(), |history| history.list(undone).push(steps));
}

/// What a menu calls it, if there is anything to undo.
pub fn name() -> Option<&'static str> {
    let text = std::fs::read_to_string(file()).ok()?;
    let history = History::read(&text, start());
    Some(match history.done.last()?.first()? {
        Step::Moved(from, to) if from.parent() == to.parent() => "Undo rename",
        Step::Moved(..) => "Undo move",
        Step::Made(_) => "Undo new item",
        Step::Binned(..) => "Undo delete",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    const BINNED: &str = r"C:\$RECYCLE.BIN\S-1\$R1";
    #[cfg(not(windows))]
    const BINNED: &str = "/home/me/.local/share/Trash/files/a";

    fn made(path: &str) -> Step {
        Step::Made(path.into())
    }

    #[test]
    fn the_list_is_kept_in_a_file() {
        let path = std::env::temp_dir().join(format!("kfiles-history-{}.txt", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let steps = vec![Step::Moved("/a b/ä.txt".into(), "/b".into()), Step::Binned("/c".into(), BINNED.into())];
        change(&path, |history| history.done.extend([vec![made("/first")], steps.clone()]));
        change(&path, |history| history.undone.push(vec![made("/other")]));
        assert_eq!(change(&path, |history| (history.done.pop(), history.undone.len())), Some((Some(steps), 1)));
        assert_eq!(change(&path, |history| std::mem::take(&mut history.done)), Some(vec![vec![made("/first")]]));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_new_start_forgets_and_the_list_stays_short() {
        let mut history = History::default();
        history.done.extend((0..KEPT + 5).map(|number| vec![made(&format!("/{number}"))]));
        let text = history.write(5000);
        let again = History::read(&text, 5030);
        assert_eq!((again.done.len(), &again.done[0]), (KEPT, &vec![made("/5")]));
        assert_eq!(History::read(&text, 9000), History::default());
        assert_eq!(History::read("nonsense\nmoved\tone", 0), History::default());
    }

    #[test]
    fn what_is_inside_a_folder_goes_with_it() {
        let steps = vec![made("/to/folder/one"), made("/to/folder"), made("/to/folder 2")];
        assert_eq!(outermost(steps), [made("/to/folder"), made("/to/folder 2")]);
        assert_eq!(Step::moved(BINNED.into(), "/a".into()), made("/a"));
    }
}
