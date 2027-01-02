//! Archives that no library in Rust reads, with what is installed for them: 7-Zip, or the `bsdtar` that every Arch has.

use super::library::{damaged, each_in_tar, flow, here, Visit};
use crate::archive::{Item, Trouble};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStderr, Command, Stdio};
use std::sync::OnceLock;
use std::thread::JoinHandle;

#[derive(Clone, Copy, PartialEq)]
enum Helper {
    Seven,
    Tar,
}

const SEVENS: [&str; 3] = ["7z", "7zz", "7za"];
const TAR: &str = "bsdtar";

fn seven() -> Option<&'static str> {
    SEVENS.into_iter().find(|name| kit::apps::find(name).is_some())
}

/// Debian leaves out what 7-Zip needs to unpack RAR.
fn seven_knows_rar() -> bool {
    static KNOWS: OnceLock<bool> = OnceLock::new();
    *KNOWS.get_or_init(|| {
        let about = seven().and_then(|seven| Command::new(seven).arg("i").stdin(Stdio::null()).output().ok());
        about.is_some_and(|about| String::from_utf8_lossy(&about.stdout).split_once("Codecs:").is_some_and(|(_, codecs)| codecs.contains("Rar")))
    })
}

fn for_file(file: &Path) -> Option<Helper> {
    let is_disc = file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("iso"));
    if seven().is_some() && (is_disc || seven_knows_rar()) {
        return Some(Helper::Seven);
    }
    kit::apps::find(TAR).map(|_| Helper::Tar)
}

/// Whether something is there that reads this file.
pub fn reads(file: &Path) -> bool {
    for_file(file).is_some()
}

/// A program at work, and what it complains about.
struct Work {
    child: Child,
    complaints: JoinHandle<String>,
}

impl Work {
    fn start(program: &str, arguments: &[&str], file: &str, password: Option<&str>) -> Result<Self, Trouble> {
        let mut command = Command::new(program);
        // Names come out as they are only if the language has all letters.
        command.env("LC_ALL", "C.UTF-8").args(arguments).arg(file).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn()?;
        // Everybody can see what a program is started with, so a password goes another way.
        if let (Some(mut into), Some(password)) = (child.stdin.take(), password) {
            let _ = writeln!(into, "{password}");
        }
        let errors = child.stderr.take();
        let complaints = std::thread::spawn(move || errors.map(heard).unwrap_or_default());
        Ok(Self { child, complaints })
    }

    /// Waits for its end. `seems` is what went wrong already, and `is_enough` whether it may have left something out.
    fn end(mut self, seems: Result<(), Trouble>, is_enough: bool) -> Result<(), Trouble> {
        /// It has done what it could.
        const WARNED: i32 = 1;
        if seems.is_err() {
            let _ = self.child.kill();
        }
        let end = self.child.wait()?;
        let said = self.complaints.join().unwrap_or_default();
        match seems {
            Err(Trouble::Damaged(why)) => Err(trouble(&said).unwrap_or(Trouble::Damaged(why))),
            Ok(()) if !end.success() && !(is_enough && end.code() == Some(WARNED)) => Err(trouble(&said).unwrap_or_else(|| damaged("It cannot be read to its end."))),
            seems => seems,
        }
    }
}

fn heard(mut errors: ChildStderr) -> String {
    let mut all = Vec::new();
    let _ = errors.read_to_end(&mut all);
    String::from_utf8_lossy(&all).into_owned()
}

/// What the first complaint means.
fn trouble(said: &str) -> Option<Trouble> {
    let first = said.lines().map(|line| line.trim_start_matches("bsdtar: ").trim_start_matches("ERROR: ").trim()).find(|line| !line.is_empty())?;
    Some(if said.contains("Wrong password") { Trouble::Password } else { damaged(first) })
}

