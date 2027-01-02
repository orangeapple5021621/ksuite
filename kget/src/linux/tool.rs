//! The tool that puts the system together: apt on Debian, Mint and Ubuntu, pacman on Arch and what comes from it.

use super::offer::Offer;
use super::{apt, pacman};
use kit::apps;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tool {
    Apt,
    Pacman,
}

/// Something that the tool can install.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    pub about: String,
}

/// A package that is older than it has to be.
#[derive(Clone, Debug, PartialEq)]
pub struct Newer {
    pub name: String,
    pub old: String,
    pub new: String,
}

/// What would happen if something was installed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trial {
    /// Who made the package.
    pub origin: String,
    /// What comes along.
    pub needs: Vec<String>,
}

impl Tool {
    pub fn here() -> Option<Self> {
        static HERE: OnceLock<Option<Tool>> = OnceLock::new();
        *HERE.get_or_init(|| {
            let has = |name: &str| apps::find(name).is_some();
            if has("apt-get") && has("dpkg-query") { Some(Self::Apt) } else { has("pacman").then_some(Self::Pacman) }
        })
    }

    /// Everything that there is.
    pub fn all(self) -> Vec<Package> {
        let mut all = match self {
            Self::Apt => apt::all(),
            Self::Pacman => pacman::all(),
        };
        all.iter_mut().for_each(|one| one.version = plain(&one.version));
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all.dedup_by(|a, b| a.name == b.name);
        all
    }

    /// The versions of what is installed, by name.
    pub fn there(self) -> HashMap<String, String> {
        let all = match self {
            Self::Apt => apt::there(),
            Self::Pacman => pacman::there(),
        };
        all.into_iter().map(|(name, version)| (name, plain(&version))).collect()
    }

    pub fn newer(self) -> Vec<Newer> {
        let all = match self {
            Self::Apt => apt::newer(),
            Self::Pacman => pacman::newer(),
        };
        all.into_iter().map(|one| Newer { old: plain(&one.old), new: plain(&one.new), ..one }).collect()
    }

    /// The packages that files came with, where they came with any.
    pub fn owners(self, files: &[PathBuf]) -> Vec<(String, PathBuf)> {
        match self {
            Self::Apt => apt::owners(files),
            Self::Pacman => pacman::owners(files),
        }
    }

    /// Tries out how it would be to install something, a package or a file with one.
    pub fn with(self, name: &str) -> Result<Trial, String> {
        match self {
            Self::Apt => apt::with(name),
            Self::Pacman => pacman::with(name),
        }
    }

    /// What would go together with a package.
    pub fn without(self, name: &str) -> Result<Vec<String>, String> {
        match self {
            Self::Apt => apt::without(name),
            Self::Pacman => pacman::without(name),
        }
    }

    pub fn about(self, name: &str) -> Offer {
        match self {
            Self::Apt => apt::about(name),
            Self::Pacman => pacman::about(name),
        }
    }

    /// What a file says that holds a package.
    pub fn about_file(self, file: &Path) -> Option<Offer> {
        match self {
            Self::Apt => apt::about_file(file),
            Self::Pacman => pacman::about_file(file),
        }
    }
}

/// Without the number in front that only tells the tool when the counting began anew.
fn plain(version: &str) -> String {
    version.split_once(':').map_or(version, |(_, rest)| rest).into()
}

/// Lets a program answer in English, whatever the desktop speaks.
pub fn asked(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env("LC_ALL", "C.UTF-8").stdin(Stdio::null());
    command
}

/// What a program says, and what it has to complain about if it gives up.
pub fn answer(program: &str, words: &[&str]) -> Result<String, String> {
    let said = asked(program).args(words).output().map_err(|error| error.to_string())?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    if said.status.success() { Ok(text(&said.stdout)) } else { Err(complaint(&text(&said.stderr)).unwrap_or_else(|| format!("{program} gave up"))) }
}

/// Of everything that a tool writes, what it did not like.
pub fn complaint(said: &str) -> Option<String> {
    let lines = || said.lines().map(str::trim);
    let marked = lines().filter_map(|line| ["E: ", "error: ", "Error: ", ":: "].iter().find_map(|mark| line.strip_prefix(mark)));
    let words: Vec<&str> = marked.filter(|line| !line.ends_with("...") && !line.ends_with("[Y/n]")).take(3).collect();
    let known = |words: &[&str]| words.iter().any(|word| said.contains(word));
    if known(&["Temporary failure resolving", "Could not resolve host", "Could not connect to", "Network is unreachable", "Could not resolve hostname"]) {
        return Some("There is no connection".into());
    }
    if known(&["Could not get lock", "unable to lock database", "Unable to acquire the dpkg"]) {
        return Some("Something else is being installed. Try again when that is done".into());
    }
    if known(&["No space left on device", "You don't have enough free space", "not enough free disk space"]) {
        return Some("There is not enough space left".into());
    }
    if known(&["404  Not Found", "The requested URL returned error: 404"]) {
        return Some("The list is too old, as what it names is gone. Look for updates and take them, then try again".into());
    }
    let mut whole = words.join(". ");
    whole.get_mut(..1)?.make_ascii_uppercase();
    Some(whole)
}

/// `Name: value` or `Name : value`, as both tools write what they know. Rows that begin with a space belong to what is
/// above them.
pub fn fields(text: &str) -> Vec<(&str, String)> {
    let mut all: Vec<(&str, String)> = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = all.last_mut() {
                value.push('\n');
                value.push_str(line);
            }
        } else if let Some((name, value)) = line.split_once(':') {
            all.push((name.trim_end(), value.trim().into()));
        }
    }
    all
}

pub fn field(all: &[(&str, String)], names: &[&str]) -> String {
    names.iter().find_map(|name| all.iter().find(|(own, _)| own == name)).map(|(_, value)| value.clone()).filter(|value| value != "None").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complaints_are_put_into_plain_words() {
        assert_eq!(complaint("Reading...\nE: Unable to locate package x\n").as_deref(), Some("Unable to locate package x"));
        assert_eq!(complaint("error: failed to prepare transaction (could not satisfy dependencies)\n:: removing a breaks dependency 'a' required by b\n").as_deref(), Some("Failed to prepare transaction (could not satisfy dependencies). removing a breaks dependency 'a' required by b"));
        assert_eq!(complaint("Err:1 http://x\n  Temporary failure resolving 'x'\nE: Failed to fetch").as_deref(), Some("There is no connection"));
        assert!(complaint("E: Could not get lock /var/lib/dpkg/lock").unwrap().starts_with("Something else"));
        assert_eq!(complaint("all is well\n:: Synchronizing package databases..."), None);
    }

    #[test]
    fn fields_may_go_on_below() {
        let all = fields("Package: a\nDescription-en: short\n long\n .\n more\nURL             : https://x/y\nLicenses        : None\n");
        assert_eq!(field(&all, &["Description", "Description-en"]), "short\n long\n .\n more");
        assert_eq!((field(&all, &["URL"]), field(&all, &["Licenses"])), ("https://x/y".into(), String::new()));
    }
}
