//! Speaks with the guard: one line asks, some lines and an empty one answer. Fields are kept apart by tabs.

use std::fs::{File, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::io::{BufRead, BufReader, Error, Result, Write};
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE};
use windows::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_IMPERSONATION};
use windows::Win32::System::Pipes::{GetNamedPipeServerSessionId, WaitNamedPipeW};

pub const PIPE: &str = r"\\.\pipe\ksuite guard";

/// Another name in rehearsals, so that nobody meets the real guard.
pub fn pipe() -> String {
    std::env::var("KGUARD_PIPE").ok().filter(|_| cfg!(debug_assertions) || cfg!(feature = "rehearse")).unwrap_or(PIPE.into())
}

pub struct Line {
    pipe: BufReader<File>,
}

impl Line {
    /// Fails at once if there is no guard.
    pub fn open() -> Result<Self> {
        Self::open_as(SECURITY_IDENTIFICATION.0)
    }

    /// `rights` says whether the guard may only see who asks, or also do something in their name.
    fn open_as(rights: u32) -> Result<Self> {
        let (name, start) = (pipe(), Instant::now());
        loop {
            match OpenOptions::new().read(true).write(true).security_qos_flags(rights).open(&name) {
                Ok(file) if is_real(&file) => return Ok(Self { pipe: BufReader::new(file) }),
                Ok(_) => return Err(Error::other("Somebody else answers.")),
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32) && start.elapsed() < Duration::from_secs(3) => {
                    let _ = unsafe { WaitNamedPipeW(&HSTRING::from(name.as_str()), 500) };
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub fn ask(&mut self, words: &[&str]) -> Result<Vec<Vec<String>>> {
        self.send(words, &[])
    }

    fn send(&mut self, words: &[&str], content: &[u8]) -> Result<Vec<Vec<String>>> {
        let line = words.iter().map(|word| word.replace(['\t', '\r', '\n'], " ")).collect::<Vec<_>>().join("\t");
        self.pipe.get_mut().write_all(format!("{line}\n").as_bytes())?;
        self.pipe.get_mut().write_all(content)?;
        let mut answer = Vec::new();
        loop {
            let mut line = String::new();
            if self.pipe.read_line(&mut line)? == 0 {
                return Err(Error::other("The guard has stopped."));
            }
            match line.trim_end_matches(['\r', '\n']) {
                "" => return Ok(answer),
                line => answer.push(line.split('\t').map(str::to_string).collect()),
            }
        }
    }
}

pub fn ask(words: &[&str]) -> Result<Vec<Vec<String>>> {
    // For these the guard tries whether whoever asks may read the file.
    let needs_rights = ["look", "scan"].contains(&words[0]);
    Line::open_as(if needs_rights { SECURITY_IMPERSONATION.0 } else { SECURITY_IDENTIFICATION.0 })?.ask(words)
}

/// While there is no guard, any program could take its name. Only services run apart from everybody who signed in.
fn is_real(pipe: &File) -> bool {
    let mut session = 0;
    let is_known = unsafe { GetNamedPipeServerSessionId(HANDLE(pipe.as_raw_handle()), &mut session) }.is_ok();
    is_known && session == 0 || pipe_is_rehearsed()
}

fn pipe_is_rehearsed() -> bool {
    pipe() != PIPE
}

/// Whether a script must not run. Without a guard nobody says so.
pub fn is_bad(name: &str, content: &[u8]) -> bool {
    let answer = Line::open().and_then(|mut line| line.send(&["text", name, &content.len().to_string()], content));
    answer.is_ok_and(|answer| answer.first().is_some_and(|line| line[0] == "bad"))
}

pub fn is_there() -> bool {
    ask(&["state"]).is_ok()
}
