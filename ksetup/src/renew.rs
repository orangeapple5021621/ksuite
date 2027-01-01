//! Brings new versions of the suite by itself. The bar starts this every now and then; it looks for a release,
//! fetches it, waits until nobody is there and lets the new installer exchange the files without a window.
//!
//! What lies in Program Files belongs to the administrator. It follows at the next sign-in, when the task "K Suite"
//! runs anyway (`refresh`), so an update never asks for permission.

use crate::alone;
use crate::bundle::Bundle;
use kit::fetch;
use kit::sight::Stage;
use crate::install::{self, Outcome};
use crate::machine;
use crate::notice;
use crate::seal::{self, Release};
use std::fs::{self, File, OpenOptions};
use std::io::{Error, Result};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant, SystemTime};
use windows::core::*;
use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, CREATE_NO_WINDOW};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

pub const RELEASES: &str = "https://github.com/orangeapple5021621/ksuite/releases";
const NEWS: &str = "update.txt";
const PROGRAM: &str = "K Suite.exe";
/// When somebody last looked for a new version.
const LOOKED: &str = "looked.txt";
/// The version that did not start here.
const FAILED: &str = "failed.txt";
/// The version that the user has been told about.
const TOLD: &str = "told.txt";
/// For Settings: what is going on.
const STATUS: &str = "status.txt";

const HOURS: Duration = Duration::from_secs(6 * 60 * 60);
/// Nobody has touched the PC for this long.
const AWAY: Duration = Duration::from_secs(3 * 60);
/// How long one run waits for that. The bar starts the next one a little later.
const PATIENCE: Duration = Duration::from_secs(25 * 60);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    /// The user has just signed in.
    Start,
    /// Every now and then.
    Later,
    /// The user wants to know whether there is something new.
    Look,
    /// The user wants to have it.
    Now,
}

impl When {
    pub fn named(name: &str) -> Option<Self> {
        Some(match name {
            "start" => Self::Start,
            "later" => Self::Later,
            "look" => Self::Look,
            "now" => Self::Now,
            _ => return None,
        })
    }

    fn is_asked_for(self) -> bool {
        matches!(self, Self::Look | Self::Now)
    }
}

fn place() -> String {
    #[cfg(feature = "rehearse")]
    return std::env::var("KSETUP_STAGE").expect("a rehearsal has a stage");
    #[cfg(not(feature = "rehearse"))]
    RELEASES.into()
}

fn folder() -> PathBuf {
    kit::settings::folder().join(install::UPDATE)
}

/// Reaches the run that is waiting for its moment when the user wants the new version right away.
struct Hurry(Owned<HANDLE>);

impl Hurry {
    fn new() -> Result<Self> {
        Ok(Self(unsafe { Owned::new(CreateEventW(None, true, false, w!("Local\\ksuite update now"))?) }))
    }

    fn call(&self) -> bool {
        unsafe { SetEvent(*self.0).is_ok() }
    }

    fn is_on(&self) -> bool {
        self.comes_within(Duration::ZERO)
    }

