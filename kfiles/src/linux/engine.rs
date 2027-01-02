//! Copies, moves and deletes, and keeps account of what comes of it.

use crate::history::Step;
use crate::native::{bin, record};
use crate::plan::{self, Job};
use crate::progress::Progress;
use crate::work::{Done, How};
use rustix::fs::{AtFlags, FileType, Mode, Timespec, Timestamps, XattrFlags, CWD};
use rustix::io::Errno;
use std::cell::RefCell;
use std::fs::{self, File, Metadata, Permissions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// How the program is started by an administrator to do what the user may not.
pub const SWITCH: &str = "--as-administrator";
/// How much is copied before anybody asks how far it is.
const PIECE: usize = 4 << 20;
/// Where sticks and the like are, which people pull out.
const LOOSE: [&str; 3] = ["/run/media", "/media", "/mnt"];

/// What the system says when something does not work.
pub type Code = Errno;

fn code(error: &io::Error) -> Code {
    Errno::from_io_error(error).unwrap_or(Errno::IO)
}

/// How far everything is: what is done, and of how much.
#[derive(Default)]
struct Count {
    bytes: (u64, u64),
    files: (u64, u64),
    name: String,
}

pub struct Work {
    how: How,
    jobs: RefCell<Vec<Job>>,
    progress: Progress,
}

impl Work {
    pub fn new(_: HWND, how: How, title: &str) -> io::Result<Self> {
        Ok(Self { how, jobs: RefCell::default(), progress: Progress::start(title) })
    }

    /// What lies in the bin is a file like all others.
    pub fn with_bin(self) -> Self {
        self
    }

    pub fn add(&self, job: &Job) -> Result<(), Code> {
        job.from().symlink_metadata().map_err(|error| code(&error))?;
        self.jobs.borrow_mut().push(job.clone());
        Ok(())
    }

    /// What was done, also if the user stopped it half way.
    pub fn run(self) -> Done {
        let (jobs, progress) = (self.jobs.into_inner(), &self.progress);
        let mut tell = |count: &Count| {
            progress.name(&count.name);
            progress.set(count.bytes, count.files);
            progress.goes_on()
        };
        if self.how.as_administrator { ask_administrator(&jobs, self.how, &mut tell) } else { Hand::new(self.how, &mut tell).work(&jobs) }
    }
}

/// Nothing has to be prepared here.
pub fn prepared(job: impl FnOnce()) {
    job();
}

/// How many bytes and files this is with everything in it.
pub fn weigh(path: &Path, goes_on: &mut dyn FnMut() -> bool) -> (u64, u64) {
    let (mut left, mut bytes, mut files) = (vec![path.to_path_buf()], 0, 0);
    while let Some(next) = left.pop().filter(|_| goes_on()) {
        let Ok(about) = next.symlink_metadata() else { continue };
        files += 1;
        if about.is_dir() {
            left.extend(fs::read_dir(&next).into_iter().flatten().flatten().map(|child| child.path()));
        } else if about.is_file() {
            bytes += about.len();
        }
    }
    (bytes, files)
}

fn drive_of(path: &Path) -> Option<u64> {
    path.ancestors().find_map(|above| above.symlink_metadata().ok()).map(|about| about.dev())
}

struct Hand<'a> {
    how: How,
    done: Done,
    count: Count,
    /// Is told how far it is, and says whether it goes on.
    tell: &'a mut dyn FnMut(&Count) -> bool,
}

impl<'a> Hand<'a> {
    fn new(how: How, tell: &'a mut dyn FnMut(&Count) -> bool) -> Self {
        Self { how, done: Done { steps: Vec::new(), failed: Vec::new(), is_stopped: false, has_no_bin: false }, count: Count::default(), tell }
    }

