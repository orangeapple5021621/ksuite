//! What there is to do to bring files somewhere, once it is known what happens where something is in the way.

use crate::native::IGNORES_CASE;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    Copy(PathBuf, PathBuf),
    Move(PathBuf, PathBuf),
    Delete(PathBuf),
}

impl Job {
    pub fn from(&self) -> &Path {
        let (Self::Copy(from, _) | Self::Move(from, _) | Self::Delete(from)) = self;
        from
    }
}

/// A file that would take the place of another.
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    pub from: PathBuf,
    pub to: PathBuf,
    /// One of them is a folder, which no file can replace.
    pub is_mixed: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Choice {
    Replace,
    Both,
    Skip,
}

#[derive(Default, PartialEq, Debug)]
pub struct Plan {
    pub jobs: Vec<Job>,
    /// Folders whose contents go into others. They can go once nothing is left in them.
    pub emptied: Vec<PathBuf>,
}

struct Part {
    from: PathBuf,
    to: PathBuf,
    /// Says whether one of the two is a folder, if both are there.
    clash: Option<bool>,
}

pub fn is_same(a: &Path, b: &Path) -> bool {
    a == b || IGNORES_CASE && a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Whether something lies in a folder, or is that folder.
pub fn is_within(path: &Path, folder: &Path) -> bool {
    path.ancestors().any(|above| is_same(above, folder))
}

/// A name nearby that nothing has yet: `a.txt`, then `a (2).txt`.
pub fn free(wanted: &Path, ending: &str, taken: &[PathBuf]) -> PathBuf {
    let name = wanted.file_name().unwrap_or_default().to_string_lossy();
    let ending = if ending.is_empty() { String::new() } else { format!(".{ending}") };
    let stem = name.strip_suffix(&ending).unwrap_or(&name);
    let is_free = |path: &PathBuf| path.symlink_metadata().is_err() && !taken.iter().any(|other| is_same(other, path));
    (1..).map(|n| if n == 1 { wanted.to_path_buf() } else { wanted.with_file_name(format!("{stem} ({n}){ending}")) }).find(is_free).unwrap()
}

/// Links to folders are taken as they are.
fn is_folder(path: &Path) -> Option<bool> {
    path.symlink_metadata().ok().map(|about| about.is_dir())
}

/// Splits this until every part either goes where nothing is, or meets a file.
fn split(from: PathBuf, to: PathBuf, parts: &mut Vec<Part>, emptied: &mut Vec<PathBuf>) {
    let kinds = (is_folder(&from), is_folder(&to));
    if let (Some(true), Some(true)) = kinds {
        if let Ok(inside) = std::fs::read_dir(&from) {
            // Some systems give them in no order at all, and then the questions would come like that.
            let mut names: Vec<_> = inside.flatten().map(|child| child.file_name()).collect();
            names.sort();
            names.iter().for_each(|name| split(from.join(name), to.join(name), parts, emptied));
            return emptied.push(from);
        }
    }
    let clash = match kinds {
        (Some(from), Some(to)) => Some(from || to),
        _ => None,
    };
    parts.push(Part { from, to, clash });
}

/// Plans to bring each of these to the place beside it. `ask` is told how many more there are like the clash it
/// gets, and says what happens to it and whether that counts for all of them. None stops everything.
pub fn plan(pairs: Vec<(PathBuf, PathBuf)>, moves: bool, mut ask: impl FnMut(&Clash, usize) -> Option<(Choice, bool)>) -> Option<Plan> {
    let mut whole = Vec::new();
    for (from, to) in pairs {
        let (mut parts, mut emptied) = (Vec::new(), Vec::new());
        split(from.clone(), to.clone(), &mut parts, &mut emptied);
        whole.push((from, to, parts, emptied));
    }
    let mut left = whole.iter().flat_map(|(_, _, parts, _)| parts).filter(|part| part.clash.is_some()).count();
    let mut for_all = None;
    let mut plan = Plan::default();
    let mut taken = Vec::new();
    let job = |from, to| if moves { Job::Move(from, to) } else { Job::Copy(from, to) };
    for (from, to, parts, emptied) in whole {
        let (mut jobs, mut is_split) = (Vec::new(), false);
        for Part { from, to, clash } in parts {
            let choice = match clash {
                None => Choice::Replace,
                Some(is_mixed) => {
                    left -= 1;
                    let clash = Clash { from: from.clone(), to: to.clone(), is_mixed };
                    let choice = match for_all {
                        Some(choice) => choice,
                        None => {
                            let (choice, is_for_all) = ask(&clash, left)?;
                            for_all = is_for_all.then_some(choice);
                            choice
                        }
                    };
                    if is_mixed && choice == Choice::Replace { Choice::Both } else { choice }
                }
            };
            is_split |= choice != Choice::Replace;
            match choice {
                Choice::Replace => jobs.push(job(from, to)),
                Choice::Skip => {}
                Choice::Both => {
                    let ending = from.extension().filter(|_| !from.is_dir()).unwrap_or_default().to_string_lossy().into_owned();
                    let to = free(&to, &ending, &taken);
                    taken.push(to.clone());
                    jobs.push(job(from, to));
                }
            }
        }
        // The system puts one folder into another by itself if everything in it is to be replaced.
        if is_split {
            plan.jobs.extend(jobs);
            plan.emptied.extend(emptied.into_iter().filter(|_| moves));
        } else {
            plan.jobs.push(job(from, to));
        }
    }
    Some(plan)
}

/// Only those that nothing else in the list lies in.
pub fn innermost<T>(jobs: Vec<(Job, T)>) -> Vec<(Job, T)> {
    let above: HashSet<PathBuf> = jobs.iter().flat_map(|(job, _)| job.from().ancestors().skip(1)).map(Path::to_path_buf).collect();
    jobs.into_iter().filter(|(job, _)| !above.contains(job.from())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: &[&str]) -> Self {
            let folder = std::env::temp_dir().join(format!("kfiles plan {name} {}", std::process::id()));
            for file in files {
                let path = folder.join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                if file.ends_with('/') { std::fs::create_dir_all(&path).unwrap() } else { std::fs::write(path, file).unwrap() }
            }
            Self(folder)
        }

        /// What is planned to bring `from/x` to `to/x`, in short.
        fn plan(&self, names: &[&str], moves: bool, mut answers: Vec<(Choice, bool)>) -> (Vec<String>, Vec<String>) {
            let pairs = names.iter().map(|name| (self.0.join("from").join(name), self.0.join("to").join(name))).collect();
            let mut asked = Vec::new();
            let short = |path: &Path| path.strip_prefix(&self.0).unwrap().display().to_string().replace(std::path::MAIN_SEPARATOR, "/");
            let plan = plan(pairs, moves, |clash, left| {
                asked.push(format!("{} {left}{}", short(&clash.to), if clash.is_mixed { " mixed" } else { "" }));
                (!answers.is_empty()).then(|| answers.remove(0))
            });
            let jobs = plan.map_or(vec!["stopped".into()], |plan| {
                let jobs = plan.jobs.iter().map(|job| match job {
                    Job::Copy(from, to) => format!("copy {} > {}", short(from), short(to)),
                    Job::Move(from, to) => format!("move {} > {}", short(from), short(to)),
                    Job::Delete(from) => format!("delete {}", short(from)),
                });
                jobs.chain(plan.emptied.iter().map(|folder| format!("empty {}", short(folder)))).collect()
            });
            (jobs, asked)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn nothing_is_asked_where_nothing_is_in_the_way() {
        let place = Folder::new("free", &["from/a.txt", "from/b/c.txt", "to/"]);
        assert_eq!(place.plan(&["a.txt", "b"], false, vec![]), (vec!["copy from/a.txt > to/a.txt".into(), "copy from/b > to/b".into()], vec![]));
    }

    #[test]
    fn each_file_can_be_replaced_kept_or_skipped() {
        let place = Folder::new("each", &["from/a.txt", "from/b.tar.gz", "from/c", "to/a.txt", "to/b.tar.gz", "to/c", "to/b.tar (2).gz"]);
        let (jobs, asked) = place.plan(&["a.txt", "b.tar.gz", "c"], true, vec![(Choice::Replace, false), (Choice::Both, false), (Choice::Skip, false)]);
        assert_eq!(jobs, ["move from/a.txt > to/a.txt", "move from/b.tar.gz > to/b.tar (3).gz"]);
        assert_eq!(asked, ["to/a.txt 2", "to/b.tar.gz 1", "to/c 0"]);
        assert_eq!(place.plan(&["a.txt", "c"], false, vec![(Choice::Replace, false)]).0, ["stopped"]);
    }

    #[test]
    fn folders_go_into_each_other() {
        let files = ["from/x/1.txt", "from/x/2.txt", "from/x/new/3.txt", "from/x/deep/4.txt", "to/x/1.txt", "to/x/2.txt", "to/x/deep/4.txt"];
        let place = Folder::new("merge", &files);
        assert_eq!(place.plan(&["x"], true, vec![(Choice::Replace, true)]), (vec!["move from/x > to/x".into()], vec!["to/x/1.txt 2".into()]));
        let (mut jobs, asked) = place.plan(&["x"], true, vec![(Choice::Replace, false), (Choice::Skip, true)]);
        jobs.sort();
        assert_eq!(asked.len(), 2);
        assert_eq!(jobs, ["empty from/x", "empty from/x/deep", "move from/x/1.txt > to/x/1.txt", "move from/x/new > to/x/new"]);
    }

    #[test]
    fn a_file_never_replaces_a_folder() {
        let place = Folder::new("mixed", &["from/a/b.txt", "from/c", "to/a", "to/c/d.txt"]);
        let (jobs, asked) = place.plan(&["a", "c"], false, vec![(Choice::Replace, true)]);
        assert_eq!((jobs, asked), (vec!["copy from/a > to/a (2)".into(), "copy from/c > to/c (2)".into()], vec!["to/a 1 mixed".into()]));
    }

    #[test]
    #[cfg(windows)]
    fn capital_letters_make_no_difference() {
        assert!(is_same(Path::new(r"C:\Ä\b"), Path::new(r"c:\ä\B")) && is_within(Path::new(r"C:\a\b\c"), Path::new(r"c:\A")) && !is_within(Path::new(r"C:\ab"), Path::new(r"C:\a")));
    }

    #[test]
    fn a_folder_is_not_to_blame_for_what_is_in_it() {
        let jobs = ["/a", "/a/b", "/a/b/c.txt", "/d"].map(|path| (Job::Delete(path.into()), ()));
        assert_eq!(innermost(jobs.to_vec()), [jobs[2].clone(), jobs[3].clone()]);
    }
}
