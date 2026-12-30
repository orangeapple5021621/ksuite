//! Discord's own pages, shown inside the window by Tangerine: the one for signing in, or its whole app. The
//! password, the question whether somebody is human and the code from the phone stay between the person and Discord.
//! After signing in this program only takes the key, and the engine is gone again. The whole app is one more page
//! of the Tangerine that is running, or of one that starts for it, and keeps its sign-in there, in a folder of its own.

use crate::door::Step;
use crate::key::Key;
use crate::pipes::{Met, Pipes};
use crate::post::{Post, Told};
use kit::Win;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::core::{Owned, Result};
use windows::Win32::Foundation::{HANDLE, HWND, RECT};
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::System::IO::CancelIoEx;
use windows::Win32::UI::WindowsAndMessaging::*;

const MISSING: &str = "Kcord shows Discord's page with Tangerine, and that is missing. Sign in with your phone instead.";
const BROKEN: &str = "Discord's page closed by itself. Try it again, or sign in with your phone.";
const AWAY: &str = "Discord can't be reached. Is the internet on?";
/// After this long the page is shown even if nothing can be typed there.
const PATIENCE: Duration = Duration::from_secs(5);
/// This long the engine may take to write down what it has to keep.
const FAREWELL: Duration = Duration::from_secs(4);
/// A Tangerine that was running already takes the page over from the one that was started, at most this long
/// after that one has ended.
const HANDOVER: Duration = Duration::from_secs(10);
/// A Tangerine that has let go of the page may take this long to end.
const LAST_BREATH: u32 = 10_000;
/// The page is asked for again when it has gone by itself, but not more often than this in this time.
const TRIES: usize = 3;
const OFTEN: Duration = Duration::from_secs(120);
/// The folder of the app's sign-in among Tangerine's, and the note that it is to go.
const KEPT: &str = r"User Data\Kcord";
const WISH: &str = "Kcord forgets";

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
    /// Whether nobody has touched the page for a while.
    Quiet(bool),
    /// The page has gone by itself, and another one is on its way.
    Gone,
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
    since: Mutex<Option<Instant>>,
    is_over: AtomicBool,
    ear: Mutex<Ear>,
}

/// The way to the page of the whole app.
#[derive(Default)]
struct Ear {
    to: Option<File>,
    /// The pipe that the page's words come through, while somebody waits for them.
    from: Option<isize>,
    /// The colours, for every page that comes.
    worn: Option<String>,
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

    fn order(&self, words: &str) {
        let Ok(mut ear) = self.ear.lock() else { return };
        if words.starts_with("wear ") {
            ear.worn = Some(words.into());
        }
        if ear.to.as_mut().is_some_and(|to| writeln!(to, "{words}").is_err()) {
            ear.to = None;
        }
    }

    /// A page has come. It hears what Kcord wants from now on, and first of all its colours.
    fn join(&self, mut orders: File, words: &File) {
        let Ok(mut ear) = self.ear.lock() else { return };
        let told = ear.worn.as_ref().is_none_or(|worn| writeln!(orders, "{worn}").is_ok());
        (ear.to, ear.from) = (told.then_some(orders), Some(words.as_raw_handle() as isize));
    }

    /// The page is no more, and the next one begins where the first one did.
    fn part(&self) {
        if let Ok(mut ear) = self.ear.lock() {
            (ear.to, ear.from) = (None, None);
        }
        self.view.store(0, Relaxed);
        self.is_shown.store(false, Relaxed);
        self.since.lock().iter_mut().for_each(|since| **since = None);
    }

    /// Stops waiting for words of a page that says nothing more.
    fn hang_up(&self) {
        if let Some(from) = self.ear.lock().ok().and_then(|ear| ear.from) {
            let _ = unsafe { CancelIoEx(HANDLE(from as *mut _), None) };
        }
    }

    /// Follows what the engine says, until it says nothing more.
    fn follow(&self, words: &mut impl BufRead, post: &Post) {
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
                "there" => self.since.lock().iter_mut().for_each(|since| _ = since.get_or_insert_with(Instant::now)),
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
        "quiet" => Said::Quiet(rest == "1"),
        "close" => Said::Close,
        _ => return None,
    })
}

