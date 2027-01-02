//! A program that believes it runs on a terminal of its own.

use rustix::process::{ioctl_tiocsctty, kill_process_group, setsid, Pid, Signal};
use rustix::pty::{grantpt, ioctl_tiocgptpeer, openpt, unlockpt, OpenptFlags};
use rustix::termios::{tcsetwinsize, Winsize};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::thread::Builder;

const STACK: usize = 128 << 10;

pub struct Pty {
    master: OwnedFd,
    pub id: u32,
    out: Sender<Vec<u8>>,
}

/// What a program is started with.
pub struct Start<'a> {
    pub command: &'a str,
    pub folder: Option<&'a str>,
    pub more: &'a [(&'a str, &'a str)],
    pub size: (u16, u16),
}

/// A problem in words.
pub fn why(problem: Error) -> String {
    let text = problem.to_string();
    text.split(" (os error").next().map_or(text.clone(), |text| text.trim_end_matches('.').to_string() + ".")
}

fn size_of((columns, rows): (u16, u16)) -> Winsize {
    Winsize { ws_row: rows, ws_col: columns, ws_xpixel: 0, ws_ypixel: 0 }
}

/// The words of a command, as a shell takes them apart.
pub fn words(command: &str) -> Vec<String> {
    let (mut all, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut rest = command.chars();
    while let Some(c) = rest.next() {
        match (quote, c) {
            (Some(mark), c) if c == mark => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None | Some('"'), '\\') => word.get_or_insert_default().extend(rest.next()),
            (None, c) if c.is_whitespace() => all.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    all.extend(word);
    all
}

impl Pty {
    /// Starts a program. `heard` gets everything it writes, on a thread of its own; `ended` its last word.
    pub fn new(start: &Start, mut heard: impl FnMut(&[u8]) + Send + 'static, ended: impl FnOnce(u32) + Send + 'static) -> Result<Self> {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let master = openpt(flags)?;
        grantpt(&master)?;
        unlockpt(&master)?;
        let theirs = ioctl_tiocgptpeer(&master, flags)?;
        tcsetwinsize(&master, size_of(start.size))?;

        let words = words(start.command);
        let (program, rest) = words.split_first().ok_or(ErrorKind::InvalidInput)?;
        let mut command = Command::new(program);
        command.args(rest).envs(start.more.iter().copied());
        // They belong to the window of this program, or to the terminal that it was started in.
        ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID", "COLUMNS", "LINES"].iter().for_each(|name| _ = command.env_remove(name));
        if let Some(folder) = start.folder {
            command.current_dir(folder);
        }
        let side = || theirs.try_clone().map(Stdio::from);
        command.stdin(side()?).stdout(side()?).stderr(side()?);
        // SAFETY: only calls to the system happen between the two programs, nothing that takes memory or a lock.
        unsafe {
            command.pre_exec(move || {
                setsid()?;
                ioctl_tiocsctty(&theirs)?;
                Ok(())
            });
        }
        let mut child = command.spawn().map_err(|problem| match problem.kind() {
            ErrorKind::NotFound => Error::new(ErrorKind::NotFound, format!("There is no program called {program}.")),
            _ => problem,
        })?;
        // Its copy of the other end would keep the terminal open after the program is gone.
        drop(command);

        let (out, writes) = channel::<Vec<u8>>();
        let mut to = File::from(master.try_clone()?);
        thread("kterm writes", move || {
            while let Ok(bytes) = writes.recv() {
                if to.write_all(&bytes).is_err() {
                    return;
                }
            }
        });
        let mut from = File::from(master.try_clone()?);
        thread("kterm reads", move || {
            let mut bytes = vec![0; 64 << 10];
            loop {
                match from.read(&mut bytes) {
                    Ok(count) if count > 0 => heard(&bytes[..count]),
                    Err(problem) if problem.kind() == ErrorKind::Interrupted => {}
                    _ => return,
                }
            }
        });
        let id = child.id();
        thread("kterm waits", move || {
            let code = child.wait().map_or(1, |end| end.code().unwrap_or_else(|| 128 + end.signal().unwrap_or_default()));
            ended(code as u32);
        });
        Ok(Self { master, id, out })
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let _ = self.out.send(bytes.into());
    }

    pub fn sender(&self) -> Sender<Vec<u8>> {
        self.out.clone()
    }

    pub fn resize(&self, size: (u16, u16)) {
        let _ = tcsetwinsize(self.master.as_fd(), size_of(size));
    }

    /// Where the shell is right now.
    pub fn folder(&self) -> Option<String> {
        Some(std::fs::read_link(format!("/proc/{}/cwd", self.id)).ok()?.to_str()?.to_string())
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // What a shell has started hears of its end from the shell.
        if let Some(id) = Pid::from_raw(self.id as i32) {
            let _ = kill_process_group(id, Signal::HUP);
        }
    }
}

fn thread(name: &str, job: impl FnOnce() + Send + 'static) {
    let _ = Builder::new().name(name.into()).stack_size(STACK).spawn(job);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_fall_into_words() {
        assert_eq!(words(r#"  a "b c"  'd "e' f\ g "" "h\"i" "#), ["a", "b c", "d \"e", "f g", "", "h\"i"]);
        assert!(words("   ").is_empty());
    }
}
