//! What is being installed or removed, one thing after the other.

use crate::native;
use crate::native::catalogue::{Catalogue, Entry};
use crate::native::there::{self, There};
use crate::native::work;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting,
    Asking,
    /// How much of it is here, and how much it will be.
    Loading(u64, Option<u64>),
    Installing,
    /// Its own installer asks its questions.
    #[cfg(windows)]
    Shows,
    Removing,
    /// Whether the PC has to start anew before it is whole.
    Done(bool),
    Stopped,
    Failed(String),
}

impl State {
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Stopped | Self::Failed(_))
    }

    /// Whether nobody knows how long it takes.
    pub fn is_endless(&self) -> bool {
        !self.is_over() && !matches!(self, Self::Waiting | Self::Loading(_, Some(_)))
    }
}

/// Hears how it goes, and says whether to go on.
pub type Tell<'a> = &'a dyn Fn(State) -> bool;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Get,
    Renew,
    Remove,
}

#[derive(Clone)]
pub struct Job {
    pub what: What,
    /// What it is called in the catalogue; programs that this does not know can only be removed.
    pub id: String,
    pub name: String,
    pub old: Option<There>,
    pub state: State,
    stops: Arc<AtomicBool>,
    /// What opens the program, if installing it has put something into Start.
    pub link: Option<PathBuf>,
}

impl Job {
    pub fn new(what: What, id: &str, name: &str, old: Option<There>) -> Self {
        Self { what, id: id.into(), name: name.into(), old, state: State::Waiting, stops: Arc::default(), link: None }
    }

    /// Only what has not begun to change the PC can be stopped.
    pub fn may_stop(&self) -> bool {
        matches!(self.state, State::Waiting | State::Asking | State::Loading(..)) && !self.stops.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.stops.store(true, Ordering::Relaxed);
    }
}

pub enum News {
    State(usize, State, Option<PathBuf>),
    /// What is installed now.
    There(Vec<There>),
}

/// The thread that does it. Jobs go in with their number.
pub struct Worker(Sender<(usize, Job, Arc<Catalogue>)>);

impl Worker {
    pub fn start(tell: impl Fn(News) + Send + 'static) -> Self {
        let (send, jobs) = channel::<(usize, Job, Arc<Catalogue>)>();
        std::thread::spawn(move || {
            native::begin();
            for (at, job, all) in jobs {
                if job.stops.load(Ordering::Relaxed) {
                    tell(News::State(at, State::Stopped, None));
                    continue;
                }
                let (state, link) = run(&job, &all, &|state| {
                    tell(News::State(at, state, None));
                    !job.stops.load(Ordering::Relaxed)
                });
                if state != State::Stopped {
                    tell(News::There(there::all(&all)));
                }
                tell(News::State(at, state, link));
            }
        });
        Self(send)
    }

    pub fn take(&self, at: usize, job: Job, all: Arc<Catalogue>) {
        let _ = self.0.send((at, job, all));
    }
}

fn run(job: &Job, all: &Catalogue, tell: Tell) -> (State, Option<PathBuf>) {
    let entry = || -> Result<&Entry, State> { all.named(&job.id).ok_or(State::Failed("The list no longer has it".into())) };
    match (job.what, &job.old) {
        (What::Remove, Some(old)) => {
            tell(State::Removing);
            (work::remove(old).map_or_else(|error| State::Failed(error.to_string()), |()| State::Done(false)), None)
        }
        (What::Remove, None) => (State::Failed("It is not there any more".into()), None),
        _ => {
            let entry = match entry() {
                Ok(entry) => entry,
                Err(state) => return (state, None),
            };
            let before = work::links();
            let state = work::install(all, entry, job.old.as_ref(), tell);
            let link = matches!(state, State::Done(_)).then(|| new_link(&before, &work::links(), &job.name)).flatten();
            (state, link)
        }
    }
}

/// Of what is new in Start, what is most likely the program itself.
fn new_link(before: &[PathBuf], now: &[PathBuf], name: &str) -> Option<PathBuf> {
    const OTHERS: [&str; 8] = ["uninstall", "remove", "help", "website", "readme", "manual", "license", "release notes"];
    let named = |path: &PathBuf| path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let new = now.iter().filter(|path| !before.contains(path)).filter(|path| !OTHERS.iter().any(|word| named(path).contains(word)));
    let first = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    new.min_by_key(|path| (!named(path).contains(&first), named(path).len())).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_program_is_opened_and_not_its_remover() {
        let paths = |names: &[&str]| names.iter().map(|name| PathBuf::from(format!("C:/Start/{name}.lnk"))).collect::<Vec<_>>();
        let (before, now) = (paths(&["Old"]), paths(&["Old", "Uninstall Tool", "Tool Help", "Another", "Tool 3"]));
        assert_eq!(new_link(&before, &now, "Tool Pro").unwrap().file_stem().unwrap(), "Tool 3");
        assert_eq!(new_link(&before, &before, "Tool"), None);
    }
}