    fn work(mut self, jobs: &[Job]) -> Done {
        for job in jobs {
            let (bytes, files) = match job {
                Job::Copy(from, _) => self.weigh(from),
                Job::Move(from, to) if drive_of(from) != drive_of(to) => self.weigh(from),
                Job::Delete(from) if !self.how.to_bin || bin::holds(from) => (0, self.weigh(from).1),
                _ => (0, 1),
            };
            self.count.bytes.1 += bytes;
            self.count.files.1 += files;
        }
        for job in jobs {
            if self.is_over() {
                break;
            }
            match job {
                Job::Delete(from) => _ = self.delete(from),
                Job::Copy(from, to) | Job::Move(from, to) => _ = self.bring(from, &self.place(from, to), matches!(job, Job::Move(..)), false),
            }
        }
        self.settle(jobs);
        self.done
    }

    fn weigh(&mut self, path: &Path) -> (u64, u64) {
        let mut goes_on = true;
        let weight = weigh(path, &mut || {
            goes_on &= (self.tell)(&self.count);
            goes_on
        });
        self.done.is_stopped |= !goes_on;
        weight
    }

    fn is_over(&self) -> bool {
        self.done.is_stopped || self.done.has_no_bin
    }

    /// Where something goes that must not meet another of its name.
    fn place(&self, from: &Path, to: &Path) -> PathBuf {
        if self.how.renames { plan::free(to, &to.extension().filter(|_| !from.is_dir()).unwrap_or_default().to_string_lossy(), &[]) } else { to.into() }
    }

    /// So much more is done. Returns whether it goes on.
    fn goes_on(&mut self, bytes: u64, files: u64) -> bool {
        self.count.bytes.0 += bytes;
        self.count.files.0 += files;
        self.done.is_stopped |= !(self.tell)(&self.count);
        !self.done.is_stopped
    }

    fn name(&mut self, path: &Path) {
        self.count.name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    }

    /// Brings something to another place. `is_told` says that a folder around it was noted down already. Returns
    /// whether all of it is there now.
    fn bring(&mut self, from: &Path, to: &Path, moves: bool, is_told: bool) -> bool {
        if self.is_over() {
            return false;
        }
        self.name(from);
        self.try_to_bring(from, to, moves, is_told).unwrap_or_else(|error| {
            let job = if moves { Job::Move(from.into(), to.into()) } else { Job::Copy(from.into(), to.into()) };
            self.done.failed.push((job, code(&error)));
            false
        })
    }

    fn try_to_bring(&mut self, from: &Path, to: &Path, moves: bool, is_told: bool) -> io::Result<bool> {
        let about = from.symlink_metadata()?;
        let merges = about.is_dir() && to.symlink_metadata().is_ok_and(|other| other.is_dir());
        if moves && !merges {
            match fs::rename(from, to) {
                Err(error) if code(&error) == Errno::XDEV => {}
                moved => {
                    moved?;
                    self.has_moved(from, to);
                    return Ok(self.goes_on(0, 1));
                }
            }
        }
        if !about.is_dir() {
            if !self.copy(from, to, &about)? {
                return Ok(false);
            }
            if moves {
                fs::remove_file(from)?;
                self.has_moved(from, to);
            } else if !is_told {
                self.done.steps.push(Step::Made(to.into()));
            }
            return Ok(self.goes_on(0, 1));
        }
        if !merges {
            fs::create_dir(to)?;
            give_to_owner(to);
            if !moves && !is_told {
                self.done.steps.push(Step::Made(to.into()));
            }
        }
        let mut is_whole = true;
        for child in fs::read_dir(from)? {
            let child = child?;
            is_whole &= self.bring(&child.path(), &to.join(child.file_name()), moves, is_told || !merges && !moves);
        }
        if !merges {
            make_like(from, to, &about);
        }
        if moves && is_whole {
            fs::remove_dir(from)?;
            if !merges {
                self.has_moved(from, to);
            }
        }
        Ok(self.goes_on(0, 1) && is_whole)
    }

    fn has_moved(&mut self, from: &Path, to: &Path) {
        // What leaves the bin needs its note no more.
        if let Some(note) = kit::bin::note_of(from).filter(|_| bin::holds(from)) {
            let _ = fs::remove_file(note);
        }
        self.done.steps.push(Step::moved(from.into(), to.into()));
    }

