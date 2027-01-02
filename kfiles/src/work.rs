//! Renaming, moving, copying and deleting. The system does the work; what there is to ask and to show is ours, and so is
//! the list of what came of it.

use crate::deeds::{finish_later, say};
use crate::history::{self, Step};
use crate::native::bin;
use crate::native::engine::{is_forbidden, prepared, reason, Code, Work};
use crate::native::names::{FORBIDDEN, FORBIDDEN_TEXT};
use crate::plan::{self, is_same, is_within, Choice, Clash, Job};
use kit::dialog::Card;
use kit::{Dialog, Win};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;

pub type Failed = Vec<(Job, Code)>;

/// How things are done. What is deleted is gone for good if nothing else is said.
#[derive(Clone, Copy, Default)]
pub struct How {
    pub to_bin: bool,
    /// Stops where something cannot go to the bin.
    pub only_bin: bool,
    /// Gives another name to what would meet something of the same one.
    pub renames: bool,
    pub as_administrator: bool,
}

impl How {
    pub const SAFELY: Self = Self { to_bin: true, only_bin: false, renames: false, as_administrator: false };
}

/// What was done.
pub struct Done {
    pub steps: Vec<Step>,
    pub failed: Failed,
    pub is_stopped: bool,
    /// Something could not go to the bin.
    pub has_no_bin: bool,
}

/// Large files take minutes, so the window stays free meanwhile.
pub fn aside(job: impl FnOnce() + Send + 'static) {
    finish_later(std::thread::spawn(move || prepared(job)));
}

/// Has the system do all this. What goes wrong is told, and tried again if the user likes.
fn carry_out(mut jobs: Vec<Job>, owner: HWND, mut how: How, title: &str) -> Vec<Step> {
    let folders: Vec<PathBuf> = jobs.iter().filter(|job| matches!(job, Job::Move(..)) && job.from().is_dir()).map(|job| job.from().into()).collect();
    let (mut steps, mut went_wrong) = (Vec::new(), false);
    let is_stopped = loop {
        let Ok(work) = Work::new(owner, how, title) else { break true };
        let work = if jobs.iter().any(|job| bin::holds(job.from())) { work.with_bin() } else { work };
        let mut failed: Failed = jobs.iter().filter_map(|job| Some((job.clone(), work.add(job).err()?))).collect();
        let done = work.run();
        steps.extend(done.steps);
        failed.extend(done.failed);
        if done.is_stopped || failed.is_empty() {
            break done.is_stopped;
        }
        went_wrong = true;
        let failed = plan::innermost(failed);
        match what_now(&failed, how.as_administrator) {
            Next::Skip => break false,
            Next::Again => {}
            Next::AsAdministrator => how.as_administrator = true,
        }
        jobs = failed.into_iter().map(|(job, _)| job).collect();
    };
    if went_wrong && !is_stopped {
        folders.iter().for_each(|folder| sweep(folder));
    }
    history::outermost(steps)
}

/// Removes what is left of a folder that was moved, if there are no files in it.
fn sweep(folder: &Path) {
    let inside = std::fs::read_dir(folder).into_iter().flatten().flatten();
    inside.filter(|child| child.file_type().is_ok_and(|kind| kind.is_dir())).for_each(|child| sweep(&child.path()));
    let _ = std::fs::remove_dir(folder);
}

enum Next {
    Again,
    AsAdministrator,
    Skip,
}

fn quoted(path: &Path) -> String {
    format!("\u{201C}{}\u{201D}", path.file_name().unwrap_or(path.as_os_str()).to_string_lossy())
}

/// The file by its name, or how many there are.
fn called(paths: &[&Path]) -> String {
    if let [one] = paths { quoted(one) } else { format!("{} items", paths.len()) }
}

fn what_now(failed: &Failed, is_administrator: bool) -> Next {
    const SHOWN: usize = 4;
    let paths: Vec<&Path> = failed.iter().map(|(job, _)| job.from()).collect();
    let done = match failed.first() {
        Some((Job::Copy(..), _)) => "copied",
        Some((Job::Delete(_), _)) => "deleted",
        Some((Job::Move(from, to), _)) if from.parent() == to.parent() => "renamed",
        _ => "moved",
    };
    let text = match &failed[..] {
        [(job, code)] => reason(job, *code),
        _ => {
            let mut lines: Vec<String> = failed.iter().take(SHOWN).map(|(job, code)| format!("{}: {}", quoted(job.from()), reason(job, *code))).collect();
            lines.extend((failed.len() > SHOWN).then(|| format!("and {} more", failed.len() - SHOWN)));
            lines.join("\n")
        }
    };
    let dialog = Dialog::new(format!("{} could not be {done}", called(&paths)), text);
    let leave = if failed.len() == 1 { "Cancel" } else { "Skip" };
    let needs_rights = !is_administrator && failed.iter().any(|(_, code)| is_forbidden(*code));
    match (needs_rights, dialog.buttons(&[if needs_rights { "As administrator" } else { "Try again" }, leave]).ask(None).button) {
        (true, 0) => Next::AsAdministrator,
        (false, 0) => Next::Again,
        _ => Next::Skip,
    }
}

