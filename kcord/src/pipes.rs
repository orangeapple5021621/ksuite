//! The two pipes between Kcord and Tangerine, which shows Discord's own app in Kcord's window: one for what the
//! page has to say, one for what Kcord wants of it. Kcord makes them, for this account alone, and Tangerine takes
//! the other ends.

use std::collections::hash_map::RandomState;
use std::fs::File;
use std::hash::{BuildHasher, Hasher};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::time::Duration;
use windows::core::{w, Error, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{LocalFree, ERROR_PIPE_CONNECTED, ERROR_PIPE_LISTENING, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{FILE_FLAGS_AND_ATTRIBUTES, FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, PIPE_ACCESS_OUTBOUND};
use windows::Win32::System::Pipes::*;

/// Only whoever made a pipe may take its other end.
const OWN: PCWSTR = w!("D:P(A;;GA;;;OW)");
const ROOM: u32 = 64 * 1024;
const LOOK: Duration = Duration::from_millis(25);

pub struct Pipes {
    name: String,
    words: File,
    orders: File,
}

/// Both ends are taken.
pub struct Met {
    pub words: File,
    pub orders: File,
    /// The process at the other ends.
    pub engine: u32,
}

impl Pipes {
    pub fn new() -> Result<Self> {
        let name = format!("kcord-{}-{:016x}", std::process::id(), RandomState::new().build_hasher().finish());
        // Windows only lets a pipe that could be written to wait for words later on, so the first one goes both ways.
        let (words, orders) = (make(&name, "words", PIPE_ACCESS_DUPLEX)?, make(&name, "orders", PIPE_ACCESS_OUTBOUND)?);
        Ok(Self { name, words, orders })
    }

    /// What Tangerine finds them by.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Waits until `engine` has taken both ends, for as long as `goes_on` says so.
    pub fn meet(self, engine: &Path, mut goes_on: impl FnMut() -> bool) -> Option<Met> {
        while !(is_taken(&self.words)? && is_taken(&self.orders)?) {
            if !goes_on() {
                return None;
            }
            std::thread::sleep(LOOK);
        }
        let [other, same] = [&self.words, &self.orders].map(|pipe| {
            let mut id = 0;
            unsafe { GetNamedPipeClientProcessId(handle(pipe), &mut id) }.map_or(0, |()| id)
        });
        let real = |path: &Path| path.canonicalize().ok();
        if other == 0 || other != same || real(Path::new(&kit::program::path_of(other))) != real(engine) {
            return None;
        }
        for pipe in [&self.words, &self.orders] {
            unsafe { SetNamedPipeHandleState(handle(pipe), Some(&(PIPE_READMODE_BYTE | PIPE_WAIT)), None, None) }.ok()?;
        }
        Some(Met { words: self.words, orders: self.orders, engine: other })
    }
}

fn handle(pipe: &File) -> HANDLE {
    HANDLE(pipe.as_raw_handle())
}

/// Nothing if the other end was taken and let go again.
fn is_taken(pipe: &File) -> Option<bool> {
    match unsafe { ConnectNamedPipe(handle(pipe), None) } {
        // A pipe that doesn't wait only says so when it is ready for somebody new.
        Ok(()) => Some(false),
        Err(problem) if problem.code() == ERROR_PIPE_LISTENING.to_hresult() => Some(false),
        Err(problem) if problem.code() == ERROR_PIPE_CONNECTED.to_hresult() => Some(true),
        Err(_) => None,
    }
}

fn make(name: &str, end: &str, way: FILE_FLAGS_AND_ATTRIBUTES) -> Result<File> {
    unsafe {
        let mut rules = PSECURITY_DESCRIPTOR::default();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(OWN, SDDL_REVISION_1, &mut rules, None)?;
        let access = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: rules.0, bInheritHandle: false.into() };
        let how = PIPE_TYPE_BYTE | PIPE_NOWAIT | PIPE_REJECT_REMOTE_CLIENTS;
        let pipe = CreateNamedPipeW(&HSTRING::from(format!(r"\\.\pipe\{name}.{end}")), way | FILE_FLAG_FIRST_PIPE_INSTANCE, how, 1, ROOM, ROOM, 0, Some(&access));
        let made = if pipe.is_invalid() { Err(Error::from_thread()) } else { Ok(File::from_raw_handle(pipe.0)) };
        LocalFree(Some(HLOCAL(rules.0)));
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::io::{BufRead, BufReader, Write};

    #[test]
    fn both_ends_meet_and_carry_words() {
        let pipes = Pipes::new().unwrap();
        let end = |end: &str| format!(r"\\.\pipe\{}.{end}", pipes.name());
        let (to, from) = (end("words"), end("orders"));
        let other = std::thread::spawn(move || {
            let mut to = OpenOptions::new().write(true).open(to).unwrap();
            let from = OpenOptions::new().read(true).open(from).unwrap();
            writeln!(to, "there").unwrap();
            BufReader::new(from).lines().next().unwrap().unwrap()
        });
        let mut met = pipes.meet(&std::env::current_exe().unwrap(), || true).unwrap();
        assert_eq!(met.engine, std::process::id());
        writeln!(met.orders, "wear red").unwrap();
        assert_eq!(BufReader::new(met.words).lines().next().unwrap().unwrap(), "there");
        assert_eq!(other.join().unwrap(), "wear red");
    }

    #[test]
    fn nobody_else_is_met() {
        let pipes = Pipes::new().unwrap();
        let end = |end: &str| format!(r"\\.\pipe\{}.{end}", pipes.name());
        let _taken = (OpenOptions::new().write(true).open(end("words")).unwrap(), OpenOptions::new().read(true).open(end("orders")).unwrap());
        assert!(pipes.meet(Path::new(r"C:\Windows\explorer.exe"), || true).is_none());
        let mut asked = 0;
        let alone = Pipes::new().unwrap().meet(&std::env::current_exe().unwrap(), || {
            asked += 1;
            asked < 3
        });
        assert!(alone.is_none() && asked == 3);
    }
}