    /// Copies one file. What it replaces stays until the new one is complete. Returns false if it was stopped.
    fn copy(&mut self, from: &Path, to: &Path, about: &Metadata) -> io::Result<bool> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let is_there = to.symlink_metadata().is_ok();
        let place = if is_there { to.with_file_name(format!(".kfiles-{}-{}", std::process::id(), NUMBER.fetch_add(1, Relaxed))) } else { to.into() };
        let copied = self.copy_to(from, &place, about).and_then(|is_whole| {
            if is_whole && is_there {
                fs::rename(&place, to)?;
            }
            Ok(is_whole)
        });
        // Something that was not made here is not ours to remove.
        if !matches!(copied, Ok(true)) && !copied.as_ref().is_err_and(|error| code(error) == Errno::EXIST) {
            let _ = fs::remove_file(&place);
        }
        copied
    }

    fn copy_to(&mut self, from: &Path, to: &Path, about: &Metadata) -> io::Result<bool> {
        let kind = about.file_type();
        if kind.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
            give_to_owner(to);
            return Ok(true);
        }
        if kind.is_fifo() {
            rustix::fs::mknodat(CWD, to, FileType::Fifo, Mode::from_raw_mode(about.mode() & 0o777), 0)?;
            return Ok(true);
        }
        if !kind.is_file() {
            return Err(Errno::NOTSUP.into());
        }
        let source = File::open(from)?;
        let target = File::options().write(true).create_new(true).open(to)?;
        let is_whole = self.pour(&source, &target, about.len())?;
        drop(target);
        give_to_owner(to);
        make_like(from, to, about);
        Ok(is_whole)
    }

    fn pour(&mut self, mut from: &File, mut to: &File, size: u64) -> io::Result<bool> {
        // Some drives can let two files share what is in them until one is changed.
        if size > 0 && rustix::fs::ioctl_ficlone(to, from).is_ok() {
            return Ok(self.goes_on(size, 0));
        }
        let (mut by_system, mut piece) = (true, Vec::new());
        loop {
            let came = if by_system {
                let came = rustix::fs::copy_file_range(from, None, to, None, PIECE).unwrap_or(0);
                by_system = came > 0;
                if !by_system {
                    continue;
                }
                came
            } else {
                piece.resize(PIECE, 0);
                let came = from.read(&mut piece)?;
                to.write_all(&piece[..came])?;
                came
            };
            if came == 0 {
                return Ok(true);
            }
            if !self.goes_on(came as u64, 0) {
                return Ok(false);
            }
        }
    }

    /// Into the bin if that is wanted and there is one, and away for good otherwise.
    fn delete(&mut self, path: &Path) {
        self.name(path);
        if self.how.to_bin && !bin::holds(path) {
            match kit::bin::put(path) {
                Ok(gone) => {
                    self.done.steps.push(Step::Binned(path.into(), gone.file));
                    self.goes_on(0, 1);
                    return;
                }
                Err(error) if code(&error) == Errno::XDEV => {
                    if self.how.only_bin {
                        self.done.has_no_bin = true;
                        return;
                    }
                }
                Err(error) => return self.done.failed.push((Job::Delete(path.into()), code(&error))),
            }
        }
        if self.erase(path) {
            if let Some(note) = kit::bin::note_of(path).filter(|_| bin::holds(path)) {
                let _ = fs::remove_file(note);
            }
        }
    }

    /// Returns whether it is gone with everything in it.
    fn erase(&mut self, path: &Path) -> bool {
        if self.is_over() {
            return false;
        }
        self.name(path);
        let is_folder = path.symlink_metadata().is_ok_and(|about| about.is_dir());
        let mut is_empty = true;
        if is_folder {
            let inside: Vec<PathBuf> = fs::read_dir(path).into_iter().flatten().flatten().map(|child| child.path()).collect();
            inside.iter().for_each(|child| is_empty &= self.erase(child));
        }
        if !is_empty {
            return false;
        }
        match if is_folder { fs::remove_dir(path) } else { fs::remove_file(path) } {
            Ok(()) => self.goes_on(0, 1),
            Err(error) => {
                self.done.failed.push((Job::Delete(path.into()), code(&error)));
                false
            }
        }
    }

    /// The system keeps much of what is written in memory for a while. Sticks get all of it before this says that it is
    /// done, as they are often pulled out right after.
    fn settle(&mut self, jobs: &[Job]) {
        let mut done = Vec::new();
        for job in jobs {
            let (Job::Copy(_, to) | Job::Move(_, to)) = job else { continue };
            let Some(folder) = to.parent().filter(|folder| LOOSE.iter().any(|place| folder.starts_with(place))) else { continue };
            let drive = drive_of(folder);
            if !done.contains(&drive) {
                done.push(drive);
                let _ = File::open(folder).map(|folder| rustix::fs::syncfs(&folder));
            }
        }
    }
}

