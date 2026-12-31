//! What is played after what.

use kit::folder::Folder;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Again {
    #[default]
    Never,
    All,
    One,
}

#[derive(Default)]
pub struct Queue {
    pub list: Folder,
    /// The order in which it goes, if that is not the one of the list.
    mixed: Vec<usize>,
}

impl Queue {
    pub fn now(&self) -> Option<&PathBuf> {
        self.list.now()
    }

    pub fn len(&self) -> usize {
        self.list.files.len()
    }

    /// Takes over a new list, which may hold what is played now.
    pub fn set(&mut self, list: Folder, mixes: bool) {
        self.list = list;
        self.mix(mixes);
    }

    pub fn follow(&mut self, list: Folder) {
        let before = self.list.files.len();
        self.list.follow(list);
        if !self.mixed.is_empty() && before != self.list.files.len() {
            self.mix(true);
        }
    }

    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.list.files.extend(paths);
        if !self.mixed.is_empty() {
            self.mix(true);
        }
    }

    /// Shuffles the list, starting with what is played now.
    pub fn mix(&mut self, on: bool) {
        self.mixed.clear();
        if on {
            let random = RandomState::new();
            self.mixed = (0..self.len()).collect();
            self.mixed.sort_by_key(|at| (*at != self.list.at, random.hash_one(at)));
        }
    }

    /// What comes that many places later. Going past an end needs a list that goes around.
    pub fn next(&self, by: isize, around: bool) -> Option<usize> {
        let count = self.len() as isize;
        let place = if self.mixed.is_empty() { self.list.at } else { self.mixed.iter().position(|at| *at == self.list.at)? } as isize + by;
        let place = if around && count > 0 { place.rem_euclid(count) } else { place };
        let place = usize::try_from(place).ok().filter(|place| *place < self.len())?;
        Some(*self.mixed.get(place).unwrap_or(&place))
    }

    /// What to play once this one is over.
    pub fn after(&self, again: Again) -> Option<usize> {
        match again {
            Again::One => Some(self.list.at),
            _ => self.next(1, again == Again::All),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(count: usize, at: usize, mixes: bool) -> Queue {
        let mut queue = Queue::default();
        queue.set(Folder { files: (0..count).map(|i| i.to_string().into()).collect(), at }, mixes);
        queue
    }

    #[test]
    fn a_list_ends_or_goes_around() {
        let queue = queue(3, 2, false);
        assert_eq!((queue.next(-1, false), queue.next(1, false), queue.next(1, true)), (Some(1), None, Some(0)));
        assert_eq!((queue.after(Again::Never), queue.after(Again::All), queue.after(Again::One)), (None, Some(0), Some(2)));
        assert_eq!(Queue::default().next(1, true), None);
    }

    #[test]
    fn a_shuffled_list_plays_each_once() {
        let mut queue = queue(40, 7, true);
        let mut heard = vec![7];
        while let Some(at) = queue.after(Again::Never) {
            queue.list.at = at;
            heard.push(at);
        }
        assert_ne!(heard, (7..40).chain(0..7).collect::<Vec<_>>());
        heard.sort();
        assert_eq!(heard, (0..40).collect::<Vec<_>>());
        queue.mix(false);
        queue.list.at = 0;
        assert_eq!(queue.next(1, false), Some(1));
    }
}
