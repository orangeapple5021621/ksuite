//! What pacman says.

use super::offer::Offer;
use super::tool::{answer, asked, field, fields, Newer, Package, Trial};
use crate::folder;
use kit::fetch;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Many times what the lists are today.
const MOST: usize = 64 << 20;

pub fn all() -> Vec<Package> {
    packages(&answer("pacman", &["-Ss"]).unwrap_or_default())
}

/// `extra/gitg 44-2 (group) [installed]`, and below it what that is.
fn packages(said: &str) -> Vec<Package> {
    let mut all: Vec<Package> = Vec::new();
    for line in said.lines() {
        if let Some(about) = line.strip_prefix("    ") {
            if let Some(last) = all.last_mut() {
                last.about = about.trim().into();
            }
        } else if let Some((name, rest)) = line.split_once('/').and_then(|(_, rest)| rest.split_once(' ')) {
            all.push(Package { name: name.into(), version: rest.split(' ').next().unwrap_or_default().into(), about: String::new() });
        }
    }
    all
}

pub fn there() -> HashMap<String, String> {
    answer("pacman", &["-Q"]).unwrap_or_default().lines().filter_map(|line| line.split_once(' ')).map(|(name, version)| (name.into(), version.into())).collect()
}

/// A second set of lists, for asking what is newer. Renewing pacman's own ones without renewing the system could break it:
/// what is installed next would be made for newer libraries.
fn lists() -> PathBuf {
    folder().join("pacman")
}

pub fn newer() -> Vec<Newer> {
    let own = lists();
    let place = own.to_string_lossy();
    let words: &[&str] = if own.join("sync").is_dir() { &["-Qu", "--dbpath", &place] } else { &["-Qu"] };
    // It also gives up where nothing is newer.
    outdated(&answer("pacman", words).unwrap_or_default())
}

/// Whether pacman's own lists are newer than what is installed.
pub fn is_between() -> bool {
    !outdated(&answer("pacman", &["-Qu"]).unwrap_or_default()).is_empty()
}

/// `firefox 129.0-1 -> 130.0-1`
fn outdated(said: &str) -> Vec<Newer> {
    said.lines().filter(|line| !line.ends_with("[ignored]")).filter_map(|line| {
        let (head, new) = line.split_once(" -> ")?;
        let (name, old) = head.split_once(' ')?;
        Some(Newer { name: name.into(), old: old.into(), new: new.trim().into() })
    }).collect()
}