/// What an administrator makes for somebody belongs to whom the folder around it belongs to.
fn give_to_owner(path: &Path) {
    if let Some(about) = std::env::var_os("PKEXEC_UID").and_then(|_| path.parent()?.metadata().ok()) {
        let _ = std::os::unix::fs::lchown(path, Some(about.uid()), Some(about.gid()));
    }
}

/// Gives a copy the rights, the dates and the notes of what it is from. Not every drive can keep them.
fn make_like(from: &Path, to: &Path, about: &Metadata) {
    let mut names = [0; 4096];
    let long = rustix::fs::listxattr(from, &mut names).unwrap_or(0);
    for name in names[..long].split(|byte| *byte == 0).filter(|name| name.starts_with(b"user.")) {
        let mut value = vec![0; 64 << 10];
        if let Ok(long) = rustix::fs::getxattr(from, name, &mut value) {
            let _ = rustix::fs::setxattr(to, name, &value[..long], XattrFlags::empty());
        }
    }
    let _ = fs::set_permissions(to, Permissions::from_mode(about.mode() & 0o777));
    let moment = |seconds, rest| Timespec { tv_sec: seconds, tv_nsec: rest };
    let times = Timestamps { last_access: moment(about.atime(), about.atime_nsec()), last_modification: moment(about.mtime(), about.mtime_nsec()) };
    let _ = rustix::fs::utimensat(CWD, to, &times, AtFlags::empty());
}

pub fn is_forbidden(code: Code) -> bool {
    matches!(code, Errno::ACCESS | Errno::PERM)
}

/// Why it did not work.
pub fn reason(job: &Job, code: Code) -> String {
    match code {
        Errno::ACCESS | Errno::PERM => "This account is not allowed to do that.".into(),
        Errno::BUSY | Errno::TXTBSY => "A program is using it. Close that first.".into(),
        Errno::NOSPC | Errno::DQUOT => "There is not enough room left there.".into(),
        Errno::ROFS => "That drive is protected from changes.".into(),
        Errno::FBIG => "It is too large for the way that drive is formatted.".into(),
        Errno::NAMETOOLONG => "Its name is too long for that place.".into(),
        Errno::INVAL => "That name is not possible there.".into(),
        Errno::NOENT if job.from().symlink_metadata().is_ok() => "The folder it should go to is not there any more.".into(),
        Errno::NOENT => "It is not there any more.".into(),
        Errno::NOTSUP => "Only files, folders and links can be copied.".into(),
        Errno::NOTCONN | Errno::TIMEDOUT | Errno::HOSTDOWN | Errno::HOSTUNREACH | Errno::STALE => "The place cannot be reached.".into(),
        Errno::IO => "The drive does not read or write this.".into(),
        code => {
            let text = io::Error::from(code).to_string();
            format!("{}.", text.split(" (os error").next().unwrap_or_default())
        }
    }
}

