//! What there is to know about the files in a folder, and when they change.

use kit::Win;
use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags, Timespec};
use rustix::fs::inotify::{add_watch, init, CreateFlags, WatchFlags};
use std::fs::{DirEntry, Metadata};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::sync::Arc;
use windows::Win32::Foundation::HWND;
use windows::Win32::Storage::FileSystem::*;

/// What is said about a file, with its attributes. Links are like what they lead to.
pub fn about(file: &DirEntry) -> Option<(Metadata, u32)> {
    let own = file.metadata().ok()?;
    let is_link = own.is_symlink();
    let about = if is_link { std::fs::metadata(file.path()).unwrap_or(own) } else { own };
    let is_hidden = file.file_name().as_encoded_bytes().starts_with(b".");
    let marks = [(about.is_dir(), FILE_ATTRIBUTE_DIRECTORY), (is_link, FILE_ATTRIBUTE_REPARSE_POINT), (is_hidden, FILE_ATTRIBUTE_HIDDEN)];
    let attributes = marks.iter().filter(|(is_so, _)| *is_so).fold(0, |all, (_, mark)| all | mark.0);
    Some((about, attributes))
}

/// Posts a message to the window soon after anything in the watched folder changes.
pub struct Watch {
    stop: Arc<OwnedFd>,
}

impl Watch {
    pub fn new(folder: &Path, win: Win, message: u32) -> Option<Self> {
        let names = WatchFlags::CREATE | WatchFlags::DELETE | WatchFlags::MOVE | WatchFlags::DELETE_SELF;
        Self::of(folder, win, message, names | WatchFlags::MODIFY | WatchFlags::ATTRIB)
    }

    /// Tells when the folder itself may have been moved away or renamed, of which it knows nothing.
    pub fn above(folder: &Path, win: Win, message: u32) -> Option<Self> {
        Self::of(folder.parent()?, win, message, WatchFlags::DELETE | WatchFlags::MOVE)
    }

    fn of(folder: &Path, win: Win, message: u32, wanted: WatchFlags) -> Option<Self> {
        let changes = init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        add_watch(&changes, folder, wanted | WatchFlags::ONLYDIR).ok()?;
        let stop = Arc::new(eventfd(0, EventfdFlags::CLOEXEC).ok()?);
        let (stops, window) = (stop.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let mut news = [0; 4096];
            while !is_told(&stops, Some(&changes), None) {
                // Copies and downloads change a folder many times a second.
                if is_told(&stops, None, Some(250)) {
                    return;
                }
                while rustix::io::read(&changes, &mut news).is_ok_and(|came| came > 0) {}
                Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
            }
        });
        Some(Self { stop })
    }
}

/// Waits for one of these or until the time is over, in milliseconds. Returns whether the first one has something.
fn is_told(first: &OwnedFd, other: Option<&OwnedFd>, patience: Option<i64>) -> bool {
    let mut lines: Vec<PollFd> = [Some(first), other].into_iter().flatten().map(|line| PollFd::new(line, PollFlags::IN)).collect();
    let patience = patience.map(|long| Timespec { tv_sec: long / 1000, tv_nsec: long % 1000 * 1_000_000 });
    poll(&mut lines, patience.as_ref()).is_err() || !lines[0].revents().is_empty()
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = rustix::io::write(&*self.stop, &1u64.to_ne_bytes());
    }
}
