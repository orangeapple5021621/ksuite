//! Fetching files from the internet with one of the two programs for it, of which every Linux has at least one.
//! The system keeps them and the list of who may be trusted up to date.

use std::io::Read;
use std::process::{Child, Command, Stdio};

pub type Result<T> = std::result::Result<T, String>;

/// Starts it, with what it fetches on its output.
fn ask(address: &str) -> Result<Child> {
    if !address.starts_with("https://") {
        return Err("Only addresses with https are fetched".into());
    }
    let curl = ["--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https", "--max-time", "60", "--"];
    let wget = ["--quiet", "--output-document=-", "--https-only", "--timeout=30", "--tries=2", "--"];
    let start = |program: &str, words: &[&str]| Command::new(program).args(words).arg(address).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    start("curl", &curl).or_else(|_| start("wget", &wget)).map_err(|_| "Neither curl nor wget is installed".into())
}

/// The whole file, unless it is larger than `most`. None if it is not there.
pub fn whole(address: &str, most: usize) -> Result<Option<Vec<u8>>> {
    let mut asked = ask(address)?;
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