pub fn rename(win: Win, path: &Path, name: &str) {
    if name.contains(FORBIDDEN) {
        return say("That name is not possible", FORBIDDEN_TEXT);
    }
    let mut to = path.with_file_name(name);
    if to.symlink_metadata().is_ok() && !is_same(path, &to) {
        let other = plan::free(&to, &to.extension().filter(|_| !path.is_dir()).unwrap_or_default().to_string_lossy(), &[]);
        let ask = Dialog::new(format!("{} is there already", quoted(&to)), format!("It can be called {} instead.", quoted(&other)));
        if ask.buttons(&["Rename", "Cancel"]).ask(None).button != 0 {
            return;
        }
        to = other;
    }
    history::keep(carry_out(vec![Job::Move(path.into(), to)], win.hwnd, How::SAFELY, &format!("Renaming {}", quoted(path))));
}

/// Asks before something is gone for good.
fn is_sure(paths: &[PathBuf], why: &str) -> bool {
    let all: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    Dialog::new(format!("Delete {} for good?", called(&all)), format!("{why}Nobody can bring {} back after that.", if paths.len() == 1 { "it" } else { "them" })).buttons(&["Delete", "Cancel"]).warns().ask(None).button == 0
}

/// Into the bin, or away for good.
pub fn delete(win: Win, paths: Vec<PathBuf>, forever: bool) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let owner = HWND(owner as *mut _);
        let title = format!("Deleting {}", called(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>()));
        let jobs = |paths: &[PathBuf]| paths.iter().cloned().map(Job::Delete).collect::<Vec<_>>();
        if forever {
            if is_sure(&paths, "") {
                carry_out(jobs(&paths), owner, How::default(), &title);
            }
            return;
        }
        // The system would delete these for good without a word.
        let (large, paths): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| !bin::has_room(path));
        if !large.is_empty() {
            if !is_sure(&large, &format!("The {} of this drive is too small for that. ", bin::NAME)) {
                return;
            }
            carry_out(jobs(&large), owner, How::default(), &title);
        }
        if paths.is_empty() {
            return;
        }
        let Ok(work) = Work::new(owner, How { only_bin: true, ..How::SAFELY }, &title) else { return };
        let mut failed: Failed = jobs(&paths).iter().filter_map(|job| Some((job.clone(), work.add(job).err()?))).collect();
        let done = work.run();
        let mut steps = history::outermost(done.steps);
        failed.extend(done.failed);
        let left: Vec<PathBuf> = paths.into_iter().filter(|path| path.symlink_metadata().is_ok()).collect();
        let goes_on = match done.has_no_bin {
            true => is_sure(&left, &format!("There is no {} for this place. ", bin::NAME)),
            false => !done.is_stopped && !failed.is_empty(),
        };
        if goes_on && !left.is_empty() {
            steps.extend(carry_out(jobs(&left), owner, How::SAFELY, &title));
        }
        history::keep(steps);
    });
}

/// Deletes what is in the bin for good.
pub fn erase(win: Win, paths: Vec<PathBuf>, names: Vec<PathBuf>) {
    let owner = win.hwnd.0 as isize;
    aside(move || if is_sure(&names, "") {
        carry_out(paths.into_iter().map(Job::Delete).collect(), HWND(owner as *mut _), How::default(), "Deleting for good");
    });
}

/// Brings things from the bin back to where they were.
pub fn restore(win: Win, pairs: Vec<(PathBuf, PathBuf)>) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let (mut for_all, mut jobs, mut left) = (None, Vec::new(), pairs.iter().filter(|(_, to)| to.exists()).count());
        for (from, mut to) in pairs {
            if to.exists() {
                left -= 1;
                let clash = Clash { is_mixed: from.is_dir() || to.is_dir(), from: from.clone(), to: to.clone() };
                let Some((choice, is_for_all)) = for_all.map(|choice| (choice, true)).or_else(|| settle(&clash, left)) else { return };
                for_all = is_for_all.then_some(choice);
                match choice {
                    Choice::Skip => continue,
                    Choice::Replace if !clash.is_mixed => {}
                    _ => to = plan::free(&to, &to.extension().filter(|_| !from.is_dir()).unwrap_or_default().to_string_lossy(), &[]),
                }
            }
            let _ = std::fs::create_dir_all(to.parent().unwrap_or(&to));
            jobs.push(Job::Move(from, to));
        }
        if !jobs.is_empty() {
            history::keep(carry_out(jobs, HWND(owner as *mut _), How::SAFELY, "Putting back"));
        }
    });
}

