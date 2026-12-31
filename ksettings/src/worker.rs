//! Reads pages and carries out changes on a thread of its own, so the window never waits for Windows.

use crate::pages::{tools, Page};
use crate::rows::{Act, Change, Group};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_CLOSE};

/// A page was read and waits in `take`.
pub const LOADED: u32 = WM_APP + 1;
/// The window is to show another page.
pub const GO: u32 = WM_APP + 2;

enum Job {
    Load(Page),
    Change(Act, Change),
}

static JOBS: Mutex<Option<Sender<Job>>> = Mutex::new(None);
/// The window that shows the pages.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
static FRESH: Mutex<Option<(Page, Vec<Group>)>> = Mutex::new(None);

pub fn start(target: HWND) {
    let (sender, jobs) = channel();
    *JOBS.lock().unwrap() = Some(sender);
    WINDOW.store(target.0 as isize, Ordering::Relaxed);
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || {
        prepare();
        work(jobs, |page, groups| {
            *FRESH.lock().unwrap() = Some((page, groups));
            let _ = unsafe { PostMessageW(Some(window()), LOADED, WPARAM(0), LPARAM(0)) };
        });
    });
}

pub fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

pub fn go(page: Page) {
    let _ = unsafe { PostMessageW(Some(window()), GO, WPARAM(page as usize), LPARAM(0)) };
}

/// The row that lights up on the page that is shown next.
static SOUGHT: Mutex<Option<&'static str>> = Mutex::new(None);

pub fn seek(row: &'static str) {
    *SOUGHT.lock().unwrap() = Some(row).filter(|row| !row.is_empty());
}

pub fn sought() -> Option<&'static str> {
    SOUGHT.lock().unwrap().take()
}

pub fn close() {
    let _ = unsafe { PostMessageW(Some(window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

pub fn prepare() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

pub fn load(page: Page) {
    send(Job::Load(page));
}

pub fn change(act: &Act, change: Change) {
    send(Job::Change(act.clone(), change));
}

pub fn take() -> Option<(Page, Vec<Group>)> {
    FRESH.lock().unwrap().take()
}

fn send(job: Job) {
    if let Some(jobs) = &*JOBS.lock().unwrap() {
        let _ = jobs.send(job);
    }
}

/// While a slider moves only its latest position counts, and a page is read once it is quiet.
fn work(jobs: Receiver<Job>, mut show: impl FnMut(Page, Vec<Group>)) {
    let mut wanted = None;
    while let Ok(first) = jobs.recv() {
        let mut waiting = Vec::from([first]);
        waiting.extend(jobs.try_iter());
        for i in 0..waiting.len() {
            match (&waiting[i], waiting.get(i + 1)) {
                (Job::Change(act, Change::Level(_)), Some(Job::Change(next, Change::Level(_)))) if Arc::ptr_eq(act, next) => {}
                (Job::Change(act, change), _) => {
                    tools::complain("");
                    act(change.clone());
                }
                (Job::Load(page), _) => {
                    if wanted.replace(*page) != Some(*page) {
                        tools::complain("");
                    }
                }
            }
        }
        if let Some(page) = wanted.filter(|_| waiting.iter().any(|job| matches!(job, Job::Load(_)))) {
            show(page, page.read());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moving_slider_only_sets_its_last_position() {
        let (sender, jobs) = channel();
        let set = Arc::new(Mutex::new(Vec::new()));
        let seen = set.clone();
        let act: Act = Arc::new(move |change| seen.lock().unwrap().push(change));
        for i in 0..5 {
            sender.send(Job::Change(act.clone(), Change::Level(i as f32))).unwrap();
        }
        sender.send(Job::Change(act.clone(), Change::On(true))).unwrap();
        drop(sender);
        work(jobs, |_, _| panic!("nobody asked for a page"));
        assert_eq!(*set.lock().unwrap(), [Change::Level(4.0), Change::On(true)]);
    }
}
