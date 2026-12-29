//! Windows Update: looking for updates, installing them, and how they arrive.

use super::Page;
use crate::admin;
use crate::dates::{self, DAY};
use crate::rows::{percent, Group, Row};
use crate::worker;
use kit::registry::{text, MACHINE};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::System::Com::*;
use windows::Win32::System::UpdateAgent::*;
use windows::Win32::System::Variant::VARIANT;

const GLYPH: &str = "\u{E895}";
const PAUSE: &str = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
const PAUSE_STARTS: [&str; 3] = ["PauseUpdatesStartTime", "PauseFeatureUpdatesStartTime", "PauseQualityUpdatesStartTime"];
const PAUSE_ENDS: [&str; 3] = ["PauseUpdatesExpiryTime", "PauseFeatureUpdatesEndTime", "PauseQualityUpdatesEndTime"];
const NEEDED: &str = "needed";
/// Without what Windows only shows on request, such as previews.
const WANTED: &str = "IsInstalled=0 and IsHidden=0 and BrowseOnly=0";

struct Update {
    id: String,
    title: String,
    bytes: u64,
    /// Windows would install it without asking. The others are mostly drivers, often older than yours.
    is_needed: bool,
}

enum State {
    Quiet,
    Looking,
    Found(Vec<Update>),
    Working(String, f32),
    Failed(String),
    Done,
}

static STATE: Mutex<State> = Mutex::new(State::Quiet);

pub fn read() -> Vec<Group> {
    let state = STATE.lock().unwrap();
    let look = |label| Row::button(GLYPH, "Windows Update", label, start_looking);
    let (mut ready, mut optional) = (Vec::new(), Vec::new());
    let now = match &*state {
        State::Quiet => look("Look for updates").note(last_look()),
        State::Looking => Row::value(GLYPH, "Windows Update", "Looking for updates\u{2026}"),
        State::Found(updates) => {
            for update in updates {
                if update.is_needed {
                    ready.push(Row::value("\u{E896}", update.title.as_str(), size(update.bytes)));
                } else {
                    let id = update.id.clone();
                    optional.push(Row::button("\u{E950}", update.title.as_str(), "Install", move || start_installing(id.clone())).note(size(update.bytes)));
                }
            }
            match ready.len() {
                0 => look("Look again").note("Everything is up to date"),
                1 => Row::button(GLYPH, "Windows Update", "Install", || start_installing(NEEDED.into())).note("1 update is ready"),
                count => Row::button(GLYPH, "Windows Update", "Install", || start_installing(NEEDED.into())).note(format!("{count} updates are ready")),
            }
        }
        State::Working(what, part) => Row::meter(GLYPH, what.as_str(), *part, percent(*part)).note("You can go on using the PC"),
        State::Failed(why) => look("Try again").note(why.as_str()),
        State::Done => look("Look again").note("It is installed"),
    };
    drop(state);
    let restart = wants_restart().then(|| {
        Row::careful("\u{E777}", "Restart to finish", "Restart", || _ = admin::quietly("shutdown.exe", &["/r", "/t", "0"])).note("Save your work first")
    });
    let weeks = weeks_left();
    let options = (0..=5).map(|weeks| match weeks {
        0 => "Not paused".into(),
        1 => "1 week".into(),
        weeks => format!("{weeks} weeks"),
    }).collect();
    vec![
        Group::new("K Suite", super::suite::rows()),
        Group::new("Windows", [now].into_iter().chain(restart).collect()),
        Group::new("Ready to install", ready),
        Group::new("Only if something does not work", optional),
        Group::new("How they arrive", vec![
            Row::pick("\u{E769}", "Pause updates", options, weeks, |i| _ = admin::ask(&["pause updates", &i.to_string()]))
                .note("Also pauses fixes for security holes"),
            Row::switch("\u{E950}", "Drivers too", admin::number("no drivers") != Some(1), |on| admin::set_number("no drivers", !on as u32))
                .note("Off if you install your graphics driver yourself"),
        ]),
        Group::new("Installed lately", history().unwrap_or_default()),
    ]
}

fn set(state: State) {
    *STATE.lock().unwrap() = state;
    worker::load(Page::Updates);
}

/// Looking takes up to a minute, so it has a thread of its own.
fn start_looking() {
    *STATE.lock().unwrap() = State::Looking;
    std::thread::spawn(|| {
        worker::prepare();
        set(match unsafe { search() } {
            Ok(updates) => State::Found(updates),
            Err(error) => State::Failed(words(error.code())),
        });
    });
}

