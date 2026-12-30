//! Brings what other threads find out to the window, and gives them their work.

use crate::door::Step;
use crate::model::{Id, Message, News};
use crate::picture::{Picture, Want};
use kit::Win;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// The window gets this when something waits in its box.
pub const NEWS: u32 = WM_APP + 1;

pub enum Told {
    Door(Step),
    /// What Discord's own app has to say, if it stands in the window.
    App(crate::page::Said),
    /// Whether Discord can be reached right now.
    Online(bool),
    /// Discord doesn't take the key on the line. Elsewhere it may still be good.
    Out { is_key_good: bool },
    News(News),
    /// Messages before some message, or the newest ones. Nothing if they couldn't be loaded.
    History { channel: Id, before: Id, messages: Result<Vec<Message>, String> },
    Sent { channel: Id, token: u64, message: Result<Box<Message>, String> },
    /// A conversation that was asked for is there.
    Met(Id),
    /// How much of the files has gone out, from 0 to 1.
    Sending { token: u64, part: f32 },
    /// The door to a call is open, for the session with this name.
    Entrance(crate::wire::Entrance, String),
    /// Where this account is in a call now, as Discord sees it.
    Moved(Id),
    /// What happens in the call with this number.
    Call(u32, crate::call::News),
    Plugin(crate::plugins::Wish),
    /// What a page wanted to know.
    Papers(crate::book::Page, Vec<Result<serde_json::Value, String>>),
    /// What Discord said to something on a page.
    Acted(crate::book::Page, crate::book::Then, Result<serde_json::Value, String>),
    /// Something that was asked for did not work.
    Problem(String),
    Picture(Want, Option<Picture>),
    /// A new version of Kcord is there and waits.
    Fresh(String),
    /// Where something was saved.
    Saved(std::path::PathBuf),
}

#[derive(Clone)]
pub struct Post {
    window: isize,
    letters: Arc<Mutex<Vec<Told>>>,
}

impl Post {
    pub fn new(win: Win) -> Self {
        Self { window: win.hwnd.0 as isize, letters: Default::default() }
    }

    pub fn tell(&self, told: Told) {
        let mut letters = self.letters.lock().unwrap();
        letters.push(told);
        if letters.len() == 1 {
            Win { hwnd: HWND(self.window as _) }.post(NEWS, 0, 0);
        }
    }

    pub fn tell_some(&self, told: Option<Told>) {
        told.into_iter().for_each(|told| self.tell(told));
    }

    pub fn empty(&self) -> Vec<Told> {
        std::mem::take(&mut self.letters.lock().unwrap())
    }
}

type Job = Box<dyn FnOnce() + Send>;

/// Does jobs in their order, `most` of them at a time. Its threads only live while there is work.
#[derive(Clone)]
pub struct Lane {
    jobs: Arc<Mutex<(VecDeque<Job>, usize)>>,
    most: usize,
}

impl Lane {
    pub fn new(most: usize) -> Self {
        Self { jobs: Default::default(), most }
    }

    pub fn add(&self, job: impl FnOnce() + Send + 'static) {
        let mut jobs = self.jobs.lock().unwrap();
        jobs.0.push_back(Box::new(job));
        if jobs.1 < self.most {
            jobs.1 += 1;
            let jobs = self.jobs.clone();
            let work = move || loop {
                let next = {
                    let mut jobs = jobs.lock().unwrap();
                    let next = jobs.0.pop_front();
                    jobs.1 -= next.is_none() as usize;
                    next
                };
                match next {
                    Some(job) => job(),
                    None => return,
                }
            };
            let _ = std::thread::Builder::new().stack_size(512 << 10).spawn(work);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_are_done_in_order() {
        let (lane, done) = (Lane::new(1), Arc::new(Mutex::new(Vec::new())));
        let (tell, heard) = std::sync::mpsc::channel();
        for i in 0..50 {
            let (done, tell) = (done.clone(), tell.clone());
            lane.add(move || {
                done.lock().unwrap().push(i);
                let _ = tell.send(());
            });
        }
        heard.iter().take(50).for_each(drop);
        assert_eq!(*done.lock().unwrap(), (0..50).collect::<Vec<_>>());
    }
}