/// Asks what happens to a file that has the name of another. None stops everything.
fn settle(clash: &Clash, left: usize) -> Option<(Choice, bool)> {
    let about = |path: &Path| path.metadata().map_or((0, 0), |about| (about.len(), kit::folder::changed(&about)));
    let (new, old) = (about(&clash.from), about(&clash.to));
    let card = |name: &str, path: &Path, own: (u64, u64), other: (u64, u64)| {
        let shown = path.to_string_lossy();
        let word = |is_more: bool, line: String, word: &str| (if is_more { format!("{line}, {word}") } else { line }, is_more);
        let size = if path.is_dir() { ("Folder".into(), false) } else { word(own.0 > other.0 && !clash.is_mixed, kit::amount(own.0), "larger") };
        Card { picture: kit::icon::thumbnail(&shown, 48).or_else(|| kit::icon::load(&shown, 48)), name: name.into(), about: vec![size, word(own.1 > other.1, kit::date(own.1), "newer")] }
    };
    let folder = clash.to.parent().unwrap_or(&clash.to);
    let text = if new == old && !clash.is_mixed { "Both have the same size and the same date." } else { "" };
    let title = format!("{} is already in {}", quoted(&clash.to), quoted(folder));
    let mut dialog = Dialog::new(title, text).note(folder.to_string_lossy()).cards([card(if bin::holds(&clash.from) { "The one in the bin" } else { "The new one" }, &clash.from, new, old), card("The one there", &clash.to, old, new)]);
    if left > 0 {
        dialog = dialog.tick(format!("The same for {left} more"), false);
    }
    let choices = [("Replace", Choice::Replace), ("Keep both", Choice::Both), ("Skip", Choice::Skip)];
    let choices = &choices[clash.is_mixed as usize..];
    let labels: Vec<&str> = choices.iter().map(|(label, _)| *label).chain(["Stop"]).collect();
    let answer = dialog.buttons(&labels).ask(None);
    choices.get(answer.button).map(|(_, choice)| (*choice, answer.ticked))
}

/// Moves or copies files into a folder. What is to be moved to where it is already stays there.
pub fn bring(paths: &[PathBuf], folder: &Path, moves: bool) {
    let (mut pairs, mut taken) = (Vec::new(), Vec::new());
    for path in paths {
        let is_here = path.parent().is_some_and(|parent| is_same(parent, folder));
        let Some(name) = path.file_name() else { continue };
        if is_within(folder, path) && path.is_dir() {
            say(&format!("{} cannot go into itself", quoted(path)), "The folder that it should go to is inside of it.");
        } else if !moves {
            let to = if is_here { beside(path, &taken) } else { folder.join(name) };
            taken.push(to.clone());
            pairs.push((path.clone(), to));
        } else if !is_here {
            pairs.push((path.clone(), folder.join(name)));
        }
    }
    let Some(plan) = plan::plan(pairs, moves, settle) else { return };
    if plan.jobs.is_empty() {
        return;
    }
    let all: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
    let title = format!("{} {} to {}", if moves { "Moving" } else { "Copying" }, called(&all), quoted(folder));
    history::keep(carry_out(plan.jobs, HWND::default(), How::SAFELY, &title));
    plan.emptied.iter().for_each(|folder| _ = std::fs::remove_dir(folder));
}

pub fn bring_aside(paths: Vec<PathBuf>, folder: PathBuf, moves: bool) {
    aside(move || bring(&paths, &folder, moves));
}

/// The name for a copy in the same folder: `a - Copy.txt`, then `a - Copy (2).txt`.
fn beside(path: &Path, taken: &[PathBuf]) -> PathBuf {
    let is_folder = path.is_dir();
    let stem = if is_folder { path.file_name() } else { path.file_stem() }.unwrap_or_default();
    let ending = path.extension().filter(|_| !is_folder);
    let named = |number: u32| {
        let mut name = OsString::from(stem);
        name.push(if number == 1 { " - Copy".into() } else { format!(" - Copy ({number})") });
        if let Some(ending) = ending {
            name.push(".");
            name.push(ending);
        }
        path.with_file_name(name)
    };
    (1..).map(named).find(|path| !path.exists() && !taken.contains(path)).unwrap()
}