pub struct Page {
    inside: Arc<Inside>,
    /// The engine of the page for signing in, which is nobody else's.
    engine: Option<Engine>,
    /// Whoever keeps the whole app there.
    keeper: Option<JoinHandle<()>>,
    folder: PathBuf,
    /// What the page kept goes too.
    forgets: bool,
}

struct Engine {
    _child: Child,
    /// Every process of the engine is in it, and ends with it.
    _job: Owned<HANDLE>,
}

// What it holds belongs to the process, not to a thread.
unsafe impl Send for Engine {}

/// Pages of the whole app that are still writing down what they have to keep.
static LEAVING: Mutex<Vec<JoinHandle<()>>> = Mutex::new(Vec::new());

fn folder() -> PathBuf {
    kit::settings::folder().join("sign in")
}

/// Where the whole app kept its sign-in while it had an engine of its own.
fn old_folder() -> PathBuf {
    kit::settings::folder().join("discord app")
}

/// Where everything of Tangerine lies that belongs to the person.
fn home() -> PathBuf {
    let usual = || PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Tangerine");
    std::env::var_os("TANGERINE_HOME").map_or_else(usual, PathBuf::from)
}

fn engine() -> Option<PathBuf> {
    #[cfg(feature = "rehearse")]
    if let Some(engine) = std::env::var_os("KCORD_ENGINE") {
        return Some(engine.into());
    }
    kit::sibling(r"Tangerine\Tangerine.exe").map(Into::into)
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
            since: Mutex::new(None),
            is_over: AtomicBool::new(false),
            ear: Mutex::default(),
        });
        let folder = folder().join(crate::model::now().to_string());
        // A page that is leaving may still be forgetting what the next one would find.
        settle();
        let (engine, keeper) = match (engine(), what) {
            (Some(engine), What::SignIn) => (load(&engine, &folder, win, &inside, &post).ok(), None),
            (Some(engine), What::Whole) => {
                let (window, inside, post) = (win.hwnd.0 as isize, inside.clone(), post.clone());
                (None, Some(std::thread::spawn(move || keep(&engine, window, &inside, &post))))
            }
            (None, _) => (None, None),
        };
        if engine.is_none() && keeper.is_none() {
            inside.fail(&post, MISSING);
        }
        Self { inside, engine, keeper, folder, forgets: what == What::SignIn }
    }

    pub fn lay(&self, area: RECT) {
        if let Ok(mut known) = self.inside.area.lock() {
            *known = area;
        }
        self.inside.place();
    }

    /// Shows the page if it is there for long and still doesn't look like it should. Asked again and again until then.
    pub fn look(&self, post: &Post) {
        let is_late = self.inside.since.lock().is_ok_and(|since| since.is_some_and(|since| since.elapsed() > PATIENCE));
        if is_late && !self.inside.is_over.load(Relaxed) {
            self.inside.show(post);
        }
    }

    /// Lets the page rest while nobody looks. Messages and calls go on.
    pub fn away(&self, is_away: bool) {
        if self.inside.is_away.swap(is_away, Relaxed) != is_away {
            self.inside.place();
        }
    }

    /// Tells the whole app something. What the words are is between Kcord and Tangerine.
    pub fn order(&self, words: &str) {
        self.inside.order(words);
    }

    /// Closes the page together with everything it kept.
    pub fn forget(mut self) {
        self.forgets = true;
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.inside.is_over.store(true, Relaxed);
        let Some(keeper) = self.keeper.take() else {
            self.engine = None;
            return if self.forgets { remove(self.folder.clone()) };
        };
        if self.forgets {
            leave_wish();
        }
        self.inside.order(if self.forgets { "forget" } else { "quit" });
        let inside = self.inside.clone();
        let leaves = std::thread::spawn(move || {
            let start = Instant::now();
            while start.elapsed() < FAREWELL && !keeper.is_finished() {
                std::thread::sleep(Duration::from_millis(15));
            }
            inside.hang_up();
            let _ = keeper.join();
        });
        LEAVING.lock().unwrap().push(leaves);
    }
}

/// Waits until every page has written down what it had to keep.
pub fn settle() {
    let all = std::mem::take(&mut *LEAVING.lock().unwrap());
    all.into_iter().for_each(|leaves| _ = leaves.join());
}

