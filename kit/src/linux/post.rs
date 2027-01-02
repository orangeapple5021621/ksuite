//! How programs of the suite reach each other: each has a letter box in the folder that the system keeps for running
//! programs, named after its number.

use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const NEWS: &[u8] = b"news";
const PATIENCE: Duration = Duration::from_secs(5);

pub enum Letter {
    /// The settings were changed.
    News,
    /// Text for the window that shows this sign, and the leave to come to the front.
    Text { sign: String, pass: String, text: String },
}

pub struct Post {
    line: UnixDatagram,
}

/// Is gone after a restart, and nobody else can look into it.
pub(crate) fn folder() -> PathBuf {
    let run = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| crate::settings::folder().join("run"));
    let folder = run.join("ksuite");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

fn own() -> PathBuf {
    folder().join(std::process::id().to_string())
}

/// The name of a file that stands for a sign.
fn sign_file(sign: &str) -> PathBuf {
    folder().join(sign.replace(['/', ' '], "-") + ".sign")
}

impl Post {
    pub fn open() -> Option<Self> {
        let _ = std::fs::remove_file(own());
        let line = UnixDatagram::bind(own()).ok()?;
        line.set_nonblocking(true).ok()?;
        Some(Self { line })
    }

    pub fn fd(&self) -> BorrowedFd<'_> {
        self.line.as_fd()
    }

    pub fn take(&self) -> Option<Letter> {
        let mut letter = vec![0; 1 << 16];
        let long = self.line.recv(&mut letter).ok()?;
        letter.truncate(long);
        if letter == NEWS {
            return Some(Letter::News);
        }
        let text = String::from_utf8(letter).ok()?;
        let mut parts = text.splitn(3, '\0').map(String::from);
        Some(Letter::Text { sign: parts.next()?, pass: parts.next()?, text: parts.next()? })
    }
}

impl Drop for Post {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(own());
    }
}

fn send(to: &PathBuf, what: &[u8]) -> bool {
    let sent = UnixDatagram::unbound().and_then(|line| {
        line.set_write_timeout(Some(PATIENCE))?;
        line.send_to(what, to)
    });
    // A program that was ended by force leaves its box behind.
    if sent.as_ref().is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused) {
        let _ = std::fs::remove_file(to);
    }
    sent.is_ok()
}

/// Tells every open program, this one included, that the settings were changed.
pub fn announce() {
    let boxes = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|file| file.path());
    for one in boxes.filter(|path| path.extension().is_none()) {
        send(&one, NEWS);
    }
}

/// Lets others find this program by `sign`.
pub fn show(sign: &str) {
    let _ = std::fs::write(sign_file(sign), std::process::id().to_string());
}

/// Takes a sign down again, if it is still this program's.
pub fn hide(sign: &str) {
    if std::fs::read_to_string(sign_file(sign)).is_ok_and(|number| number == std::process::id().to_string()) {
        let _ = std::fs::remove_file(sign_file(sign));
    }
}

/// Gives text to the program that shows `sign`. False if there is none.
pub fn give(sign: &str, text: &str) -> bool {
    let Ok(number) = std::fs::read_to_string(sign_file(sign)) else { return false };
    let pass = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|name| std::env::var(name).ok()).unwrap_or_default();
    number != std::process::id().to_string() && send(&folder().join(number), format!("{sign}\0{pass}\0{text}").as_bytes())
}

/// Gives text to the program that shows `sign` already, or is about to. False if this one is the first.
pub fn hand_over(sign: &str, text: &str) -> bool {
    use rustix::fs::{flock, FlockOperation};
    let Ok(first) = std::fs::File::create(sign_file(sign).with_extension("first")) else { return give(sign, text) };
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        if flock(&first, FlockOperation::NonBlockingLockExclusive).is_ok() {
            // Kept until this program ends, whatever way that happens.
            std::mem::forget(first);
            return false;
        }
        if give(sign, text) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}