/// What is in an archive.
pub fn list(file: &Path) -> Result<Vec<Item>, Trouble> {
    let (program, arguments, read): (_, &[&str], fn(&str) -> Vec<Item>) = match for_file(file) {
        Some(Helper::Seven) => (seven().unwrap_or(SEVENS[0]), &["l", "-slt", "-ba", "--"], in_blocks),
        _ => (TAR, &["-tvf"], in_lines),
    };
    let mut work = Work::start(program, arguments, &file.to_string_lossy(), None)?;
    let mut said = Vec::new();
    let read_all = work.child.stdout.take().map_or(Ok(0), |mut out| out.read_to_end(&mut said));
    let items = read(&String::from_utf8_lossy(&said));
    work.end(read_all.map(drop).map_err(Trouble::from), !items.is_empty())?;
    Ok(items)
}

/// Goes through an archive like `library::each`.
pub fn each(file: &Path, password: Option<&str>, visit: &mut Visit) -> Result<(), Trouble> {
    let name = file.to_string_lossy();
    if for_file(file) == Some(Helper::Seven) {
        let items = list(file)?;
        let mut work = Work::start(seven().unwrap_or(SEVENS[0]), &["x", "-so", "--"], &name, password)?;
        let Some(mut out) = work.child.stdout.take() else { return Ok(()) };
        return match one_by_one(items, &mut out, visit) {
            Ok(true) => work.end(Ok(()), true),
            Ok(false) => work.stop(),
            Err(trouble) => work.end(Err(trouble), false),
        };
    }
    // It makes a tar of every archive that it knows.
    let mut work = Work::start(TAR, &["-cf", "-"], &format!("@{name}"), None)?;
    let Some(out) = work.child.stdout.take() else { return Ok(()) };
    let mut goes_on = true;
    let seems = each_in_tar(Box::new(out), &mut |item, flow| {
        goes_on = visit(item, flow)?;
        Ok(goes_on)
    });
    // A file that it cannot read comes as nothing but zeros, and only its complaint tells.
    if seems.is_ok() && !goes_on { work.stop() } else { work.end(seems, false) }
}

impl Work {
    /// Nobody needs the rest.
    fn stop(mut self) -> Result<(), Trouble> {
        let _ = self.child.kill();
        self.child.wait()?;
        Ok(())
    }
}

/// All files come in one stream, each as long as the list says. Returns false if the visitor has seen enough.
fn one_by_one(items: Vec<Item>, out: &mut dyn Read, visit: &mut Visit) -> Result<bool, Trouble> {
    for item in items {
        let size = item.size;
        let mut own = out.take(size);
        let goes_on = flow(&mut own, visit, item)?;
        if !goes_on {
            return Ok(false);
        }
        std::io::copy(&mut own, &mut std::io::sink())?;
        if own.limit() > 0 {
            return Err(damaged("It ends too early."));
        }
    }
    Ok(true)
}

/// Reads the list of 7-Zip: a line such as `Size = 12` for everything there is to know, and an empty one between two files.
fn in_blocks(said: &str) -> Vec<Item> {
    said.split("\n\n").filter_map(|block| {
        let value = |name: &str| block.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(" = "));
        let folder = value("Folder") == Some("+") || value("Attributes").is_some_and(|attributes| attributes.starts_with('D'));
        let size = value("Size").and_then(|size| size.parse().ok()).unwrap_or(0);
        Some(Item {
            name: value("Path")?.into(),
            folder,
            size: if folder { 0 } else { size },
            modified: value("Modified").and_then(moment).unwrap_or(0),
            locked: value("Encrypted") == Some("+"),
            ..Item::default()
        })
    }).collect()
}

/// A moment such as `2027-01-02 03:37:28.8118538`.
fn moment(text: &str) -> Option<u64> {
    let numbers: Vec<u16> = text.split(['-', ' ', ':', '.']).take(6).filter_map(|number| number.parse().ok()).collect();
    let [year, month, day, hour, minute, second] = numbers[..] else { return None };
    here(year, month as u8, day as u8, hour as u8, minute as u8, second as u8)
}

