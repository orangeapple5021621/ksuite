//! What apt and dpkg say.

use super::offer::Offer;
use super::tool::{answer, asked, field, fields, Newer, Package, Trial};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

/// The processor that packages are for here. Others can be installed beside it, but have the same names.
fn processor() -> String {
    answer("dpkg", &["--print-architecture"]).map_or("amd64".into(), |name| name.trim().into())
}

pub fn all() -> Vec<Package> {
    let Ok(mut asked) = asked("apt-cache").arg("dumpavail").stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return Vec::new() };
    let all = asked.stdout.take().map(|out| packages(BufReader::with_capacity(1 << 18, out), &processor())).unwrap_or_default();
    let _ = asked.wait();
    all
}

fn packages(mut from: impl BufRead, processor: &str) -> Vec<Package> {
    let (mut all, mut one, mut is_ours, mut line) = (Vec::new(), Package::default(), true, Vec::new());
    loop {
        line.clear();
        let is_over = !from.read_until(b'\n', &mut line).is_ok_and(|read| read > 0);
        let value = |name: &str| line.strip_prefix(name.as_bytes()).map(|rest| String::from_utf8_lossy(rest).trim().to_string());
        if is_over || line == b"\n" {
            let whole = std::mem::take(&mut one);
            all.extend((is_ours && !whole.name.is_empty()).then_some(whole));
            is_ours = true;
            if is_over {
                return all;
            }
        } else if let Some(name) = value("Package: ") {
            one.name = name;
        } else if let Some(version) = value("Version: ") {
            one.version = version;
        } else if let Some(about) = value("Description: ").or_else(|| value("Description-en: ")) {
            one.about = about;
        } else if let Some(own) = value("Architecture: ") {
            is_ours = own == "all" || own == processor;
        }
    }
}

pub fn there() -> HashMap<String, String> {
    installed(&answer("dpkg-query", &["-W", "-f", "${Package}\t${Version}\t${db:Status-Abbrev}\t${Architecture}\n"]).unwrap_or_default(), &processor())
}

fn installed(said: &str, processor: &str) -> HashMap<String, String> {
    said.lines().filter_map(|line| {
        let [name, version, state, own] = line.split('\t').collect::<Vec<_>>()[..] else { return None };
        (state.starts_with("ii") || state.starts_with("hi")).then_some(()).filter(|()| own == "all" || own == processor)?;
        Some((name.to_string(), version.to_string()))
    }).collect()
}

/// What a row says that begins with `Inst`: a name, the version that is there, the one that comes, and who made it.
struct Step<'a> {
    name: &'a str,
    old: Option<&'a str>,
    new: &'a str,
    origin: &'a str,
}

fn steps(said: &str) -> Vec<Step<'_>> {
    said.lines().filter_map(|line| {
        let (head, rest) = line.strip_prefix("Inst ")?.split_once(" (")?;
        let (name, old) = head.split_once(" [").map_or((head, None), |(name, old)| (name, Some(old.trim_end_matches(']'))));
        let (new, rest) = rest.split_once(' ')?;
        // "Debian:13.8/stable [amd64])", and several of them if more than one has it.
        let origin = rest.split([',', '[']).next().unwrap_or_default().split('/').next().unwrap_or_default();
        Some(Step { name, old, new, origin: origin.trim() })
    }).collect()
}

/// Like the ones above, but held to what they say even if they give up.
fn simulated(words: &[&str]) -> Result<String, String> {
    answer("apt-get", &[&["-s", "-q"], words].concat())
}

pub fn newer() -> Vec<Newer> {
    let said = simulated(&["dist-upgrade"]).unwrap_or_default();
    steps(&said).into_iter().filter_map(|step| Some(Newer { name: step.name.into(), old: step.old?.into(), new: step.new.into() })).collect()
}

pub fn owners(files: &[PathBuf]) -> Vec<(String, PathBuf)> {
    // It complains about files that belong to nobody, and still says the rest.
    asked("dpkg-query").arg("-S").args(files).output().map_or(Vec::new(), |said| owned(&String::from_utf8_lossy(&said.stdout)))
}

fn owned(said: &str) -> Vec<(String, PathBuf)> {
    let one = |line: &str| line.rsplit_once(": ").map(|(name, path)| (name.split([',', ':']).next().unwrap_or(name).to_string(), PathBuf::from(path)));
    said.lines().filter(|line| !line.starts_with("diversion ")).filter_map(one).collect()
}

pub fn with(name: &str) -> Result<Trial, String> {
    let said = simulated(&["install", "--", name])?;
    let steps = steps(&said);
    let is_it = |step: &&Step| step.name == name || name.contains('/') && Some(step.name) == steps.last().map(|last| last.name);
    let own = steps.iter().find(is_it);
    Ok(Trial {
        origin: own.map_or(String::new(), |step| step.origin.replace(':', " ")),
        needs: steps.iter().filter(|step| own.is_none_or(|own| own.name != step.name)).map(|step| step.name.to_string()).collect(),
    })
}

pub fn without(name: &str) -> Result<Vec<String>, String> {
    Ok(removed(&simulated(&["remove", "--", name])?, name))
}