fn written(job: &Job) -> String {
    let path = record::written;
    match job {
        Job::Copy(from, to) => format!("copy\t{}\t{}", path(from), path(to)),
        Job::Move(from, to) => format!("move\t{}\t{}", path(from), path(to)),
        Job::Delete(from) => format!("delete\t{}", path(from)),
    }
}

fn read_job(line: &str) -> Option<Job> {
    let mut parts = line.split('\t');
    let (word, mut path) = (parts.next()?, || parts.next().map(record::named));
    Some(match word {
        "copy" => Job::Copy(path()?, path()?),
        "move" => Job::Move(path()?, path()?),
        "delete" => Job::Delete(path()?),
        _ => return None,
    })
}

/// Starts this program once more, which the system lets do everything after asking for a password. It is given the jobs
/// and tells how far it is. Every time it waits for a word to go on, and it stops without one.
fn ask_administrator(jobs: &[Job], how: How, tell: &mut dyn FnMut(&Count) -> bool) -> Done {
    /// What `pkexec` says if somebody changed their mind.
    const DISMISSED: i32 = 126;
    let mut done = Done { steps: Vec::new(), failed: Vec::new(), is_stopped: false, has_no_bin: false };
    let fail = |done: Done| Done { failed: jobs.iter().map(|job| (job.clone(), Errno::ACCESS)).collect(), ..done };
    let Ok(own) = std::env::current_exe() else { return fail(done) };
    let Ok(mut other) = Command::new("pkexec").arg(own).arg(SWITCH).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn() else { return fail(done) };
    let (Some(mut words), Some(answers)) = (other.stdin.take(), other.stdout.take()) else { return fail(done) };
    let data = kit::bin::folders().first().and_then(|files| files.ancestors().nth(2)).map(record::written).unwrap_or_default();
    let list: String = jobs.iter().map(|job| written(job) + "\n").collect();
    let _ = words.write_all(format!("home\t{data}\nhow\t{}\t{}\t{}\n{list}go\n", how.to_bin, how.only_bin, how.renames).as_bytes());
    let mut words = Some(words);
    let mut has_begun = false;
    for line in BufReader::new(answers).lines().map_while(Result::ok) {
        has_begun = true;
        let Some((word, rest)) = line.split_once('\t') else { continue };
        match word {
            "at" => {
                let mut numbers = rest.splitn(5, '\t');
                let mut next = || numbers.next().and_then(|number| number.parse().ok()).unwrap_or(0);
                let (bytes, files) = ((next(), next()), (next(), next()));
                let name = numbers.next().unwrap_or_default().into();
                if tell(&Count { bytes, files, name }) {
                    let _ = words.as_mut().map(|words| words.write_all(b"on\n"));
                } else {
                    words = None;
                }
            }
            "failed" => done.failed.extend(rest.split_once('\t').and_then(|(number, job)| Some((read_job(job)?, Errno::from_raw_os_error(number.parse().ok()?))))),
            "end" => (done.is_stopped, done.has_no_bin) = (rest.contains("stopped"), rest.contains("no bin")),
            _ => done.steps.extend(Step::read(&line)),
        }
    }
    let end = other.wait().ok().and_then(|end| end.code());
    match has_begun {
        true => done,
        false if end == Some(DISMISSED) => Done { is_stopped: true, ..done },
        false => fail(done),
    }
}

