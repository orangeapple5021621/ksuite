//! What takes a moment and happens beside the window: dressing Spotify, taking our part out, starting it.

use crate::look::Look;
use crate::plugins::Plugins;
use crate::weave::{Place, State};
use crate::{dress, spotify};
use std::io::Result;
use std::sync::mpsc::{channel, Receiver, Sender};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Tells the window that there is something to read.
pub const NEWS: u32 = WM_APP + 1;

pub enum Job {
    /// Only sees how things are.
    See,
    Dress(Look),
    PutOn(Look),
    /// Gets the plugins and puts them on together with the look.
    AddPlugins(Look),
    TakeOut,
    Open(Look),
}

#[derive(Clone, PartialEq, Debug)]
pub struct News {
    pub state: State,
    /// Whether Spotify has everything that was chosen. It takes over another plugin only when it starts.
    pub is_current: bool,
    pub version: String,
    pub runs: bool,
    pub problem: Option<String>,
}

pub struct Worker {
    jobs: Sender<Job>,
    news: Receiver<News>,
}

impl Worker {
    pub fn start(window: HWND) -> Self {
        let ((jobs, take), (tell, news)) = (channel(), channel());
        let window = window.0 as isize;
        std::thread::spawn(move || {
            for job in take {
                let problem = carry_out(job).err().map(|problem| told(&problem));
                let program = spotify::program();
                let _ = tell.send(News { state: Place::here().state(), is_current: Place::here().is_current(&Plugins::here().key(&spotify::version(&program))), version: spotify::version(&program), runs: spotify::is_running(), problem });
                let _ = unsafe { PostMessageW(Some(HWND(window as *mut _)), NEWS, WPARAM(0), LPARAM(0)) };
            }
        });
        Self { jobs, news }
    }

    pub fn ask(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    pub fn news(&self) -> Option<News> {
        self.news.try_iter().last()
    }
}

/// Our own words where there are some, instead of a number from Windows.
fn told(problem: &std::io::Error) -> String {
    match problem.raw_os_error() {
        Some(_) => "Spotify's files couldn't be changed. Close Spotify and try once more".into(),
        None => problem.to_string(),
    }
}

fn carry_out(job: Job) -> Result<()> {
    let place = Place::here();
    match job {
        Job::See => Ok(()),
        Job::Dress(look) if place.state() == State::Ours => dress::put(&look, &place.ours()),
        Job::Dress(_) => Ok(()),
        Job::PutOn(look) => {
            let done = put_on(&place, &look, spotify::close);
            tell_the_start_menu();
            if place.state() == State::Ours {
                spotify::start()?;
            }
            done
        }
        Job::AddPlugins(look) => {
            Plugins::here().fetch()?;
            carry_out(Job::PutOn(look))
        }
        Job::TakeOut => {
            let ran = spotify::is_running();
            spotify::close();
            place.take_out()?;
            tell_the_start_menu();
            if ran { spotify::start() } else { Ok(()) }
        }
        Job::Open(look) => open(&look),
    }
}

/// Spotify and Kify are one entry there while the look is on, and two without it.
fn tell_the_start_menu() {
    let _ = kit::sibling("kshell.exe").map(|bar| std::process::Command::new(bar).arg("--index").spawn());
}

/// Everything is made ready before Spotify has to be closed. A look without plugins is better than none, so what is wrong
/// with them is only told.
fn put_on(place: &Place, look: &Look, close: impl FnOnce()) -> Result<()> {
    let (plugins, version) = (Plugins::here(), spotify::version(&spotify::program()));
    let source = place.source(&version, &spotify::spicetify())?;
    let (pages, problem) = match plugins.pages(&version, &source) {
        Ok(pages) => (pages, Ok(())),
        Err(problem) => (None, Err(problem)),
    };
    close();
    place.put(&version, &source, pages.as_deref(), &plugins.key(&version))?;
    dress::put(look, &place.ours())?;
    problem
}

/// Starts Spotify, or brings it to the front.
pub fn open(look: &Look) -> Result<()> {
    refresh(look);
    spotify::start()
}

/// Puts our part in again if an update has taken it away or made it old, or if other plugins were chosen. Music without
/// our look is better than none, so nothing is said if that fails. An open Spotify takes over the styles, and the rest
/// when it starts anew.
pub fn refresh(look: &Look) {
    let (place, plugins, version) = (Place::here(), Plugins::here(), spotify::version(&spotify::program()));
    if place.is_wanted() && !place.is_current(&plugins.key(&version)) {
        if !spotify::is_running() {
            let _ = put_on(&place, look, || {});
            return;
        }
        // Then it is quick once Spotify is closed.
        let _ = place.source(&version, &spotify::spicetify()).and_then(|source| plugins.pages(&version, &source));
    }
    if place.state() == State::Ours {
        let _ = dress::put(look, &place.ours());
    }
}