/// Takes back what was done last in any window, or does it again.
pub fn undo(win: Win, again: bool) {
    let owner = win.hwnd.0 as isize;
    aside(move || {
        let Some(steps) = history::take(again) else { return };
        let Ok(work) = Work::new(HWND(owner as *mut _), How { renames: true, ..How::SAFELY }, if again { "Doing it again" } else { "Taking it back" }) else { return };
        let work = if steps.iter().any(|step| matches!(step, Step::Binned(..))) { work.with_bin() } else { work };
        let ready = steps.iter().rev().filter(|step| reverse(&work, step).is_ok()).count();
        let done = work.run();
        if let Some((job, code)) = done.failed.first() {
            say(&format!("{} is in the way", quoted(job.from())), &reason(job, *code));
        } else if ready == 0 {
            return say(if again { "This cannot be done again" } else { "This cannot be undone" }, "The files are not where they were any more.");
        }
        let steps_back = history::outermost(done.steps);
        if steps_back.is_empty() {
            // Stopped before anything happened.
            return history::put_back(steps, again);
        }
        history::put_back(steps_back, !again);
    });
}

fn reverse(work: &Work, step: &Step) -> Result<(), Code> {
    if let Step::Moved(from, _) | Step::Binned(from, _) = step {
        // What was in it went into another folder of the same name, and this one was gone then.
        let _ = std::fs::create_dir_all(from.parent().unwrap_or(from));
    }
    work.add(&match step {
        Step::Moved(from, to) | Step::Binned(from, to) => Job::Move(to.clone(), from.clone()),
        Step::Made(path) => Job::Delete(path.clone()),
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs::{create_dir_all, read_to_string, write};

    pub struct Folder(PathBuf);

    impl Folder {
        pub fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("kfiles work {name} {}", std::process::id()));
            for (file, text) in [("from/x/a.txt", "new a"), ("from/x/deep/b.txt", "new b"), ("to/x/a.txt", "old a"), ("to/x/c.txt", "old c")] {
                create_dir_all(folder.join(file).parent().unwrap()).unwrap();
                write(folder.join(file), text).unwrap();
            }
            crate::native::start();
            Self(folder)
        }

        pub fn at(&self, path: &str) -> PathBuf {
            path.split('/').fold(self.0.clone(), |folder, part| folder.join(part))
        }

        pub fn run(&self, jobs: &[Job]) -> Done {
            let work = Work::new(HWND::default(), How::default(), "").unwrap_or_else(|_| panic!());
            jobs.iter().for_each(|job| assert!(work.add(job).is_ok()));
            work.run()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_go_into_each_other_and_replace() {
        let place = Folder::new("merge");
        let done = place.run(&[Job::Move(place.at("from/x"), place.at("to/x"))]);
        assert!(done.failed.is_empty() && !done.is_stopped);
        let texts = ["to/x/a.txt", "to/x/deep/b.txt", "to/x/c.txt"].map(|file| read_to_string(place.at(file)).unwrap());
        assert_eq!((texts, place.at("from/x").exists()), (["new a".into(), "new b".into(), "old c".into()], false));
        let done = place.run(&[Job::Move(place.at("to/x/c.txt"), place.at("to/x/d.txt")), Job::Copy(place.at("to/x/deep"), place.at("from/other")), Job::Delete(place.at("to/x/a.txt"))]);
        assert!(place.at("to/x/d.txt").exists() && place.at("from/other/b.txt").exists() && !place.at("to/x/a.txt").exists());
        assert_eq!(done.steps[0], Step::Moved(place.at("to/x/c.txt"), place.at("to/x/d.txt")));
        assert!(done.steps.contains(&Step::Made(place.at("from/other"))));
    }

    #[test]
    fn only_empty_folders_are_swept_away() {
        let place = Folder::new("sweep");
        create_dir_all(place.at("from/y/empty/deeper")).unwrap();
        sweep(&place.at("from"));
        assert!(!place.at("from/y").exists() && place.at("from/x/deep/b.txt").exists());
    }

    #[test]
    fn copies_get_names_that_are_free() {
        let folder = std::env::temp_dir().join(format!("kfiles-names-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("some.thing")).unwrap();
        std::fs::write(folder.join("a.txt"), "").unwrap();
        let name = |path: &str, taken: &[PathBuf]| beside(&folder.join(path), taken).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!((name("a.txt", &[]), name("some.thing", &[])), ("a - Copy.txt".into(), "some.thing - Copy".into()));
        assert_eq!(name("a.txt", &[folder.join("a - Copy.txt")]), "a - Copy (2).txt");
        std::fs::write(folder.join("a - Copy.txt"), "").unwrap();
        assert_eq!(name("a.txt", &[]), "a - Copy (2).txt");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