/// The other side of that.
pub fn serve() {
    const OFTEN: Duration = Duration::from_millis(100);
    let (mut lines, mut how, mut jobs) = (io::stdin().lines().map_while(Result::ok), How::default(), Vec::new());
    for line in lines.by_ref().take_while(|line| line != "go") {
        match line.split_once('\t') {
            Some(("home", data)) => std::env::set_var("XDG_DATA_HOME", record::named(data)),
            Some(("how", marks)) => {
                let mut marks = marks.split('\t').map(|mark| mark == "true");
                let mut next = || marks.next().unwrap_or(false);
                how = How { to_bin: next(), only_bin: next(), renames: next(), as_administrator: false };
            }
            _ => jobs.extend(read_job(&line)),
        }
    }
    let mut said = Instant::now();
    println!("at\t0\t0\t0\t0\t");
    let mut tell = |count: &Count| {
        if said.elapsed() < OFTEN {
            return true;
        }
        said = Instant::now();
        println!("at\t{}\t{}\t{}\t{}\t{}", count.bytes.0, count.bytes.1, count.files.0, count.files.1, count.name.replace(['\n', '\t'], " "));
        lines.next().is_some()
    };
    let done = Hand::new(how, &mut tell).work(&jobs);
    done.steps.iter().for_each(|step| print!("{}", step.write()));
    done.failed.iter().for_each(|(job, code)| println!("failed\t{}\t{}", code.raw_os_error(), written(job)));
    println!("end\t{}{}", if done.is_stopped { "stopped " } else { "" }, if done.has_no_bin { "no bin" } else { "" });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::tests::Folder;

    #[test]
    fn copies_are_like_what_they_are_from() {
        let place = Folder::new("like");
        let (from, old) = (place.at("from/x/a.txt"), std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000));
        fs::set_permissions(&from, Permissions::from_mode(0o750)).unwrap();
        File::options().write(true).open(&from).unwrap().set_modified(old).unwrap();
        std::os::unix::fs::symlink("a.txt", place.at("from/x/link")).unwrap();
        std::os::unix::fs::symlink("/", place.at("from/x/deep/all")).unwrap();
        let done = place.run(&[Job::Copy(place.at("from/x"), place.at("to/y"))]);
        assert!(done.failed.is_empty(), "{:?}", done.failed);
        assert_eq!(done.steps, [Step::Made(place.at("to/y"))]);
        let about = place.at("to/y/a.txt").metadata().unwrap();
        assert_eq!((about.mode() & 0o777, about.modified().unwrap()), (0o750, old));
        assert_eq!((fs::read_link(place.at("to/y/link")).unwrap(), fs::read_link(place.at("to/y/deep/all")).unwrap()), ("a.txt".into(), "/".into()));
    }

    #[test]
    fn what_is_replaced_stays_if_the_new_one_does_not_come() {
        let place = Folder::new("replaced");
        let (mut told, from, to) = (0, place.at("from/x/a.txt"), place.at("to/x/a.txt"));
        let mut stop = |_: &Count| {
            told += 1;
            told < 2
        };
        fs::write(&from, vec![7; PIECE * 2]).unwrap();
        let done = Hand::new(How::default(), &mut stop).work(&[Job::Copy(from, to.clone())]);
        assert!(done.is_stopped && done.steps.is_empty());
        assert_eq!(fs::read_to_string(&to).unwrap(), "old a");
        assert_eq!(fs::read_dir(place.at("to/x")).unwrap().count(), 2, "nothing is left of the half");
    }

    #[test]
    fn what_may_not_be_read_is_told_and_the_rest_is_done() {
        let place = Folder::new("forbidden");
        let closed = place.at("from/x/deep");
        fs::set_permissions(&closed, Permissions::from_mode(0)).unwrap();
        let done = place.run(&[Job::Copy(place.at("from/x"), place.at("to/y"))]);
        fs::set_permissions(&closed, Permissions::from_mode(0o755)).unwrap();
        assert!(place.at("to/y/a.txt").exists());
        // Root may read everything.
        if !rustix::process::getuid().is_root() {
            assert_eq!(done.failed.iter().map(|(job, code)| (job.clone(), is_forbidden(*code))).collect::<Vec<_>>(), [(Job::Copy(closed, place.at("to/y/deep")), true)]);
        }
    }

    #[test]
    fn jobs_go_to_another_program_as_they_are() {
        for job in [Job::Copy("/a b\n".into(), "/\u{FC}\t".into()), Job::Move("/a".into(), "/b".into()), Job::Delete("/c".into())] {
            assert_eq!(read_job(&written(&job)), Some(job));
        }
        assert_eq!(read_job("copy\tfile:///a"), None);
    }
}
