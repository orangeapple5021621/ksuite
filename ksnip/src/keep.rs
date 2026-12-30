//! A picture that was taken, and its way into a file and onto the clipboard, which holds nobody up.

use crate::grab::Shot;
use crate::save;
use crate::wishes::Wishes;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;

pub struct Kept {
    pub shot: Arc<Shot>,
    path: PathBuf,
    /// It is in the folder with all pictures, not only on its way through.
    pub is_saved: Cell<bool>,
    work: RefCell<Option<JoinHandle<bool>>>,
}

impl Kept {
    pub fn new(shot: Shot, wishes: &Wishes) -> Self {
        let folder = if wishes.saves { wishes.pictures() } else { passing() };
        let _ = std::fs::create_dir_all(&folder);
        let (path, shot) = (save::name(&folder, "Screenshot", "png"), Arc::new(shot));
        let work = {
            let (path, shot, copies) = (path.clone(), shot.clone(), wishes.copies);
            std::thread::spawn(move || {
                crate::with_com(|| {
                    let Ok(bytes) = save::encoded(&shot, false) else { return false };
                    let copied = !copies || save::copy(&shot, &bytes);
                    std::fs::write(&path, bytes).is_ok() && copied
                })
            })
        };
        Self { shot, path, is_saved: Cell::new(wishes.saves), work: RefCell::new(Some(work)) }
    }

    /// The file, as soon as it is there.
    pub fn file(&self) -> Option<PathBuf> {
        self.wait();
        self.path.exists().then(|| self.path.clone())
    }

    pub fn wait(&self) {
        if let Some(work) = self.work.take() {
            let _ = work.join();
        }
    }

    /// Puts it into the folder with all pictures after all.
    pub fn save(&self, wishes: &Wishes) -> Option<PathBuf> {
        let file = self.file()?;
        if self.is_saved.replace(true) {
            return Some(file);
        }
        let folder = wishes.pictures();
        let _ = std::fs::create_dir_all(&folder);
        let to = save::name(&folder, "Screenshot", "png");
        std::fs::copy(&file, &to).ok().map(|_| to)
    }
}

/// Where a picture stays that is not to be kept but can still be dragged into another program.
fn passing() -> PathBuf {
    std::env::temp_dir().join("ksuite snips")
}

/// Forgets such pictures once nobody can be using them any more.
pub fn tidy() {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
    let old = |file: &std::fs::DirEntry| file.metadata().and_then(|about| about.modified()).is_ok_and(|then| then.elapsed().is_ok_and(|age| age > DAY));
    std::fs::read_dir(passing()).into_iter().flatten().flatten().filter(old).for_each(|file| _ = std::fs::remove_file(file.path()));
}

impl Kept {
    /// For pictures of the card.
    pub fn sample(shot: Shot) -> Self {
        Self { shot: Arc::new(shot), path: PathBuf::new(), is_saved: Cell::new(true), work: RefCell::new(None) }
    }
}