    fn comes_within(&self, time: Duration) -> bool {
        unsafe { WaitForSingleObject(*self.0, time.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

pub fn run(when: When) -> bool {
    let is_wanted = kit::settings::Settings::load().text("updates") != "no";
    let is_free = unsafe { CreateMutexW(None, false, w!("Local\\ksuite update")).is_ok_and(|_| GetLastError() != ERROR_ALREADY_EXISTS) };
    let Ok(hurry) = Hurry::new() else { return false };
    if when == When::Now {
        hurry.call();
    }
    if !(is_wanted || when.is_asked_for()) || !is_free || fs::create_dir_all(folder()).is_err() {
        return false;
    }
    let said = work(when, &hurry);
    say(match &said {
        Ok(text) => text.clone(),
        Err(problem) => format!("failed|{problem}"),
    });
    said.is_ok()
}

/// Returns what Settings shows afterwards.
fn work(when: When, hurry: &Hurry) -> Result<String> {
    let waiting = known().filter(|release| release.version > seal::own());
    if waiting.is_none() {
        tidy();
    }
    match waiting {
        // Right after signing in, nothing is open yet that could be disturbed.
        Some(release) if when == When::Start && is_there(&release) && !has_failed(&release) && is_calm() => return apply(&release),
        None if !when.is_asked_for() && !is_time_to_look() => return Ok(said()),
        _ => {}
    }
    if when.is_asked_for() {
        say("looking".into());
    }
    let release = match if when.is_asked_for() || is_time_to_look() { look() } else { Ok(waiting) } {
        Ok(Some(release)) => release,
        Ok(None) => return Ok("newest".into()),
        // Without a connection, what is there already can still be installed.
        Err(problem) => match waiting {
            Some(release) => release,
            None if when.is_asked_for() => return Err(problem),
            None => return Ok(said()),
        },
    };
    let ready = format!("waits|{}", seal::named(release.version));
    match when {
        When::Look => return Ok(ready),
        When::Start | When::Later if has_failed(&release) => return Ok(said()),
        _ => {}
    }
    let begin = Instant::now();
    if !is_there(&release) {
        load(&release, hurry, begin)?;
    }
    say(ready.clone());
    let home = kit::settings::folder();
    let is_the_moment = || hurry.is_on() || is_away() && !install::is_the_browser_open(&home);
    if !is_the_moment() {
        tell(&release);
    }
    while !is_the_moment() {
        if begin.elapsed() > PATIENCE {
            return Ok(if install::is_the_browser_open(&home) { format!("open|{}", seal::named(release.version)) } else { ready });
        }
        hurry.comes_within(Duration::from_secs(10));
    }
    apply(&release)
}

/// The newest release if it is newer than this program.
fn look() -> Result<Option<Release>> {
    let found = fetch::text(&format!("{}/latest/download/{NEWS}", place())).map_err(|_| Error::other("GitHub cannot be reached right now."))?;
    note_the_time(&folder().join(LOOKED))?;
    // The first release had no such file.
    let Some(text) = found else { return Ok(None) };
    let release = Release::read(&text).ok_or(Error::other("The new version is not signed, so it stays where it is."))?;
    if release.version <= seal::own() {
        return Ok(None);
    }
    if known().is_none_or(|known| known != release) {
        let _ = fs::remove_file(folder().join(PROGRAM));
        fs::write(folder().join(NEWS), text)?;
    }
    Ok(Some(release))
}

fn known() -> Option<Release> {
    Release::read(&fs::read_to_string(folder().join(NEWS)).ok()?)
}

fn is_there(release: &Release) -> bool {
    fs::metadata(folder().join(PROGRAM)).is_ok_and(|about| about.len() == release.size)
}

fn is_time_to_look() -> bool {
    is_long_ago(&folder().join(LOOKED))
}

fn is_long_ago(file: &Path) -> bool {
    let noted = fs::metadata(file).and_then(|about| about.modified()).ok();
    noted.and_then(|at| SystemTime::now().duration_since(at).ok()).is_none_or(|ago| ago > HOURS)
}

/// The time of the file is what counts. Windows leaves it as it was if nothing is written over nothing.
fn note_the_time(file: &Path) -> Result<()> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    fs::write(file, now.as_secs().to_string())
}

fn load(release: &Release, hurry: &Hurry, begin: Instant) -> Result<()> {
    let (to, version) = (folder().join(PROGRAM), seal::named(release.version));
    let address = format!("{}/download/v{version}/{}", place(), PROGRAM.replace(' ', "."));
    let mut asked: Option<Instant> = None;
    let mut may_go_on = |there: u64| {
        // Asking costs more than fetching a piece.
        if asked.is_some_and(|at| at.elapsed() < Duration::from_secs(1)) {
            return true;
        }
        asked = Some(Instant::now());
        say(format!("loading|{version}|{:.3}", there as f64 / release.size as f64));
        hurry.is_on() || is_calm() && !is_paid_by_size()
    };
    loop {
        if may_go_on(0) && fetch::file(&address, &to, release.size, &mut may_go_on).is_ok() {
            return Ok(());
        }
        if hurry.is_on() || begin.elapsed() > PATIENCE {
            return Err(Error::other("It could not be fetched. The next try goes on from here."));
        }
        hurry.comes_within(Duration::from_secs(60));
    }
}

/// Starts the new installer, which has no window, and waits for it.
fn apply(release: &Release) -> Result<String> {
    let (path, version) = (folder().join(PROGRAM), seal::named(release.version));
    // As long as it is held, nobody can put something else in its place.
    let mut program = held(&path)?;
    if !release.is_it(&mut program) {
        drop(program);
        let _ = fs::remove_file(path);
        return Err(Error::other("The file has not arrived whole."));
    }
    say(format!("installing|{version}"));
    let code = Command::new(&path).arg("--quiet").creation_flags(CREATE_NO_WINDOW.0).status()?.code();
    match Outcome::from(code) {
        Outcome::Done => Ok(format!("done|{version}")),
        Outcome::InTheWay => Ok(format!("open|{version}")),
        Outcome::Undone => {
            fs::write(folder().join(FAILED), &version)?;
            Err(Error::other(format!("Version {version} did not start here, so the one before is back.")))
        }
        Outcome::Failed => Err(Error::other(format!("Version {version} could not be installed."))),
    }
}

/// Opens a file so that nobody can change it meanwhile.
fn held(path: &Path) -> Result<File> {
    OpenOptions::new().read(true).share_mode(FILE_SHARE_READ.0).open(path)
}

/// No game, no film in full screen and nothing being presented.
fn is_calm() -> bool {
    matches!(kit::sight::stage(), Stage::Free | Stage::Away)
}

fn is_away() -> bool {
    let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let idle = unsafe { GetLastInputInfo(&mut last).as_bool().then(|| GetTickCount().wrapping_sub(last.dwTime)) };
    is_calm() && idle.is_some_and(|idle| Duration::from_millis(idle as u64) > AWAY)
}

/// Phones and some hotspots count every byte.
fn is_paid_by_size() -> bool {
    let cost = || NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?.NetworkCostType();
    cost().is_ok_and(|cost| cost == NetworkCostType::Fixed || cost == NetworkCostType::Variable)
}

/// Whether this version did not start here. It is only tried again if the user asks for it.
fn has_failed(release: &Release) -> bool {
    fs::read_to_string(folder().join(FAILED)).is_ok_and(|version| version == seal::named(release.version))
}

/// Says once that a version is there, however often it has to wait.
fn tell(release: &Release) {
    let (told, version) = (folder().join(TOLD), seal::named(release.version));
    // Kcord alone tells of it in its own window.
    if alone::is_installed() || fs::read_to_string(&told).is_ok_and(|before| before == version) {
        return;
    }
    if notice::waits(release.version).is_ok() {
        let _ = fs::write(told, version);
    }
}

fn said() -> String {
    fs::read_to_string(folder().join(STATUS)).unwrap_or_default()
}

fn say(text: String) {
    let _ = fs::write(folder().join(STATUS), text);
}

/// Clears away what an update leaves, once Program Files has the new version too.
fn tidy() {
    let same = |name: &str| fs::read(machine::folder().join(name)).ok() == fs::read(kit::settings::folder().join(name)).ok();
    if machine::Part::Replace.record().exists() && !same("ksetup.exe") {
        return;
    }
    for name in [PROGRAM, NEWS] {
        let _ = fs::remove_file(folder().join(name));
    }
    let _ = fs::remove_dir_all(folder().join(install::BEFORE));
}

/// Runs as Windows itself at a sign-in: puts the programs in Program Files on the version that the user has got.
/// Everybody can write where that version lies, so it only counts with its signature.
pub fn refresh(user: &str) -> Option<()> {
    #[cfg(feature = "rehearse")]
    let update = folder();
    #[cfg(not(feature = "rehearse"))]
    let update = {
        let home = kit::registry::string(kit::registry::MACHINE, &format!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{user}"), "ProfileImagePath")?;
        Path::new(&home).join(r"AppData\Local\ksuite").join(install::UPDATE)
    };
    let release = Release::read(&fs::read_to_string(update.join(NEWS)).ok()?).filter(|release| release.version > seal::own())?;
    let mut program = held(&update.join(PROGRAM)).ok()?;
    release.is_it(&mut program).then_some(())?;
    let fresh = machine::folder().join("new");
    let _ = fs::remove_dir_all(&fresh);
    Bundle::read_from(program)?.unpack(&|name| machine::is_copied(name), &fresh, &AtomicU64::new(0)).ok()?;
    let parts: Vec<_> = [machine::Part::Replace, machine::Part::Sound, machine::Part::Protect, machine::Part::Screens, machine::Part::Links, machine::Part::Tune].iter().filter(|part| part.record().exists()).map(|part| part.name()).collect();
    let done = Command::new(fresh.join("ksetup.exe")).args(["--machine", &parts.join(","), "again", user]).creation_flags(CREATE_NO_WINDOW.0).status();
    let _ = fs::remove_dir_all(&fresh);
    done.is_ok_and(|status| status.success()).then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_waits_can_be_hurried() {
        let waiting = Hurry::new().unwrap();
        assert!(!waiting.is_on());
        let asking = std::thread::spawn(|| Hurry::new().unwrap().call());
        assert!(waiting.comes_within(Duration::from_secs(20)) && asking.join().unwrap());
        assert!(waiting.is_on(), "it stays, for whatever is waited for next");
    }

    #[test]
    fn looking_again_waits_six_hours() {
        let file = std::env::temp_dir().join(format!("ksetup looked {}", std::process::id()));
        assert!(is_long_ago(&file));
        // Versions before 1.3 left an empty one.
        for before in ["", "1"] {
            fs::write(&file, before).unwrap();
            File::options().write(true).open(&file).unwrap().set_modified(SystemTime::now() - 2 * HOURS).unwrap();
            assert!(is_long_ago(&file));
            note_the_time(&file).unwrap();
            assert!(!is_long_ago(&file));
        }
        fs::remove_file(file).unwrap();
    }
}