unsafe fn search() -> Result<Vec<Update>> {
    let (_, found) = wanted()?;
    (0..found.Count()?).map(|i| {
        let update = found.get_Item(i)?;
        let bytes = update.MaxDownloadSize().map_or(0, |size| size.Anonymous2.Lo64 / 10u64.pow(size.Anonymous1.Anonymous.scale.min(19) as u32));
        Ok(Update { id: update.Identity()?.UpdateID()?.to_string(), title: update.Title()?.to_string(), bytes, is_needed: update.AutoSelectOnWebSites()?.as_bool() })
    }).collect()
}

unsafe fn wanted() -> Result<(IUpdateSession, IUpdateCollection)> {
    let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
    let found = session.CreateUpdateSearcher()?.Search(&BSTR::from(WANTED))?.Updates()?;
    Ok((session, found))
}

/// The copy with administrator rights writes here how far it is. Nobody else can write there.
fn progress_file() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join(r"K Suite\update.txt")
}

/// Installs one update by its id, or all that are needed.
fn start_installing(which: String) {
    *STATE.lock().unwrap() = State::Working("Getting ready".into(), 0.0);
    std::thread::spawn(move || {
        let work = std::thread::spawn(move || admin::ask(&["update", &which]));
        while !work.is_finished() {
            std::thread::sleep(Duration::from_millis(500));
            let line = std::fs::read_to_string(progress_file()).unwrap_or_default();
            if let Some((what, part)) = line.split_once('|') {
                set(State::Working(what.into(), part.parse().unwrap_or(0.0)));
            }
        }
        let last = std::fs::read_to_string(progress_file()).unwrap_or_default();
        set(match (work.join().unwrap_or(false), i32::from_str_radix(last.trim(), 10)) {
            (true, _) => State::Done,
            (_, Ok(code)) => State::Failed(words(HRESULT(code))),
            _ => State::Failed("Nothing was installed".into()),
        });
    });
}

/// Downloads and installs. Runs with administrator rights.
pub fn install(which: &str) -> bool {
    let file = progress_file();
    let _ = file.parent().map(std::fs::create_dir_all);
    let tell = |line: String| _ = std::fs::write(&file, line);
    match unsafe { download_and_install(which, &tell) } {
        Ok(()) => true,
        Err(error) => {
            tell(error.code().0.to_string());
            false
        }
    }
}

unsafe fn download_and_install(which: &str, tell: &dyn Fn(String)) -> Result<()> {
    tell("Getting ready|0".into());
    let (session, found) = wanted()?;
    let chosen: IUpdateCollection = CoCreateInstance(&UpdateCollection, None, CLSCTX_ALL)?;
    for i in 0..found.Count()? {
        let update = found.get_Item(i)?;
        let is_meant = if which == NEEDED { update.AutoSelectOnWebSites()?.as_bool() } else { update.Identity()?.UpdateID()? == which };
        if !is_meant {
            continue;
        }
        if !update.EulaAccepted()?.as_bool() {
            update.AcceptEula()?;
        }
        chosen.Add(&update)?;
    }
    if chosen.Count()? == 0 {
        return Ok(());
    }
    // Windows wants somebody to tell when it is done, although asking now and then is enough here.
    let nobody: IUnknown = Nobody.into();
    let downloader = session.CreateUpdateDownloader()?;
    downloader.SetUpdates(&chosen)?;
    let job = downloader.BeginDownload(&nobody, &nobody, &VARIANT::default())?;
    while !job.IsCompleted()?.as_bool() {
        tell(format!("Downloading updates|{}", job.GetProgress()?.PercentComplete()? as f32 / 100.0));
        std::thread::sleep(Duration::from_millis(400));
    }
    downloader.EndDownload(&job)?;

    let installer = session.CreateUpdateInstaller()?;
    installer.SetUpdates(&chosen)?;
    let job = installer.BeginInstall(&nobody, &nobody, &VARIANT::default())?;
    while !job.IsCompleted()?.as_bool() {
        tell(format!("Installing updates|{}", job.GetProgress()?.PercentComplete()? as f32 / 100.0));
        std::thread::sleep(Duration::from_millis(400));
    }
    let result = installer.EndInstall(&job)?;
    if result.ResultCode()? == orcFailed { Err(HRESULT(result.HResult()?).into()) } else { Ok(()) }
}

#[implement(IDownloadProgressChangedCallback, IDownloadCompletedCallback, IInstallationProgressChangedCallback, IInstallationCompletedCallback)]
struct Nobody;

