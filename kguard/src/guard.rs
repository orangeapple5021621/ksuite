//! Puts everything together: what is looked at, and what happens with what was found.

use crate::burst::{self, Burst};
use crate::events::{now, Events};
use crate::journal::{self, Journal};
use crate::kept::Store;
use crate::known::{find, Known, Mark};
use crate::line::Line;
use crate::process::{self, Held};
use crate::scanner::{Answer, Scanner, Verdict};
use crate::starts::{self, Start};
use crate::sweep::Sweep;
use crate::wall::Wall;
use crate::{changes, clock, sniff, wall};
use kguard::options::Options;
use std::collections::VecDeque;
use std::fs::File;
use std::hash::{BuildHasher, RandomState};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{sync_channel, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;
use windows::Win32::Security::Cryptography::*;
use windows::Win32::System::Threading::{IDLE_PRIORITY_CLASS, NORMAL_PRIORITY_CLASS};

/// In seconds.
const BUSY_FOR: u64 = 180;
/// So many written files at once mean that more are waiting.
const MANY: usize = 50;

pub struct Guard {
    pub home: PathBuf,
    options: RwLock<Options>,
    pub events: Events,
    /// On a PC with its hands full, anything less than the usual priority takes a minute for a file.
    pub scanner: Scanner,
    /// For what can wait, and never in the way of the other one.
    pub patient: Scanner,
    pub known: Known,
    pub store: Store,
    pub sweep: Sweep,
    pub wall: Wall,
    pub burst: Burst,
    pub scripts: Scripts,
    /// Until when somebody plays or shows something, in seconds since 1970. What can wait does.
    busy_until: AtomicU64,
    pub is_ending: AtomicBool,
}

/// Scripts that were fine a moment ago. Many programs hand over the same ones again and again.
#[derive(Default)]
pub struct Scripts(Mutex<VecDeque<u64>>);

impl Scripts {
    fn number(content: &[u8]) -> u64 {
        // With a secret of this run, so that nobody can make a bad one look like a good one.
        static SECRET: OnceLock<RandomState> = OnceLock::new();
        SECRET.get_or_init(RandomState::new).hash_one(content)
    }

    pub fn has(&self, content: &[u8]) -> bool {
        self.0.lock().unwrap().contains(&Self::number(content))
    }

    pub fn add(&self, content: &[u8]) {
        let mut all = self.0.lock().unwrap();
        all.truncate(255);
        all.push_front(Self::number(content));
    }

    pub fn forget(&self) {
        self.0.lock().unwrap().clear();
    }
}

/// The name of the collection of rules that is there. Another scanner may have taken it away.
pub fn edition(home: &Path) -> String {
    let name = std::fs::read_to_string(home.join("rules.txt")).map(|text| text.trim().to_string());
    name.ok().filter(|_| home.join("fetched.rules").exists() && home.join("fetched.zip").exists()).unwrap_or("own".into())
}

impl Guard {
    pub fn open(home: PathBuf, engine: PathBuf) -> Arc<Self> {
        let _ = std::fs::create_dir_all(&home);
        let rules = home.join("fetched.rules");
        Arc::new(Self {
            options: RwLock::new(Options::read(&std::fs::read_to_string(home.join("options.txt")).unwrap_or_default())),
            events: Events::open(home.join("events.txt")),
            scanner: Scanner::new(engine.clone(), rules.clone(), NORMAL_PRIORITY_CLASS),
            patient: Scanner::new(engine, rules, IDLE_PRIORITY_CLASS),
            known: Known::open(home.join("known"), &edition(&home)),
            store: Store(home.join("Kept")),
            sweep: Sweep::default(),
            wall: Wall::open(&home),
            burst: Burst::default(),
            scripts: Scripts::default(),
            busy_until: AtomicU64::new(0),
            is_ending: AtomicBool::new(false),
            home,
        })
    }

    pub fn options(&self) -> Options {
        self.options.read().unwrap().clone()
    }

    /// Has to be said again and again, so that nothing waits forever for somebody who is gone.
    pub fn is_busy(&self) -> bool {
        self.busy_until.load(Relaxed) > now()
    }

    pub fn be_busy(&self, is_busy: bool) {
        self.busy_until.store(if is_busy { now() + BUSY_FOR } else { 0 }, Relaxed);
    }

    pub fn change(&self, change: impl FnOnce(&mut Options)) {
        let mut options = self.options.write().unwrap();
        let before = options.clone();
        change(&mut options);
        let _ = std::fs::write(self.home.join("options.txt"), options.text());
        if before.limit() != options.limit() {
            self.known.forget();
            self.scripts.forget();
        }
    }

    /// Starts everything that watches. Each part looks at its own option when something happens, so that a
    /// change counts at once.
    pub fn watch(self: &Arc<Self>) {
        for letter in journal::built_in() {
            let guard = self.clone();
            std::thread::spawn(move || guard.read_journal(letter));
        }
        let guard = self.clone();
        std::thread::spawn(move || guard.hear_starts());
        let guard = self.clone();
        std::thread::spawn(move || changes::watch(&guard));
        let guard = self.clone();
        std::thread::spawn(move || clock::run(&guard));
        let guard = self.clone();
        std::thread::spawn(move || wall::watch(&guard));
        let guard = self.clone();
        std::thread::spawn(move || while !guard.is_ending.load(Relaxed) {
            std::thread::sleep(Duration::from_secs(10));
            guard.scanner.rest();
            guard.patient.rest();
        });
    }

    fn read_journal(self: Arc<Self>, letter: char) {
        // What only administrators can write, like an update of Windows, waits in a line of its own.
        let (open, safe) = (Arc::new(Line::default()), Arc::new(Line::default()));
        for (line, is_safe) in [(open.clone(), false), (safe.clone(), true)] {
            let guard = self.clone();
            std::thread::spawn(move || {
                let Ok(disk) = Journal::open(letter) else { return };
                let scanner = if is_safe { &guard.patient } else { &guard.scanner };
                loop {
                    if let Some(path) = disk.path(line.next()) {
                        guard.written(&path, scanner);
                    }
                }
            });
        }
        while !self.is_ending.load(Relaxed) {
            let Ok(mut journal) = Journal::open(letter) else { return };
            while let Ok(files) = journal.wait() {
                // What is written meanwhile comes in one go, unless there is too much of it anyway.
                if files.len() < MANY {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if self.options.read().unwrap().is("locking") {
                    files.iter().for_each(|file| burst::look(&self, &file.name));
                }
                if self.options.read().unwrap().is("files") {
                    for file in files.iter().filter(|file| !sniff::is_dull(&file.name)) {
                        let Some(path) = journal.path(file.id) else { continue };
                        if self.wall.has_rule(&path) {
                            wall::meet(&self, &path, true);
                        }
                        let line = if is_in_safe_place(&path) { &safe } else { &open };
                        line.add(file.id, &path);
                    }
                }
            }
            // The journal was made anew, or the disk is gone.
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    fn written(&self, path: &Path, scanner: &Scanner) {
        if path.starts_with(&self.home) || self.options.read().unwrap().is_skipped(path) || sniff::is_elsewhere(path) || !sniff::is_worth_it(path, false) {
            return;
        }
        self.check(path, scanner);
    }

    fn hear_starts(self: Arc<Self>) {
        let (queue, jobs) = sync_channel::<Start>(1024);
        let guard = self.clone();
        std::thread::spawn(move || while let Ok(start) = jobs.recv() {
            guard.started(&start);
        });
        while !self.is_ending.load(Relaxed) {
            let _ = starts::listen(&mut |start| if self.options.read().unwrap().is("programs") { offer(&queue, start) });
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    fn started(&self, start: &Start) {
        let Some(path) = process::path(start.id).or_else(|| Some(crate::filters::usual(&start.file)).filter(|path| path.is_absolute())) else { return };
        let options = self.options();
        let is_new = !find(&path).is_some_and(|(_, mark)| self.known.get(&mark).is_some());
        let is_looked_at = is_new && !options.is_skipped(&path);
        // Windows itself must never wait for an answer that needs Windows.
        let _held = (is_looked_at && options.is("hold") && !is_in_safe_place(&path)).then(|| Held::new(start.id)).flatten();
        if is_looked_at {
            self.check(&path, &self.scanner);
        }
        wall::meet(self, &path, is_new);
    }

    /// Looks at a file unless that was done before, and does what the options say. Returns what was found.
    pub fn check(&self, path: &Path, scanner: &Scanner) -> Option<Verdict> {
        // From here on it only counts where the file really lies.
        let (path, mark) = find(path)?;
        let path = path.as_path();
        if let Some(is_odd) = self.known.get(&mark) {
            return Some(if is_odd { Verdict::Odd } else { Verdict::Fine });
        }
        let options = self.options();
        let answer = scanner.file(path);
        let verdict = judge(&answer, options.limit());
        match verdict {
            Verdict::Fine => self.known.add(mark, false),
            Verdict::Odd => {
                self.known.add(mark, true);
                self.act(path, &mark, &answer, options.get("odd"), false);
            }
            Verdict::Bad => {
                if self.is_allowed(path) {
                    self.known.add(mark, false);
                    return Some(Verdict::Fine);
                }
                self.act(path, &mark, &answer, options.get("act"), true);
            }
            Verdict::Closed => {}
        }
        Some(verdict)
    }

    /// Whether somebody has brought back this file, or the same one from somewhere else.
    fn is_allowed(&self, path: &Path) -> bool {
        let options = self.options.read().unwrap();
        options.list("allow").next().is_some() && File::open(path).ok().and_then(fingerprint).is_some_and(|print| options.list("allow").any(|allowed| allowed == print))
    }

    fn act(&self, path: &Path, mark: &Mark, answer: &Answer, how: &str, is_bad: bool) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let why = answer.reasons.first().map(|(_, text)| text.clone()).unwrap_or_default();
        // Whatever a rule says about them, the PC does not run without these.
        let (how, is_bad) = if is_of_windows(path, &answer.signer) { ("tell", false) } else { (how, is_bad) };
        let (kind, about) = (if is_bad { "bad" } else { "odd" }, path.to_string_lossy());
        if how == "quiet" {
            return;
        }
        let ended = if how == "tell" { 0 } else { process::end(path) };
        let title = match how {
            "away" => match put_away(&self.store, path, mark, &why) {
                Ok(()) => format!("{name} was put away"),
                Err(_) => format!("{name} is dangerous, but Windows does not let go of it"),
            },
            "stop" if ended > 0 => format!("{name} was stopped"),
            _ if is_bad => format!("{name} is dangerous"),
            _ => format!("{name} looks odd"),
        };
        self.events.add(kind, title, why, about);
    }
}

/// A process that just ended lets go of its file a moment later.
fn put_away(store: &Store, path: &Path, mark: &Mark, why: &str) -> std::io::Result<()> {
    let mut tries = 0;
    loop {
        match store.put(path, mark, why) {
            Ok(_) => return Ok(()),
            Err(problem) if tries == 10 => return Err(problem),
            Err(_) => tries += 1,
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

pub fn judge(answer: &Answer, limit: u32) -> Verdict {
    match answer.verdict {
        Verdict::Closed => Verdict::Closed,
        _ if answer.points >= limit => Verdict::Bad,
        _ if answer.points >= limit / 2 => Verdict::Odd,
        _ => Verdict::Fine,
    }
}

/// The fingerprint of a file, which stays the same wherever it lies.
pub fn fingerprint(mut content: impl Read) -> Option<String> {
    let (mut sum, mut print, mut room) = (BCRYPT_HASH_HANDLE::default(), [0u8; 32], vec![0; 1 << 20]);
    unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut sum, None, None, 0).ok().ok()?;
        let is_whole = loop {
            match content.read(&mut room) {
                Ok(0) => break BCryptFinishHash(sum, &mut print, 0).is_ok(),
                Ok(size) if BCryptHashData(sum, &room[..size], 0).is_ok() => {}
                _ => break false,
            }
        };
        let _ = BCryptDestroyHash(sum);
        is_whole.then(|| print.iter().map(|byte| format!("{byte:02x}")).collect())
    }
}

/// A part of Windows that Microsoft signed.
fn is_of_windows(path: &Path, signer: &str) -> bool {
    signer.starts_with("Microsoft") && is_below(path, "SystemRoot")
}

fn is_below(path: &Path, place: &str) -> bool {
    std::env::var_os(place).is_some_and(|place| path.to_string_lossy().to_lowercase().starts_with(&format!("{}\\", place.to_string_lossy().to_lowercase())))
}

/// Where only administrators can put something.
fn is_in_safe_place(path: &Path) -> bool {
    ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().any(|place| is_below(path, place))
}

/// When far more happens than anybody can look at, programs that start are still looked at.
fn offer<T>(queue: &SyncSender<T>, job: T) {
    if let Err(TrySendError::Disconnected(_)) = queue.try_send(job) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_itself_is_never_touched() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(is_of_windows(&windows.join(r"System32\svchost.exe"), "Microsoft Windows Publisher"));
        assert!(!is_of_windows(&windows.join(r"System32\evil.exe"), "") && !is_of_windows(Path::new(r"C:\Users\a\svchost.exe"), "Microsoft Windows"));
        assert!(!is_in_safe_place(Path::new(r"C:\Windowsill\a.exe")) && is_in_safe_place(&windows.join("a.exe")));
    }

    #[test]
    fn fingerprints_are_the_usual_ones() {
        assert_eq!(fingerprint(&b"abc"[..]).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