fn removed(said: &str, name: &str) -> Vec<String> {
    said.lines().filter_map(|line| line.strip_prefix("Remv ")?.split(' ').next()).filter(|own| *own != name).map(String::from).collect()
}

pub fn about(name: &str) -> Offer {
    described(&answer("apt-cache", &["show", "--no-all-versions", "--", name]).unwrap_or_default())
}

pub fn about_file(file: &Path) -> Option<Offer> {
    let said = answer("dpkg-deb", &["-f", &file.to_string_lossy()]).ok()?;
    Some(described(&said)).filter(|offer| !offer.name.is_empty())
}

fn described(said: &str) -> Offer {
    // Packages from different places may have the same name; the first one is what would come.
    let all = fields(said.split("\n\n").next().unwrap_or_default());
    let maker = field(&all, &["Maintainer"]);
    let (name, words) = (field(&all, &["Package"]), field(&all, &["Description-en", "Description"]));
    let (short, long) = words.split_once('\n').unwrap_or((&words, ""));
    Offer {
        id: name.clone(),
        name,
        version: field(&all, &["Version"]),
        maker: maker.split('<').next().unwrap_or_default().trim().into(),
        about: if long.trim().is_empty() { short.into() } else { plain(long) },
        site: field(&all, &["Homepage"]),
        ..Offer::default()
    }
}

/// Rows were broken for screens with eighty letters. A lone point stands for an empty one, and what is further to the right
/// or begins with a sign stays in a row of its own.
fn plain(long: &str) -> String {
    let (mut text, mut goes_on) = (String::new(), false);
    for line in long.lines() {
        let line = line.strip_prefix(' ').unwrap_or(line);
        let own = line.trim();
        if own.is_empty() || own == "." {
            goes_on = false;
            continue;
        }
        let begins = !goes_on || line.starts_with([' ', '\t']) || ["* ", "- ", "+ "].iter().any(|sign| own.starts_with(sign));
        if !text.is_empty() {
            text.push(if begins { '\n' } else { ' ' });
        }
        text += own;
        goes_on = true;
    }
    text
}

/// How long ago the lists came.
pub fn age() -> Option<Duration> {
    let stamps = ["/var/lib/apt/periodic/update-success-stamp", "/var/lib/apt/lists", "/var/lib/apt/lists/partial"].iter().filter_map(|path| std::fs::metadata(path).ok()?.modified().ok());
    SystemTime::now().duration_since(stamps.max()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packages_are_read() {
        let said = "Package: gitg\nVersion: 44-2\nArchitecture: amd64\nDepends: a\nDescription: git repository viewer\nTag: x,\n y\n\nPackage: gitg\nVersion: 44-1\nArchitecture: i386\n\nPackage: b\nVersion: 1:2\nArchitecture: all\nDescription: über\n";
        let one = |name: &str, version: &str, about: &str| Package { name: name.into(), version: version.into(), about: about.into() };
        assert_eq!(packages(said.as_bytes(), "amd64"), [one("gitg", "44-2", "git repository viewer"), one("b", "1:2", "über")]);
        let there = installed("a\t1\tii \tamd64\nb\t2\trc \tamd64\nc\t3\tii \ti386\nd\t4\thi \tall\n", "amd64");
        assert_eq!((there.len(), there["a"].as_str(), there["d"].as_str()), (2, "1", "4"));
    }

    #[test]
    fn a_trial_says_what_would_happen() {
        let said = "Calculating upgrade...\nInst libc6 [2.41-1] (2.41-2 Debian:13.8/stable, Debian-Security:13/stable-security [amd64]) []\nInst new-one (1.0 Debian:13.8/stable [all])\nConf libc6 (2.41-2 Debian:13.8/stable [amd64])\n";
        let steps = steps(said);
        assert_eq!(steps.iter().map(|step| (step.name, step.old, step.new, step.origin)).collect::<Vec<_>>(), [("libc6", Some("2.41-1"), "2.41-2", "Debian:13.8"), ("new-one", None, "1.0", "Debian:13.8")]);
        assert_eq!(removed("Remv kwrite [4:25.04.3-2]\nRemv kate [4:25]\n", "kate"), ["kwrite"]);
        assert_eq!(owned("diversion by a from: /x\nkate: /usr/a.desktop\nb:amd64, c: /usr/b: c.desktop\nlibx:amd64: /usr/c\n"), [("kate".to_string(), "/usr/a.desktop".into()), ("b".into(), "c.desktop".into()), ("libx".into(), "/usr/c".into())]);
    }

    #[test]
    fn long_words_are_put_together() {
        let offer = described("Package: gitg\nVersion: 44-2\nMaintainer: Some People <a@b.c>\nHomepage: https://x.y\nDescription-en: git repository viewer\n gitg is a viewer\n for git.\n .\n It can:\n  * look\n  * show\n\nPackage: other\n");
        assert_eq!((offer.name.as_str(), offer.maker.as_str(), offer.site.as_str()), ("gitg", "Some People", "https://x.y"));
        assert_eq!(offer.about, "gitg is a viewer for git.\nIt can:\n* look\n* show");
    }
}
