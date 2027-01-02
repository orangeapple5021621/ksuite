//! Installs, renews and removes by means of the system's own tools.

use super::catalogue::{is_flatpak, Catalogue, Entry, From};
use super::there::{Kind, There};
use super::tool::{asked, complaint};
use super::{flatpak, root};
use crate::jobs::{State, Tell};
use kit::{apps, Win};
use rustix::process::{kill_process, Pid, Signal};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::Duration;

pub fn install(_: &Catalogue, one: &Entry, old: Option<&There>, tell: Tell) -> State {
    let state = match &one.from {
        From::Tool => follow(as_root(root::WORD, &["get", &one.id]), State::Asking, tell),
        From::Flatpak(home) => follow(if let Some(There { kind: Kind::Flatpak(home), .. }) = old { flatpak::renew(&one.id, home) } else { flatpak::get(&one.id, home) }, State::Loading(0, None), tell),
        From::File if is_flatpak(&one.id) => follow(flatpak::of_file(&one.id), State::Loading(0, None), tell),
        From::File => follow(as_root(root::WORD, &["file", &one.id]), State::Asking, tell),
        From::Whole => follow(as_root(root::WORD, &["renew"]), State::Asking, tell),
        From::Flathub => follow(as_root(root::WORD, &["flathub"]), State::Asking, tell),
    };
    if state == State::Done(false) { State::Done(needs_restart()) } else { state }
}

pub fn remove(old: &There) -> Result<(), String> {
    let command = match &old.kind {
        Kind::Package => as_root(root::WORD, &["remove", &old.package]),
        Kind::Flatpak(home) => flatpak::remove(&old.package, home),
        Kind::Whole => return Err("The system cannot be removed".into()),
    };
    done(follow(command, State::Removing, &|_| true))
}

/// Brings the newest lists of the system.
pub fn look() -> Result<(), String> {
    done(follow(as_root(root::LOOK, &[]), State::Asking, &|_| true))
}

fn done(state: State) -> Result<(), String> {
    match state {
        State::Failed(why) => Err(why),
        State::Stopped => Err("It was not allowed".into()),
        _ => Ok(()),
    }
}

/// Starts this program once more with the rights of the whole computer. The desktop asks for the password.
fn as_root(word: &str, words: &[&str]) -> Command {
    let mut command = asked("pkexec");
    command.arg(std::env::current_exe().unwrap_or_default()).arg(word).args(words);
    command
}

/// What can be told from the lines that the tools write.
struct Ear {
    state: State,
    size: Option<u64>,
    /// How many files come, and how many of them have begun.
    files: (u64, u64),
    said: String,
}