impl IDownloadProgressChangedCallback_Impl for Nobody_Impl {
    fn Invoke(&self, _: Ref<IDownloadJob>, _: Ref<IDownloadProgressChangedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}

impl IDownloadCompletedCallback_Impl for Nobody_Impl {
    fn Invoke(&self, _: Ref<IDownloadJob>, _: Ref<IDownloadCompletedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}

impl IInstallationProgressChangedCallback_Impl for Nobody_Impl {
    fn Invoke(&self, _: Ref<IInstallationJob>, _: Ref<IInstallationProgressChangedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}

impl IInstallationCompletedCallback_Impl for Nobody_Impl {
    fn Invoke(&self, _: Ref<IInstallationJob>, _: Ref<IInstallationCompletedCallbackArgs>) -> Result<()> {
        Ok(())
    }
}

fn words(code: HRESULT) -> String {
    match code.0 as u32 {
        0x8007_0422 => "The update service of Windows is switched off".into(),
        0x8024_402C | 0x8007_2EE7 | 0x8007_2EFD | 0x8007_2EE2 | 0x8024_401C => "Microsoft's servers cannot be reached".into(),
        0x8024_0016 => "Another installation is still running".into(),
        code => format!("Windows gave up with error {code:08X}"),
    }
}

fn wants_restart() -> bool {
    let info: Result<ISystemInformation> = unsafe { CoCreateInstance(&SystemInformation, None, CLSCTX_ALL) };
    info.and_then(|info| unsafe { info.RebootRequired() }).is_ok_and(VARIANT_BOOL::as_bool)
}

fn last_look() -> String {
    let when = || -> Result<f64> {
        unsafe {
            let updates: IAutomaticUpdates2 = CoCreateInstance(&AutomaticUpdates, None, CLSCTX_ALL)?;
            Ok(updates.Results()?.LastSearchSuccessDate()?.Anonymous.Anonymous.Anonymous.date)
        }
    };
    when().ok().filter(|days| *days > 1.0).map_or(String::new(), |days| format!("Last looked on {}", dates::date(&dates::parts(dates::from_days(days)), None)))
}

fn history() -> Result<Vec<Row>> {
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_ALL)?;
        let searcher = session.CreateUpdateSearcher()?;
        let past = searcher.QueryHistory(0, searcher.GetTotalHistoryCount()?.min(30))?;
        let mut rows = Vec::new();
        for i in 0..past.Count()? {
            let entry = past.get_Item(i)?;
            let title = entry.Title()?.to_string();
            // The scanner of Defender gets new signatures several times a day.
            if title.is_empty() || title.contains("KB2267602") {
                continue;
            }
            let day = dates::date(&dates::parts(dates::from_days(entry.Date()?)), None);
            let worked = entry.ResultCode()? != orcFailed;
            rows.push(Row::value(if worked { "\u{E73E}" } else { "\u{E783}" }, title, if worked { day } else { "Failed".into() }));
        }
        rows.truncate(8);
        Ok(rows)
    }
}

/// Stops updates for some weeks; none lets them come again. Runs with administrator rights.
pub fn pause(weeks: u64) -> bool {
    let now = dates::now();
    if weeks == 0 {
        PAUSE_STARTS.iter().chain(&PAUSE_ENDS).for_each(|name| admin::remove(PAUSE, name));
        return true;
    }
    let write = |names: [&str; 3], time| names.iter().all(|name| admin::write_text(PAUSE, name, &dates::stamp(time)));
    weeks <= 5 && write(PAUSE_STARTS, now) && write(PAUSE_ENDS, now + weeks * 7 * DAY)
}

fn weeks_left() -> usize {
    let until = text(MACHINE, PAUSE, PAUSE_ENDS[0]).and_then(|stamp| dates::read_stamp(&stamp)).unwrap_or(0);
    (until.saturating_sub(dates::now()).div_ceil(7 * DAY) as usize).min(5)
}

fn size(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        mega if mega >= 1000.0 => format!("up to {:.1} GB", mega / 1000.0),
        mega => format!("up to {:.0} MB", mega.max(1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p ksettings looks_for_updates -- --ignored --nocapture`: asks Microsoft, installs nothing.
    #[test]
    #[ignore = "takes up to a minute and needs the internet"]
    fn looks_for_updates() {
        worker::prepare();
        match unsafe { search() } {
            Ok(updates) => updates.iter().for_each(|update| println!("{} {}: {}", if update.is_needed { "needed" } else { "optional" }, update.title, size(update.bytes))),
            Err(error) => println!("{}", words(error.code())),
        }
    }
}
