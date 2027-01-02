//! Fetching files from the internet with one of the two programs for it, of which every Linux has at least one.
//! The system keeps them and the list of who may be trusted up to date.

use std::fs::File;
use std::io::{ErrorKind, Read, Seek, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};

pub type Result<T> = std::result::Result<T, String>;

const QUICK: [&str; 2] = ["--max-time", "60"];
/// For what may take long: only standing still is too slow.
const LARGE: [&str; 4] = ["--speed-limit", "100", "--speed-time", "60"];

/// Starts it, with what it fetches on its output.
fn ask(address: &str, patience: &[&str]) -> Result<Child> {
    if !address.starts_with("https://") {
        return Err("Only addresses with https are fetched".into());
    }
    let curl = [&["--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https"], patience, &["--"]].concat();
    let wget = ["--quiet", "--output-document=-", "--https-only", "--timeout=30", "--tries=2", "--"];
    let start = |program: &str, words: &[&str]| Command::new(program).args(words).arg(address).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    start("curl", &curl).or_else(|_| start("wget", &wget)).map_err(|_| "Neither curl nor wget is installed".into())
}

/// The whole file, unless it is larger than `most`. None if it is not there.
pub fn whole(address: &str, most: usize) -> Result<Option<Vec<u8>>> {
    let mut asked = ask(address, &QUICK)?;
    let mut all = Vec::new();
    let read = asked.stdout.take().map(|out| out.take(most as u64 + 1).read_to_end(&mut all));
    if all.len() > most {
        let _ = asked.kill();
        let _ = asked.wait();
        return Err("The answer is too long".into());
    }
    let ended = asked.wait().map_err(|error| error.to_string())?;
    match (read, ended.success()) {
        (Some(Ok(_)), true) => Ok(Some(all)),
        // What curl and wget say when the server has no such file.
        (_, false) if matches!(ended.code(), Some(22 | 8)) => Ok(None),
        _ => Err("There is no connection".into()),
    }
}

pub fn text(address: &str) -> Result<Option<String>> {
    Ok(whole(address, 1 << 20)?.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
}

/// Puts a file of this size where `to` says, and tells how much of it is there.
pub fn file(address: &str, to: &Path, size: u64, tell: impl Fn(u64)) -> Result<()> {
    let mut asked = ask(address, &LARGE)?;
    let mut load = || -> std::io::Result<u64> {
        let (mut from, mut file, mut part, mut there) = (asked.stdout.take().ok_or(ErrorKind::BrokenPipe)?, File::create(to)?, vec![0; 1 << 18], 0);
        while there <= size {
            match from.read(&mut part)? {
                0 => break,
                read => file.write_all(&part[..read])?,
            }
            there = file.stream_position()?;
            tell(there);
        }
        Ok(there)
    };
    let there = load();
    if there.as_ref().is_ok_and(|there| *there > size) || there.is_err() {
        let _ = asked.kill();
    }
    let ended = asked.wait().is_ok_and(|how| how.success());
    match there {
        Err(error) => Err(format!("It could not be written: {error}")),
        Ok(there) if ended && there == size => Ok(()),
        Ok(_) => Err("It did not arrive whole. Is there a connection?".into()),
    }
}