/// Removes what earlier pages left behind, and what the first Kcord kept, which showed Discord with WebView2. What
/// the app kept while it had an engine of its own moves to Tangerine.
pub fn clean() {
    remove(folder());
    remove(kit::settings::folder().join("discord"));
    let (before, kept) = (old_folder().join(r"User Data\Default"), home().join(KEPT));
    if before.is_dir() && !kept.exists() && kept.parent().is_some_and(|among| std::fs::create_dir_all(among).is_ok()) {
        let _ = std::fs::rename(before, kept);
    }
    remove(old_folder());
}

/// Tangerine reads this before it shows the app again, and throws away what the app kept.
fn leave_wish() {
    if home().join(KEPT).exists() {
        let _ = std::fs::write(home().join(WISH), "");
    }
}

/// Removes everything that Discord's app kept. What a Tangerine that is running holds on to goes when it starts next.
pub fn forget() {
    leave_wish();
    if std::fs::remove_dir_all(home().join(KEPT)).is_ok() {
        let _ = std::fs::remove_file(home().join(WISH));
    }
    let _ = std::fs::remove_dir_all(old_folder());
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

/// Keeps the whole app there: asks Tangerine for its page, follows what it says, and asks again when the page has
/// gone by itself, which is what happens when Tangerine ends.
fn keep(engine: &Path, window: isize, inside: &Inside, post: &Post) {
    let mut starts: Vec<Instant> = Vec::new();
    while !inside.is_over.load(Relaxed) {
        starts.retain(|start| start.elapsed() < OFTEN);
        if starts.len() == TRIES {
            return inside.fail(post, BROKEN);
        }
        starts.push(Instant::now());
        let Some(met) = reach(engine, window, inside) else { continue };
        let host = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, met.engine) }.map(|host| unsafe { Owned::new(host) });
        let mut words = BufReader::new(met.words);
        inside.join(met.orders, words.get_ref());
        inside.follow(&mut words, post);
        inside.part();
        drop(words);
        if inside.is_over.load(Relaxed) {
            return;
        }
        post.tell(Told::App(Said::Gone));
        // A Tangerine that is ending would take the next wish down with it.
        if let Ok(host) = host {
            unsafe { WaitForSingleObject(*host, LAST_BREATH) };
        }
    }
}

/// Asks for the page. The Tangerine that is started shows it itself, or passes the wish on to one that is running.
fn reach(engine: &Path, window: isize, inside: &Inside) -> Option<Met> {
    let pipes = Pipes::new().ok()?;
    let wish = [format!("--discord={window}"), format!("--line={}", pipes.name())];
    let mut starter = Command::new(engine).args(wish).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().ok()?;
    let mut ended: Option<Instant> = None;
    pipes.meet(engine, || {
        if ended.is_none() && !matches!(starter.try_wait(), Ok(None)) {
            ended = Some(Instant::now());
        }
        !inside.is_over.load(Relaxed) && ended.is_none_or(|ended| ended.elapsed() < HANDOVER)
    })
}

/// Starts an engine for the page that somebody signs in on. It keeps nothing and ends with the page.
fn load(engine: &Path, folder: &Path, win: Win, inside: &Arc<Inside>, post: &Post) -> Result<Engine> {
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
    std::thread::spawn(move || {
        words.into_iter().for_each(|words| inside.follow(&mut BufReader::new(words), &post));
        inside.fail(&post, BROKEN);
    });
    Ok(Engine { _child: child, _job: job })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_app_says_is_understood() {
        assert!(matches!(said("notice", r#"[3,"Mira","Hello: \"you\""]"#), Some(Said::Notice { id: 3, title, text }) if title == "Mira" && text == "Hello: \"you\""));
        assert!(matches!(said("colour", "1973794"), Some(Said::Colour(0x1E1E22))) && said("colour", "99999999").is_none());
        assert!(matches!((said("full", "1"), said("call", "0"), said("inside", "")), (Some(Said::Full(true)), Some(Said::Call(false)), Some(Said::Inside(true)))));
        assert!(matches!(said("quiet", "1"), Some(Said::Quiet(true))) && said("notice", "[3]").is_none() && said("key", "abc").is_none());
    }
}
