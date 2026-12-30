//! Discord's own pages, shown inside the window by Tangerine: the one for signing in, or its whole app. The
//! password, the question whether somebody is human and the code from the phone stay between the person and Discord.
//! After signing in this program only takes the key, and the engine is gone again. The whole app keeps its sign-in
//! itself, in a folder of its own.

use crate::door::Step;
use crate::key::Key;
use crate::post::{Post, Told};
use kit::Win;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{Owned, Result};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{OpenProcess, SetProcessWorkingSetSize, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA};
use windows::Win32::UI::WindowsAndMessaging::*;

const MISSING: &str = "Kcord shows Discord's page with Tangerine, and that is missing. Sign in with your phone instead.";
const BROKEN: &str = "Discord's page closed by itself. Try it again, or sign in with your phone.";
const AWAY: &str = "Discord can't be reached. Is the internet on?";
/// After this long the page is shown even if nothing can be typed there.
const PATIENCE: Duration = Duration::from_secs(5);
/// This long the engine may take to write down what it has to keep.
const FAREWELL: Duration = Duration::from_secs(4);

/// What Discord's whole app has to say.
pub enum Said {
    /// Whether somebody is signed in there.
    Inside(bool),
    /// A film or a stream wants the whole screen, or gives it back.
    Full(bool),
    /// The colour of the page's upper edge.
    Colour(u32),
    Notice { id: u32, title: String, text: String },
    /// Whether Discord is set to light.
    Light(bool),
    Saved(PathBuf),
    /// Whether the microphone is in use.
    Call(bool),
    /// Alt and F4 were pressed.
    Close,
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    SignIn,
    Whole,
}

struct Inside {
    what: What,
    /// The window of the page, once there is one.
    view: AtomicIsize,
    area: Mutex<RECT>,
    is_shown: AtomicBool,
    /// Nobody looks at the window.
    is_away: AtomicBool,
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
            let sight = if self.is_away.load(Relaxed) { SWP_HIDEWINDOW } else { SWP_SHOWWINDOW };
            let _ = unsafe { SetWindowPos(HWND(view as *mut _), None, area.left, top, area.right - area.left, area.bottom - area.top, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | sight) };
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
                "key" if self.what == What::SignIn => {
                    self.is_over.store(true, Relaxed);
                    return post.tell(Told::Door(Step::In(Key::new(rest.into()))));
                }
                _ if self.what == What::Whole => post.tell_some(said(word, rest).map(Told::App)),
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

fn said(word: &str, rest: &str) -> Option<Said> {
    Some(match word {
        "inside" => Said::Inside(true),
        "outside" => Said::Inside(false),
        "full" => Said::Full(rest == "1"),
        "call" => Said::Call(rest == "1"),
        "colour" => Said::Colour(rest.parse().ok().filter(|colour| *colour <= 0xFF_FFFF)?),
        "notice" => {
            let (id, title, text) = serde_json::from_str(rest).ok()?;
            Said::Notice { id, title, text }
        }
        "saved" => Said::Saved(rest.into()),
        "light" => Said::Light(rest == "1"),
        "close" => Said::Close,
        _ => return None,
    })
}

pub struct Page {
    inside: Arc<Inside>,
    engine: Option<Engine>,
    folder: PathBuf,
    /// What the page kept goes too.
    forgets: bool,
}

struct Engine {
    child: Child,
    ear: Option<ChildStdin>,
    /// Every process of the engine is in it, and ends with it.
    job: Owned<HANDLE>,
}

// What it holds belongs to the process, not to a thread.
unsafe impl Send for Engine {}

/// Engines that are still writing down what they have to keep.
static LEAVING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

fn folder() -> PathBuf {
    kit::settings::folder().join("sign in")
}

/// Holds the sign-in of Discord's whole app, like a browser does. Windows locks it to this account.
fn whole_folder() -> PathBuf {
    kit::settings::folder().join("discord app")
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
    pub fn open(win: Win, area: RECT, post: Post, what: What) -> Self {
        let inside = Arc::new(Inside {
            what,
            view: AtomicIsize::new(0),
            area: Mutex::new(area),
            is_shown: AtomicBool::new(false),
            is_away: AtomicBool::new(false),
            since: OnceLock::new(),
            is_over: AtomicBool::new(false),
        });
        let folder = match what {
            What::SignIn => folder().join(crate::model::now().to_string()),
            What::Whole => whole_folder(),
        };
        // Two engines can't share what is kept.
        settle();
        let engine = engine().and_then(|engine| load(&engine, &folder, win, &inside, &post).ok());
        if engine.is_none() {
            inside.fail(&post, MISSING);
        }
        Self { inside, engine, folder, forgets: what == What::SignIn }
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

    /// Lets the page rest while nobody looks. Messages and calls go on.
    pub fn away(&self, is_away: bool) {
        if self.inside.is_away.swap(is_away, Relaxed) != is_away {
            self.inside.place();
        }
    }

    pub fn order(&mut self, words: &str) {
        if let Some(ear) = self.engine.as_mut().and_then(|engine| engine.ear.as_mut()) {
            let _ = writeln!(ear, "{words}");
        }
    }

    /// Takes what is not in use right now out of memory, in every process of the engine. What is still needed
    /// comes straight back.
    pub fn trim(&self) {
        self.engine.iter().flat_map(|engine| members(*engine.job)).for_each(trim);
    }

    /// Closes the page together with everything it kept.
    pub fn forget(mut self) {
        self.forgets = true;
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.inside.is_over.store(true, Relaxed);
        self.order("quit");
        if let Some(mut engine) = self.engine.take() {
            if self.inside.what == What::Whole {
                let folder = self.forgets.then(|| self.folder.clone());
                let leaves = std::thread::spawn(move || {
                    let start = Instant::now();
                    while start.elapsed() < FAREWELL && matches!(engine.child.try_wait(), Ok(None)) {
                        std::thread::sleep(Duration::from_millis(15));
                    }
                    drop(engine);
                    folder.iter().for_each(|folder| _ = is_gone(folder));
                });
                return LEAVING.lock().unwrap().push(leaves);
            }
        }
        if self.forgets {
            remove(self.folder.clone());
        }
    }
}

/// Waits until every engine has written down what it had to keep.
pub fn settle() {
    let all = std::mem::take(&mut *LEAVING.lock().unwrap());
    all.into_iter().for_each(|leaves| _ = leaves.join());
}

/// Removes what earlier pages left behind, and what the first Kcord kept, which showed Discord with WebView2.
pub fn clean() {
    remove(folder());
    remove(kit::settings::folder().join("discord"));
}

/// Removes everything that Discord's app kept.
pub fn forget() {
    let _ = std::fs::remove_dir_all(whole_folder());
}

/// As soon as Windows lets go of it.
fn is_gone(folder: &Path) -> bool {
    (0..20).any(|_| {
        std::thread::sleep(Duration::from_millis(150));
        std::fs::remove_dir_all(folder).is_ok() || !folder.exists()
    })
}

fn remove(folder: PathBuf) {
    if folder.exists() {
        std::thread::spawn(move || is_gone(&folder));
    }
}

fn members(job: HANDLE) -> Vec<u32> {
    // Two counts, and then up to this many numbers.
    const MOST: usize = 64;
    let mut list = [0usize; 1 + MOST];
    let count = unsafe { QueryInformationJobObject(Some(job), JobObjectBasicProcessIdList, list.as_mut_ptr().cast(), size_of_val(&list) as u32, None) }.map_or(0, |()| list[0] >> 32);
    list[1..].iter().take(count).map(|id| *id as u32).collect()
}

fn trim(id: u32) {
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_QUOTA, false, id) {
            let _ = SetProcessWorkingSetSize(*Owned::new(process), usize::MAX, usize::MAX);
        }
    }
}