/// Brings the newest lists for `newer`.
pub fn bring() -> Result<(), String> {
    let read = |words: &[&str]| answer("pacman-conf", words).unwrap_or_default();
    let sync = lists().join("sync");
    std::fs::create_dir_all(&sync).map_err(|error| error.to_string())?;
    let local = lists().join("local");
    let real = Path::new(read(&["DBPath"]).trim()).join("local");
    if std::fs::read_link(&local).ok().as_ref() != Some(&real) {
        let _ = std::fs::remove_file(&local);
        std::os::unix::fs::symlink(&real, &local).map_err(|error| error.to_string())?;
    }
    for name in read(&["--repo-list"]).lines().map(str::trim).filter(|name| !name.is_empty() && !name.contains('/')) {
        let servers = read(&[&format!("--repo={name}"), "Server"]);
        let mut problem = "None of its servers is reached by https".to_string();
        let found = servers.lines().filter(|server| server.starts_with("https://")).take(3).find_map(|server| match fetch::whole(&format!("{}/{name}.db", server.trim_end_matches('/')), MOST) {
            Ok(found) => found,
            Err(why) => {
                problem = why;
                None
            }
        });
        let bytes = found.ok_or_else(|| format!("{name}: {problem}"))?;
        std::fs::write(sync.join(format!("{name}.db")), bytes).map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// How long ago they came.
pub fn age() -> Option<Duration> {
    SystemTime::now().duration_since(std::fs::read_dir(lists().join("sync")).ok()?.flatten().filter_map(|file| file.metadata().ok()?.modified().ok()).min()?).ok()
}

pub fn owners(files: &[PathBuf]) -> Vec<(String, PathBuf)> {
    asked("pacman").arg("-Qo").args(files).output().map_or(Vec::new(), |said| owned(&String::from_utf8_lossy(&said.stdout)))
}

/// `/usr/share/applications/firefox.desktop is owned by firefox 130.0-1`
fn owned(said: &str) -> Vec<(String, PathBuf)> {
    said.lines().filter_map(|line| line.rsplit_once(" is owned by ")).map(|(path, name)| (name.split(' ').next().unwrap_or(name).to_string(), PathBuf::from(path))).collect()
}

pub fn with(name: &str) -> Result<Trial, String> {
    let way = if name.contains('/') { "-Up" } else { "-Sp" };
    Ok(tried(&answer("pacman", &[way, "--print-format", "%r %n", "--", name])?, name))
}

fn tried(said: &str, name: &str) -> Trial {
    let all: Vec<(&str, &str)> = said.lines().filter_map(|line| line.trim().split_once(' ')).collect();
    let is_it = |own: &str| own == name || name.contains('/') && all.last().is_some_and(|(_, last)| *last == own);
    Trial {
        origin: all.iter().find(|(_, own)| is_it(own)).map_or(String::new(), |(origin, _)| origin.to_string()),
        needs: all.iter().filter(|(_, own)| !is_it(own)).map(|(_, own)| own.to_string()).collect(),
    }
}

pub fn without(name: &str) -> Result<Vec<String>, String> {
    let said = answer("pacman", &["-Rsp", "--print-format", "%n", "--", name])?;
    Ok(said.lines().map(str::trim).filter(|own| !own.is_empty() && *own != name).map(String::from).collect())
}

pub fn about(name: &str) -> Offer {
    described(&answer("pacman", &["-Si", "--", name]).unwrap_or_default())
}

pub fn about_file(file: &Path) -> Option<Offer> {
    let said = answer("pacman", &["-Qip", "--", &file.to_string_lossy()]).ok()?;
    Some(described(&said)).filter(|offer| !offer.name.is_empty())
}

fn described(said: &str) -> Offer {
    let all = fields(said.trim_start().split("\n\n").next().unwrap_or_default());
    Offer {
        id: field(&all, &["Name"]),
        name: field(&all, &["Name"]),
        version: field(&all, &["Version"]),
        about: field(&all, &["Description"]),
        site: field(&all, &["URL"]),
        licence: field(&all, &["Licenses"]).split_whitespace().collect::<Vec<_>>().join(", "),
        ..Offer::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_are_read() {
        let said = "extra/firefox 130.0-1 [installed: 129.0-1]\n    Fast, Private & Safe Web Browser\nextra/gitg 44-2 (gnome) \n    GNOME GUI client to view git repositories\n";
        let all = packages(said);
        assert_eq!((all.len(), all[0].name.as_str(), all[0].version.as_str(), all[1].about.as_str()), (2, "firefox", "130.0-1", "GNOME GUI client to view git repositories"));
        assert_eq!(outdated("firefox 129.0-1 -> 130.0-1\nlinux 6.1-1 -> 6.2-1 [ignored]\n"), [Newer { name: "firefox".into(), old: "129.0-1".into(), new: "130.0-1".into() }]);
        assert_eq!(owned("/usr/share/applications/a b.desktop is owned by ab 1.0-1\n"), [("ab".to_string(), "/usr/share/applications/a b.desktop".into())]);
    }

    #[test]
    fn a_trial_says_what_would_come() {
        assert_eq!(tried("extra libgee\nextra gitg\n", "gitg"), Trial { origin: "extra".into(), needs: vec!["libgee".into()] });
        let offer = described("Repository      : extra\nName            : gitg\nVersion         : 44-2\nDescription     : GUI for git\nURL             : https://x.y\nLicenses        : GPL-2.0-or-later  MIT\nGroups          : None\n");
        assert_eq!((offer.name.as_str(), offer.version.as_str(), offer.site.as_str(), offer.licence.as_str()), ("gitg", "44-2", "https://x.y", "GPL-2.0-or-later, MIT"));
    }
}