/// `12.3 MB`, `1,234 kB` or `12.34 MiB`.
fn bytes(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let count: f64 = words.next()?.replace(',', "").parse().ok()?;
    let unit = match words.next()?.trim_end_matches('.') {
        "B" => 1.0,
        "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some((count * unit) as u64)
}

impl Ear {
    fn new(state: State) -> Self {
        Self { state, size: None, files: (0, 0), said: String::new() }
    }

    fn hear(&mut self, line: &str) {
        let line = line.trim();
        let is_removing = self.state == State::Removing;
        if let Some(step) = line.strip_prefix(root::STEP) {
            self.state = if is_removing { State::Removing } else if step == root::LOADS { State::Loading(0, None) } else { State::Installing };
            return;
        }
        // Every step tells for itself what went wrong.
        self.said.push_str(line);
        self.said.push('\n');
        if let Some(rest) = line.strip_prefix("Need to get ") {
            self.size = bytes(rest.split(" of ").next().unwrap_or_default().split('/').next().unwrap_or_default());
        } else if let Some(rest) = line.strip_prefix("Total Download Size:") {
            self.size = bytes(rest);
        } else if let Some((count, _)) = line.strip_prefix("Packages (").and_then(|rest| rest.split_once(')')) {
            self.files.1 = count.parse().unwrap_or(0);
        }
        let State::Loading(before, _) = self.state else { return };
        let there = if let Some(share) = line.strip_prefix("dlstatus:").and_then(|rest| rest.split(':').nth(1)?.parse::<f64>().ok()) {
            self.size.map(|size| (size as f64 * share.clamp(0.0, 100.0) / 100.0) as u64)
        } else if line.ends_with(" downloading...") && self.files.1 > 0 {
            self.files.0 += 1;
            self.size.map(|size| size * (self.files.0 - 1).min(self.files.1) / self.files.1)
        } else {
            None
        };
        // It counts backwards now and then, as it learns how much there is.
        self.state = State::Loading(before.max(there.unwrap_or(0)), self.size.filter(|size| *size > 0));
    }
}

fn follow(mut command: Command, state: State, tell: Tell) -> State {
    let mut ear = Ear::new(state);
    if !tell(ear.state.clone()) {
        return State::Stopped;
    }
    let Ok((said, says)) = std::io::pipe() else { return State::Failed("Too much is open on this PC".into()) };
    let Ok(more) = says.try_clone() else { return State::Failed("Too much is open on this PC".into()) };
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = match command.stdin(Stdio::piped()).stdout(says).stderr(more).spawn() {
        Ok(child) => child,
        Err(_) => return State::Failed(format!("{program} is not on this PC, and it cannot be done without that")),
    };
    // Its ends of the pipe have to be gone here, or it would never be over.
    drop(command);
    let (send, lines) = channel();
    std::thread::spawn(move || {
        let _ = BufReader::new(said).split(b'\n').map_while(Result::ok).try_for_each(|line| send.send(String::from_utf8_lossy(&line).into_owned()));
    });
    let mut is_stopped = false;
    loop {
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => ear.hear(&line),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        if !tell(ear.state.clone()) && !is_stopped {
            // The part with all rights hears that its other end is gone; only that can stop it.
            is_stopped = true;
            drop(child.stdin.take());
            let _ = kill_process(Pid::from_child(&child), Signal::TERM);
        }
    }
    let answer = child.wait().ok().and_then(|how| how.code());
    match answer {
        Some(0) => State::Done(false),
        _ if is_stopped => State::Stopped,
        Some(126 | 127) if program == "pkexec" => {
            let is_unasked = ear.said.contains("No authentication agent") || ear.said.contains("No session for");
            if is_unasked { State::Failed(NOBODY_ASKS.into()) } else { State::Stopped }
        }
        _ => State::Failed(complaint(&ear.said).unwrap_or("It did not work, and nothing says why".into())),
    }
}

/// Whether what runs is no longer what is installed.
fn needs_restart() -> bool {
    let kernel = rustix::system::uname();
    let modules = Path::new("/usr/lib/modules").join(kernel.release().to_string_lossy().as_ref());
    Path::new("/run/reboot-required").exists() || Path::new("/usr/lib/modules").is_dir() && !modules.exists()
}

const NOBODY_ASKS: &str = "Nobody could be asked for the password. The desktop needs a program for that, such as hyprpolkitagent for Hyprland";

/// Opens a program that is installed, by its place in the menu.
pub fn open(win: Win, link: &Path) {
    if let Some(app) = apps::all().iter().find(|app| app.file == link) {
        let _ = app.start(&[], kit::window::pass(win, &app.id).as_deref());
    }
}

/// The programs in the menu, to see which one has been added.
pub fn links() -> Vec<PathBuf> {
    apps::forget();
    apps::all().iter().filter(|app| app.is_shown).map(|app| app.file.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(state: State, lines: &str) -> Vec<State> {
        let mut ear = Ear::new(state);
        let mut all: Vec<State> = lines.lines().map(|line| {
            ear.hear(line);
            ear.state.clone()
        }).collect();
        all.dedup();
        all
    }

    #[test]
    fn apt_is_understood() {
        let lines = "ksuite step: work\nksuite step: load\nReading package lists...\nNeed to get 2,000 kB/5,000 kB of archives.\ndlstatus:1:25.5:Retrieving\ndlstatus:1:10:Retrieving\ndlstatus:2:100:Retrieving\nksuite step: work\npmstatus:x:50:Unpacking\n";
        let load = |there| State::Loading(there, Some(2_000_000));
        assert_eq!(heard(State::Asking, lines), [State::Installing, State::Loading(0, None), load(0), load(510_000), load(2_000_000), State::Installing]);
        assert_eq!(heard(State::Removing, "ksuite step: work\nRemoving x\n"), [State::Removing]);
    }

    #[test]
    fn pacman_is_understood() {
        let lines = "ksuite step: load\nPackages (2) a-1  b-2\nTotal Download Size:   10.00 MiB\n a-1-x86_64 downloading...\n b-2-x86_64 downloading...\nksuite step: work\n";
        let load = |there: u64| State::Loading(there << 20, Some(10 << 20));
        assert_eq!(heard(State::Asking, lines), [State::Loading(0, None), load(0), load(5), State::Installing]);
    }

    #[test]
    fn sizes_are_read() {
        assert_eq!(["0 B", "1,234 kB", "1.5 MB", "2.00 MiB", "x", "1 parsec"].map(bytes), [Some(0), Some(1_234_000), Some(1_500_000), Some(2 << 20), None, None]);
    }

    #[test]
    fn what_goes_wrong_is_told() {
        let run = |words: &str| {
            let mut command = asked("sh");
            command.args(["-c", words]);
            follow(command, State::Loading(0, None), &|_| true)
        };
        assert_eq!((run("exit 0"), run("echo 'E: no such thing' >&2; exit 100")), (State::Done(false), State::Failed("No such thing".into())));
        assert_eq!(follow(asked("is-not-there"), State::Asking, &|_| true), State::Failed("is-not-there is not on this PC, and it cannot be done without that".into()));
        let mut long = asked("sleep");
        long.arg("60");
        let asked = std::cell::Cell::new(0);
        assert_eq!(follow(long, State::Loading(0, None), &|_| { asked.set(asked.get() + 1); asked.get() < 3 }), State::Stopped);
    }
}
