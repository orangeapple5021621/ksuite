//! Discord's own page for signing in, shown inside the window by Tangerine. The password, the question whether
//! somebody is human and the code from the phone stay between the person and Discord; this program only takes
//! the key at the end, and then the whole engine is gone again.

use crate::door::Step;
use crate::key::Key;
use crate::post::{Post, Told};
use kit::Win;
use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{Owned, Result};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::JobObjects::*;
use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOZORDER};

const MISSING: &str = "Kcord shows Discord's page with Tangerine, and that is missing. Sign in with your phone instead.";
const BROKEN: &str = "Discord's page closed by itself. Try it again, or sign in with your phone.";
const AWAY: &str = "Discord can't be reached. Is the internet on?";
/// After this long the page is shown even if nothing can be typed there.
const PATIENCE: Duration = Duration::from_secs(5);

struct Inside {
    /// The window of the page, once there is one.
    view: AtomicIsize,
    area: Mutex<RECT>,
    is_shown: AtomicBool,
    /// When the page itself had arrived.
    since: OnceLock<Instant>,
    is_over: AtomicBool,
}

impl Inside {
    /// Until it can be used, the page stands below the window's edge.
    fn place(&self) {
        let view = self.view.load(Relaxed);
        let Ok(area) = self.area.lock() else { return };
        if view != 0 {
            let top = if self.is_shown.load(Relaxed) { area.top } else { area.top + area.bottom };
            let _ = unsafe { SetWindowPos(HWND(view as *mut _), None, area.left, top, area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
        }
    }

    fn show(&self, post: &Post) {
        if !self.is_shown.swap(true, Relaxed) {
            self.place();
            post.tell(Told::Door(Step::Shown));
        }
    }

    /// Follows what the engine says, until it says nothing more.
    fn follow(&self, words: impl BufRead, post: &Post) {
        for line in words.lines().map_while(std::io::Result::ok) {
            if self.is_over.load(Relaxed) {
                return;
            }
            let (word, rest) = line.split_once(' ').unwrap_or((&line, ""));
            match word {
                "window" => {
                    self.view.store(rest.parse().unwrap_or(0), Relaxed);
                    self.place();
                }
                "there" => _ = self.since.set(Instant::now()),
                "shown" => self.show(post),
                "open" => crate::native::open_link(rest),
                "away" => return self.fail(post, AWAY),
                "key" => {
                    self.is_over.store(true, Relaxed);
                    return post.tell(Told::Door(Step::In(Key::new(rest.into()))));
                }
                _ => {}
            }
        }
        self.fail(post, BROKEN);
    }

    fn fail(&self, post: &Post, why: &'static str) {
        if !self.is_over.swap(true, Relaxed) {
            post.tell(Told::Door(Step::Failed(why)));
        }
    }
}

pub struct Page {
    inside: Arc<Inside>,
    /// Every process of the engine is in it, and ends with it.
    job: Option<Owned<HANDLE>>,
    folder: PathBuf,
}

fn folder() -> PathBuf {
    kit::settings::folder().join("sign in")
}

fn engine() -> Option<PathBuf> {
    #[cfg(feature = "rehearse")]
    if let Some(engine) = std::env::var_os("KCORD_ENGINE") {
        return Some(engine.into());
    }
    kit::sibling("Tangerine\\Tangerine.exe").map(Into::into)
}

impl Page {
    /// Loads the page. It appears in `area` of the window once it is there.
    pub fn open(win: Win, area: RECT, post: Post) -> Self {
        let inside = Arc::new(Inside { view: AtomicIsize::new(0), area: Mutex::new(area), is_shown: AtomicBool::new(false), since: OnceLock::new(), is_over: AtomicBool::new(false) });
        let folder = folder().join(crate::model::now().to_string());
        let job = match engine() {
            Some(engine) => load(&engine, &folder, win, &inside, &post).ok(),
            None => None,
        };
        if job.is_none() {
            inside.fail(&post, MISSING);
        }
        Self { inside, job, folder }
    }

    pub fn lay(&self, area: RECT) {
        if let Ok(mut known) = self.inside.area.lock() {
            *known = area;
        }
        self.inside.place();
    }

    /// Shows the page if it is there for long and still doesn't look like it should. Asked again and again until then.
    pub fn look(&self, post: &Post) {
        if self.inside.since.get().is_some_and(|since| since.elapsed() > PATIENCE) && !self.inside.is_over.load(Relaxed) {
            self.inside.show(post);
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.inside.is_over.store(true, Relaxed);
        self.job = None;
        remove(self.folder.clone());
    }
}

/// Removes what earlier pages left behind.
pub fn clean() {
    remove(folder());
}

/// As soon as Windows lets go of it.
fn remove(folder: PathBuf) {
    if folder.exists() {
        std::thread::spawn(move || (0..20).any(|_| {
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_dir_all(&folder).is_ok()
        }));
    }
}

fn load(engine: &Path, folder: &Path, win: Win, inside: &Arc<Inside>, post: &Post) -> Result<Owned<HANDLE>> {
    std::fs::create_dir_all(folder)?;
    let job = unsafe {
        let job = Owned::new(CreateJobObjectW(None, None)?);
        let mut rules = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        rules.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(*job, JobObjectExtendedLimitInformation, (&raw const rules).cast(), size_of_val(&rules) as u32)?;
        job
    };
    let mut child = Command::new(engine).arg(format!("--sign-in={}", win.hwnd.0 as isize)).env("TANGERINE_HOME", folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Err(wrong) = unsafe { AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle())) } {
        let _ = child.kill();
        return Err(wrong);
    }
    let (inside, post, words) = (inside.clone(), post.clone(), child.stdout.take());
    std::thread::spawn(move || words.into_iter().for_each(|words| inside.follow(BufReader::new(words), &post)));
    Ok(job)
}
