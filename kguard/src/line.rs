//! Files that wait to be looked at. Folders take turns, and in each the newest goes first: a file that was just
//! fetched must not wait behind the thousands that something else writes at the same time.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

/// They are only numbers, so a full line takes two megabytes.
const ROOM: usize = 1 << 18;
/// The disk and the first four folders. What lies deeper belongs to the same thing.
const DEPTH: usize = 6;

#[derive(Default)]
pub struct Line {
    waiting: Mutex<Waiting>,
    news: Condvar,
}

#[derive(Default)]
struct Waiting {
    places: HashMap<PathBuf, Place>,
    count: usize,
}

#[derive(Default)]
struct Place {
    files: VecDeque<i64>,
    /// How many turns it had since its first file came.
    turns: usize,
}

impl Line {
    pub fn add(&self, file: i64, path: &Path) {
        let place = path.parent().unwrap_or(path).components().take(DEPTH).collect();
        let mut waiting = self.waiting.lock().unwrap();
        if waiting.count == ROOM {
            waiting.drop_one();
        }
        waiting.places.entry(place).or_default().files.push_back(file);
        waiting.count += 1;
        self.news.notify_one();
    }

    /// Waits until there is one.
    pub fn next(&self) -> i64 {
        let mut waiting = self.waiting.lock().unwrap();
        loop {
            if let Some(file) = waiting.take() {
                return file;
            }
            waiting.places.shrink_to_fit();
            waiting = self.news.wait(waiting).unwrap();
        }
    }
}

impl Waiting {
    fn take(&mut self) -> Option<i64> {
        let name = self.places.iter().min_by_key(|(_, place)| place.turns)?.0.clone();
        let place = self.places.get_mut(&name)?;
        place.turns += 1;
        let file = place.files.pop_back();
        if place.files.is_empty() {
            self.places.remove(&name);
        }
        self.count -= 1;
        file
    }

    /// The oldest one of where the most are.
    fn drop_one(&mut self) {
        if let Some(fullest) = self.places.values_mut().max_by_key(|place| place.files.len()) {
            fullest.files.pop_front();
            self.count -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_folder_cannot_hold_up_another() {
        let line = Line::default();
        (0..5000).for_each(|file| line.add(file, Path::new(&format!(r"C:\Users\ann\app\node_modules\pack{file}\index.js"))));
        assert_eq!((line.next(), line.next()), (4999, 4998));
        line.add(7001, Path::new(r"C:\Users\ann\Downloads\tool.exe"));
        line.add(5000, Path::new(r"C:\Users\ann\app\node_modules\last\index.js"));
        assert_eq!((line.next(), line.next()), (7001, 5000));
    }

    #[test]
    fn a_full_line_lets_go_of_the_oldest() {
        let line = Line::default();
        line.add(-1, Path::new(r"C:\Users\ann\Downloads\tool.exe"));
        (0..ROOM as i64 + 1).for_each(|file| line.add(file, Path::new(r"C:\big\a.js")));
        let waiting = line.waiting.lock().unwrap();
        assert_eq!((waiting.count, waiting.places[Path::new(r"C:\big")].files.front()), (ROOM, Some(&2)));
        assert_eq!(waiting.places.len(), 2);
    }

    #[test]
    fn it_waits_for_the_next_one() {
        let line = std::sync::Arc::new(Line::default());
        let other = line.clone();
        let waiter = std::thread::spawn(move || other.next());
        std::thread::sleep(std::time::Duration::from_millis(50));
        line.add(9, Path::new(r"C:\a.exe"));
        assert_eq!(waiter.join().unwrap(), 9);
        assert_eq!(line.waiting.lock().unwrap().places.len(), 0);
    }
}
