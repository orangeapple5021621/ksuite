//! Reads pictures on a thread of its own, the one that is wanted most first.

use crate::film::Film;
use crate::paint::{levels, Level};
use kit::Win;
use std::os::windows::fs::MetadataExt;
use kpaint::files;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::HWND;

/// Tells the window that something has arrived.
pub const ARRIVED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 61;

pub struct Picture {
    pub path: PathBuf,
    pub levels: Vec<Level>,
    /// The frames after this one, if it moves.
    pub film: Option<Film>,
    pub is_clear: bool,
    /// How many bytes the file takes, and when it was changed.
    pub bytes: u64,
    pub changed: u64,
}

impl Picture {
    pub fn size(&self) -> (usize, usize) {
        (self.levels[0].w, self.levels[0].h)
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let about = std::fs::metadata(path).map_err(|_| "This picture is not there any more".to_string())?;
        let found = files::look(path).map_err(|problem| problem.to_string())?;
        let whole = Level::new(found.w, found.h, found.px);
        Ok(Self { path: path.into(), is_clear: whole.is_clear(), levels: levels(whole), film: Film::of(path), bytes: about.len(), changed: about.last_write_time() })
    }

    /// Clockwise by a quarter.
    pub fn turn_once(&mut self) {
        self.levels = self.levels.iter().map(Level::turned).collect();
    }
}

pub struct Loader {
    wanted: Sender<Vec<PathBuf>>,
    arrived: Receiver<(PathBuf, Result<Picture, String>)>,
}

impl Loader {
    pub fn start(win: Win) -> Self {
        let ((wanted, orders), (done, arrived)) = (channel::<Vec<PathBuf>>(), channel());
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let mut list: Vec<PathBuf> = Vec::new();
            loop {
                // Whoever goes on quickly does not want what was passed.
                match if list.is_empty() { orders.recv().ok() } else { orders.try_recv().ok() } {
                    Some(new) => {
                        list = orders.try_iter().last().unwrap_or(new);
                        continue;
                    }
                    None if list.is_empty() => return,
                    None => {}
                }
                let path = list.remove(0);
                let picture = Picture::read(&path);
                if done.send((path, picture)).is_err() {
                    return;
                }
                Win { hwnd: HWND(window as *mut _) }.post(ARRIVED, 0, 0);
            }
        });
        Self { wanted, arrived }
    }

    /// Reads these, in this order, and forgets what was asked for before.
    pub fn want(&self, paths: Vec<PathBuf>) {
        let _ = self.wanted.send(paths);
    }

    pub fn arrived(&self) -> Option<(PathBuf, Result<Picture, String>)> {
        self.arrived.try_recv().ok()
    }
}
