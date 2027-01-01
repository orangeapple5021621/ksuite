//! Fetches the collection of known malware that YARA Forge puts together every week.

use crate::guard::{edition, Guard};
use kit::fetch;
use std::fs;
use std::io::{Error, Result};
use std::path::PathBuf;

const NEWS: &str = "https://api.github.com/repos/YARAHQ/yara-forge/releases/latest";
const FILE: &str = "https://github.com/YARAHQ/yara-forge/releases/download";
const MOST: usize = 40 << 20;

/// Where the user can put rules of their own.
pub fn own(guard: &Guard) -> PathBuf {
    guard.home.join("Own rules")
}

fn tag(news: &str) -> Option<String> {
    let rest = &news[news.find("\"tag_name\"")? + 10..];
    let tag: String = rest.trim_start_matches([' ', ':']).strip_prefix('"')?.chars().take_while(|letter| *letter != '"').collect();
    tag.chars().all(|letter| letter.is_ascii_alphanumeric() || "-._".contains(letter)).then_some(tag)
}

/// True if there were new ones.
pub fn fetch(guard: &Guard) -> Result<bool> {
    let newest = fetch::text(NEWS)?.as_deref().and_then(tag).ok_or(Error::other("The collection cannot be reached right now."))?;
    if edition(&guard.home) == newest {
        return Ok(false);
    }
    let bytes = fetch::whole(&format!("{FILE}/{newest}/yara-forge-rules-core.zip"), MOST)?.filter(|bytes| bytes.starts_with(b"PK")).ok_or(Error::other("The collection was not complete."))?;
    fs::write(guard.home.join("fetched.zip"), bytes)?;
    build(guard)?;
    fs::write(guard.home.join("rules.txt"), &newest)?;
    Ok(true)
}

/// Makes the form that is read quickly, from what was fetched and what the user wrote.
pub fn build(guard: &Guard) -> Result<()> {
    let files = fs::read_dir(own(guard)).into_iter().flatten().flatten().map(|entry| entry.path());
    let own = files.filter(|path| path.extension().is_some_and(|ending| ["yar", "yara"].iter().any(|known| ending.eq_ignore_ascii_case(known))));
    let sources: Vec<PathBuf> = std::iter::once(guard.home.join("fetched.zip")).filter(|path| path.exists()).chain(own).collect();
    let (rules, fresh) = (guard.home.join("fetched.rules"), guard.home.join("fetched.new"));
    if sources.is_empty() {
        let _ = fs::remove_file(&rules);
    } else {
        fs::write(&fresh, guard.patient.pack(&sources)?)?;
        fs::rename(&fresh, &rules)?;
    }
    guard.scanner.forget();
    guard.patient.forget();
    // What was fine under the old rules may not be under the new ones.
    guard.known.forget();
    guard.scripts.forget();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_edition_is_found() {
        assert_eq!(tag(r#"{"url":"x","tag_name": "20261227","name":"y"}"#).as_deref(), Some("20261227"));
        assert_eq!(tag(r#"{"tag_name":"../x"}"#), None);
        assert_eq!(tag("{}"), None);
    }
}
