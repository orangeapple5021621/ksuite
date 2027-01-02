//! What Files does the same way on every system.

use crate::history::{self, Step};
use kit::popup::{self, Item, Mark};
use kit::Win;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::Duration;
use windows::Win32::Foundation::POINT;

/// A menu of our own; returns the number of the entry that was picked.
pub fn choice(win: Win, at: POINT, labels: &[String], marked: Option<usize>) -> Option<usize> {
    let items = labels.iter().zip(1..).map(|(label, id)| Item::new(id, label.as_str()).mark(Mark::Dot, marked == Some(id as usize - 1)));
    popup::show(win, at, items.collect()).map(|id| id as usize - 1)
}

/// What was picked in a right-click menu and is ours to do.
#[derive(Debug, PartialEq)]
pub enum Picked {
    Nothing,
    /// The number of one of our own entries.
    Own(usize),
    Open,
    Rename,
    /// Something new, which still needs its name.
    Made(PathBuf),
}

/// None if what it is on does not answer, such as another PC that is switched off.
pub fn is_folder(path: &Path) -> Option<bool> {
    kit::in_time(Duration::from_secs(2), [path.to_path_buf()], |path| path.is_dir()).next().flatten()
}

/// Opens a window for a folder or for what is in an archive.
pub fn show(place: &Path) {
    if let Ok(own) = std::env::current_exe() {
        let _ = kit::begin(Command::new(own).arg(place));
    }
}

pub fn open_terminal(folder: &Path) {
    if let Some(terminal) = kit::sibling("kterm.exe") {
        let _ = kit::begin(Command::new(terminal).arg("-d").arg(folder));
    }
}

static OPENING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

/// Work that has to be done before the program ends.
pub fn finish_later(work: JoinHandle<()>) {
    let mut opening = OPENING.lock().unwrap();
    opening.retain(|work| !work.is_finished());
    opening.push(work);
}

pub fn say(title: &str, text: &str) {
    kit::Dialog::say(title, text);
}

/// Lets files that are still being opened get there before the program ends.
pub fn finish_opening() {
    let opening = std::mem::take(&mut *OPENING.lock().unwrap());
    opening.into_iter().for_each(|work| _ = work.join());
}

/// Makes "New folder", or "New folder 2" and so on if that name is taken.
pub fn new_folder(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New folder", "", |path| std::fs::create_dir(path))
}

pub fn new_text(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New text document", ".txt", |path| std::fs::File::create_new(path).map(drop))
}

/// Without anything in it, which Write and Word take for an empty page.
pub fn new_document(within: &Path) -> std::io::Result<PathBuf> {
    first_free(within, "New document", ".docx", |path| std::fs::File::create_new(path).map(drop))
}

fn first_free(within: &Path, name: &str, kind: &str, make: impl Fn(&Path) -> std::io::Result<()>) -> std::io::Result<PathBuf> {
    for number in 1.. {
        let count = if number == 1 { String::new() } else { format!(" {number}") };
        let path = within.join(format!("{name}{count}{kind}"));
        match make(&path) {
            Err(problem) if problem.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Ok(()) => {
                history::keep(vec![Step::Made(path.clone())]);
                return Ok(path);
            }
            Err(problem) => return Err(problem),
        }
    }
    unreachable!()
}

/// Where files can be dropped: folders on screen, and the open folder everywhere else.
#[derive(Default)]
pub struct Drops {
    pub areas: Vec<(kit::Rect, PathBuf)>,
    pub here: PathBuf,
    pub over: Option<PathBuf>,
    /// The list that scrolls while something is held at its upper or lower end, and what to post for it.
    pub list: Option<(kit::Rect, u32)>,
    /// Set where files have places of their own: what to post when some of them are moved to others.
    #[cfg(windows)]
    pub seats: Option<u32>,
    /// What is being dragged comes from this window.
    pub own: bool,
    /// Where something was dropped last on the screen, and when.
    #[cfg(windows)]
    pub landed: Option<(POINT, std::time::Instant)>,
}

impl Drops {
    /// The message for files that only get another place in the same window.
    #[cfg(windows)]
    pub fn moves(&self) -> Option<u32> {
        self.seats.filter(|_| self.own && self.over.is_none())
    }

    /// The message to scroll with and how far, for something held at this point.
    pub fn scrolls(&self, x: f32, y: f32) -> Option<(u32, f32)> {
        const END: f32 = 36.0;
        const FASTEST: f32 = 24.0;
        let (list, message) = self.list.filter(|(list, _)| list.has(x, y))?;
        let past = (y - list.bottom() + END).max(0.0) - (list.y + END - y).max(0.0);
        (past != 0.0).then_some((message, past / END * FASTEST))
    }
}

pub type SharedDrops = Rc<RefCell<Drops>>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_scrolls_at_its_ends_only() {
        let drops = Drops { list: Some((kit::Rect::new(200.0, 50.0, 600.0, 400.0), 7)), ..Default::default() };
        assert_eq!(drops.scrolls(400.0, 250.0), None);
        assert_eq!(drops.scrolls(100.0, 55.0), None, "beside the list");
        assert!(drops.scrolls(400.0, 60.0).is_some_and(|(message, by)| message == 7 && by < 0.0));
        assert!(drops.scrolls(400.0, 440.0).is_some_and(|(_, by)| by > 0.0));
    }
}