/// Reads the list of bsdtar, with lines such as `-rw-r--r--  0 0      0           6 Jan 01 22:19 in/a b.txt`.
fn in_lines(said: &str) -> Vec<Item> {
    let now = kit::hours::local(kit::clock::now());
    said.lines().filter_map(|line| {
        let mut rest = line;
        let mut next = || {
            let (word, after) = rest.trim_start_matches(' ').split_once(' ')?;
            rest = after;
            Some(word)
        };
        let (rights, [_, _, _, size, month, day, when]) = (next()?, [next()?, next()?, next()?, next()?, next()?, next()?, next()?]);
        let name = match rights.chars().next()? {
            'l' => rest.split_once(" -> ")?.0,
            'h' => rest.split_once(" link to ")?.0,
            _ => rest,
        };
        let folder = rights.starts_with('d');
        Some(Item { name: unescaped(name), folder, size: if folder { 0 } else { size.parse().ok()? }, modified: recent(month, day, when, (now.wYear, now.wMonth)).unwrap_or(0), ..Item::default() })
    }).collect()
}

/// A day with a year, or with a time if it was in the last half year.
fn recent(month: &str, day: &str, when: &str, (year, now): (u16, u16)) -> Option<u64> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let month = MONTHS.iter().position(|one| *one == month)? as u16 + 1;
    let day = day.parse().ok()?;
    match when.split_once(':') {
        Some((hour, minute)) => here(if month > now { year - 1 } else { year }, month as u8, day, hour.parse().ok()?, minute.parse().ok()?, 0),
        None => here(when.parse().ok()?, month as u8, day, 0, 0, 0),
    }
}

/// Signs that no terminal shows are written as `\303\274` or `\n`.
fn unescaped(name: &str) -> String {
    let (mut all, mut rest) = (Vec::with_capacity(name.len()), name.as_bytes());
    while let [first, after @ ..] = rest {
        rest = after;
        if *first != b'\\' {
            all.push(*first);
            continue;
        }
        if let Some(code) = after.get(..3).and_then(|code| u8::from_str_radix(std::str::from_utf8(code).ok()?, 8).ok()) {
            all.push(code);
            rest = &after[3..];
        } else if let [sign, after @ ..] = after {
            all.push(match sign {
                b'n' => b'\n',
                b't' => b'\t',
                b'r' => b'\r',
                other => *other,
            });
            rest = after;
        }
    }
    String::from_utf8_lossy(&all).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brief(items: Vec<Item>) -> Vec<(String, bool, u64, bool)> {
        items.into_iter().map(|item| (item.name, item.folder, item.size, item.locked)).collect()
    }

    #[test]
    fn lists_of_both_programs_are_read() {
        let blocks = "Path = in\nSize = 0\nAttributes = D drwxrwxr-x\nEncrypted = -\n\nPath = in/a = b.txt\nFolder = -\nSize = 6\nPacked Size = 300048\nModified = 2027-01-02 03:37:28.8118538\nEncrypted = +\n\n";
        assert_eq!(brief(in_blocks(blocks)), [("in".into(), true, 0, false), ("in/a = b.txt".into(), false, 6, true)]);
        assert_eq!(moment("2027-01-02 03:37:28.8118538"), here(2027, 1, 2, 3, 37, 28));
        let lines = "drwxrwxrwx  0 0      0           0 Jan 01 22:19 in/\n-rw-rw-rw-  0 0      0           6 Jan  1  2020 in/ a  b\\303\\274\\\\.txt\nlrwxrwxrwx  0 0      0           0 Jan 01 22:19 in/link -> a\nbsdtar: what\n";
        assert_eq!(brief(in_lines(lines)), [("in/".into(), true, 0, false), ("in/ a  bü\\.txt".into(), false, 6, false), ("in/link".into(), false, 0, false)]);
    }

    #[test]
    fn a_day_without_a_year_is_never_to_come() {
        assert_eq!(recent("Dec", "31", "22:19", (2027, 1)), here(2026, 12, 31, 22, 19, 0));
        assert_eq!(recent("Jan", "1", "22:19", (2027, 1)), here(2027, 1, 1, 22, 19, 0));
        assert_eq!(recent("Jan", "1", "2020", (2027, 1)), here(2020, 1, 1, 0, 0, 0));
    }
}