fn load(engine: &Path, folder: &Path, win: Win, inside: &Arc<Inside>, post: &Post) -> Result<Engine> {
    std::fs::create_dir_all(folder)?;
    let job = unsafe {
        let job = Owned::new(CreateJobObjectW(None, None)?);
        let mut rules = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        rules.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(*job, JobObjectExtendedLimitInformation, (&raw const rules).cast(), size_of_val(&rules) as u32)?;
        job
    };
    let (how, ear) = match inside.what {
        What::SignIn => ("sign-in", Stdio::null()),
        What::Whole => ("discord", Stdio::piped()),
    };
    let mut child = Command::new(engine).arg(format!("--{how}={}", win.hwnd.0 as isize)).env("TANGERINE_HOME", folder).stdin(ear).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    if let Err(wrong) = unsafe { AssignProcessToJobObject(*job, HANDLE(child.as_raw_handle())) } {
        let _ = child.kill();
        return Err(wrong);
    }
    let (inside, post, words, ear) = (inside.clone(), post.clone(), child.stdout.take(), child.stdin.take());
    std::thread::spawn(move || words.into_iter().for_each(|words| inside.follow(BufReader::new(words), &post)));
    Ok(Engine { child, ear, job })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_app_says_is_understood() {
        assert!(matches!(said("notice", r#"[3,"Mira","Hello: \"you\""]"#), Some(Said::Notice { id: 3, title, text }) if title == "Mira" && text == "Hello: \"you\""));
        assert!(matches!(said("colour", "1973794"), Some(Said::Colour(0x1E1E22))) && said("colour", "99999999").is_none());
        assert!(matches!((said("full", "1"), said("call", "0"), said("inside", "")), (Some(Said::Full(true)), Some(Said::Call(false)), Some(Said::Inside(true)))));
        assert!(said("notice", "[3]").is_none() && said("key", "abc").is_none());
    }
}
