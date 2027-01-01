//! Puts the suite on this PC, and takes it off again.

use crate::bundle::Bundle;
use crate::edge::{COPILOT, EDGE};
use crate::machine::{self, Part};
use crate::{alone, bloat, change, cord, files, icons, notice, packages, pointers, running, screens, seal, tune};
use kit::registry::{self, forget, set_number, set_text, USER};
use kit::sight::OWN_DESKTOP;
use std::io::{Error, Result};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Duration;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::*;

#[cfg(not(feature = "rehearse"))]
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// The entry in Windows' list of installed apps.
#[cfg(not(feature = "rehearse"))]
pub const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\K Suite";
/// The title of the window that the bar listens with.
#[cfg(not(feature = "rehearse"))]
const BAR_WINDOW: &str = "kshell start";

/// A rehearsal must not touch the suite that is in use.
#[cfg(feature = "rehearse")]
const RUN: &str = r"Software\ksuite\Setup rehearsal\Run";
#[cfg(feature = "rehearse")]
pub const ENTRY: &str = r"Software\ksuite\Setup rehearsal\Entry";
#[cfg(feature = "rehearse")]
const BAR_WINDOW: &str = "kshell rehearsal";

const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const BAR: &str = "kshell.exe";
const BLUR: &str = "kblur.exe";
/// These work out of sight and are closed without asking.
const QUIET: [&str; 3] = [BAR, BLUR, "kwall.exe"];
const BROWSER: &str = r"Tangerine\Tangerine.exe";
/// Whether Windows' taskbar was hiding by itself before the bar told it to.
const HIDES: &str = "TaskbarHides";
/// The parts that the user has switched off in Settings.
const WITHOUT: &str = "Without";
/// Is 0 for those who have switched the pointers off.
const POINTERS: &str = "Pointers";
const AT_NEXT_SIGN_IN: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";

/// Beside the suite: the families of the apps that are gone, and the user's values that were changed.
pub const REPLACED: &str = "replaced apps.txt";
pub const TUNED: &str = "tuned apps.txt";
pub const SCREENS: &str = "windows settings.txt";
pub const TUNED_VALUES: &str = "tuned.txt";
pub const TUNED_KEPT: &str = "tuned kept.txt";
/// Where new versions are fetched to, and in it the files that one has replaced until it runs.
pub const UPDATE: &str = "update";
pub const BEFORE: &str = "before";
/// Says there what was in the way of the last update.
const PROBLEM: &str = "problem.txt";
const CLEARING: &str = "Clearing out what nobody needs";
const RETURNING: &str = "Giving Windows its own versions back";

/// Tells how far it is, from 0 to 1, and what it is doing.
pub type Say<'a> = &'a dyn Fn(f32, &str);

pub fn is_installed() -> bool {
    registry::string(USER, ENTRY, "DisplayName").is_some() || home_unmade().join(BAR).exists()
}

/// The suite's folder, which `kit` would create right away.
pub fn home_unmade() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ksuite")
}

/// Remembers what the user does not want changed, so that an update leaves it alone as well.
pub fn choose(part: Part, on: bool) {
    let mut without: Vec<Part> = without().into_iter().filter(|left_out| *left_out != part).collect();
    without.extend((!on).then_some(part));
    set_text(ENTRY, WITHOUT, &without.iter().map(|part| part.name()).collect::<Vec<_>>().join(","));
}

fn without() -> Vec<Part> {
    registry::string(USER, ENTRY, WITHOUT).and_then(|names| Part::named(&names)).unwrap_or_default()
}

pub fn want_pointers(yes: bool) {
    set_number(ENTRY, POINTERS, yes as u32);
}

/// Whether installing will take away the apps that came with Windows, which it does only once.
pub fn will_clear() -> bool {
    !without().contains(&Part::Apps) && !Part::Apps.record().exists()
}

/// Uninstalls the apps of the parts that are on. What is in use goes at the next sign-in.
pub fn clear(parts: &[Part], tell: &dyn Fn(f32)) {
    let (home, on) = (kit::settings::folder(), |part| parts.contains(&part));
    let mut left = Vec::new();
    if on(Part::Replace) {
        left.extend(packages::remove(&packages::replaced(), &home.join(REPLACED)).unwrap_or_default());
    }
    tell(0.15);
    if on(Part::Tune) {
        // Windows keeps those that it was not told to let go of, and asking again changes nothing.
        let _ = packages::remove(&tune::SYSTEM_APPS, &home.join(TUNED));
    }
    if on(Part::Screens) {
        let _ = packages::remove(&[screens::SETTINGS], &home.join(SCREENS));
    }
    tell(0.3);
    if on(Part::Apps) {
        left.extend(bloat::remove(&home, &|part| tell(0.3 + 0.7 * part)));
    }
    if !left.is_empty() {
        set_text(AT_NEXT_SIGN_IN, "K Suite", &format!("\"{}\" --clear", home.join("ksetup.exe").display()));
    }
}

/// The parts that are on.
pub fn active() -> Vec<Part> {
    Part::ALL.into_iter().filter(|part| part.record().exists()).collect()
}

/// What keeps the suite, or Kcord alone, from running here.
pub fn obstacle() -> Option<&'static str> {
    match () {
        _ if alone::is_too_old() => Some("Kcord needs Windows 10 from the end of 2018 or a newer one."),
        _ if alone::is_all() => None,
        _ if !std::arch::is_x86_feature_detected!("avx2") => Some("The processor of this PC is too old for K Suite."),
        _ => None,
    }
}

/// Returns false if Windows' own versions had to stay, because the user did not give permission.
pub fn install(bundle: &Bundle, say: Say) -> Result<bool> {
    if alone::is_all() {
        return alone::install(bundle, say);
    }
    let (is_new, home) = (!is_installed() || alone::is_installed(), kit::settings::folder());
    let fresh = unpack(bundle, &home, &|_| true, say)?;
    while uses_the_engine(&home) && cord::is_busy() {
        say(0.45, "Please end your call in Kcord to go on");
        std::thread::sleep(Duration::from_millis(300));
    }
    let messenger = if uses_the_engine(&home) { cord::end() } else { None };
    wait_until_closed(&home.join("Tangerine"), &|text| say(0.45, text));
    say(0.46, "Copying");
    stop_the_bar(&home);
    let copied = files::exchange(&fresh, &home, &home.join(files::OLD), &names(bundle)).map(files::Exchange::settle);
    let _ = std::fs::remove_dir_all(&fresh);
    if let Err(problem) = copied {
        start(&home.join(BAR));
        messenger.iter().map(cord::Cord::back).for_each(|(cord, how)| start_with(cord, how));
        return Err(problem);
    }
    enter(&home, bundle.size(), is_new);
    if is_new && likes_dark() {
        kit::settings::change("mode", "dark");
    }

    say(0.52, "Connecting your files");
    run(&home, BAR, &["--claim", "on"]);
    run(&home, BROWSER, &["--register"]);
    let without = without();
    let owes_links = kit::program::own_user().is_ok_and(|user| machine::needs_links(&user));
    let is_wanted = |part: &Part| !part.is_asked_for() || part.record().exists() || *part == Part::Links && owes_links;
    let parts: Vec<Part> = Part::ALL.into_iter().filter(|part| !without.contains(part) && is_wanted(part)).collect();
    if parts.contains(&Part::Tune) {
        tune::turn_off_own(None);
    }
    if parts.contains(&Part::Apps) && will_clear() {
        for product in [EDGE, COPILOT].iter().filter(|product| product.is_here()) {
            wait_until_closed(&product.folder(), &|text| say(0.56, text));
        }
        bloat::save_favourites();
    }
    say(0.58, "Waiting for your permission");
    let allowed = parts.is_empty() || machine::ask(&parts, true, &|| say(0.6, CLEARING));
    clear(&parts, &|part| say(0.66 + 0.22 * part, CLEARING));
    pointers::offer(registry::number(USER, ENTRY, POINTERS) != Some(0));
    say(0.88, "Getting Start ready");
    run(&home, "kmusic.exe", &["--refresh"]);
    run(&home, BAR, &["--claim", "again"]);
    run(&home, BAR, &["--index"]);
    say(0.97, "Starting");
    start(&home.join(BAR));
    if is_new {
        start(&home.join(BLUR));
    }
    messenger.iter().map(cord::Cord::back).for_each(|(cord, how)| start_with(cord, how));
    notice::clear();
    say(1.0, "");
    Ok(allowed)
}

/// Whether the apps of Windows are dark.
pub fn likes_dark() -> bool {
    registry::number(USER, THEME, "AppsUseLightTheme") == Some(0)
}

/// How bringing a new version without a window has ended. The number is what the program ends with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Done = 0,
    Failed = 1,
    /// The browser is open, whose engine cannot be exchanged under it.
    InTheWay = 3,
    /// The new version did not start, and the one before is back.
    Undone = 4,
}

impl From<Option<i32>> for Outcome {
    fn from(code: Option<i32>) -> Self {
        [Self::Done, Self::InTheWay, Self::Undone].into_iter().find(|outcome| Some(*outcome as i32) == code).unwrap_or(Self::Failed)
    }
}

/// Exchanges the files of the suite without a window and without a question. What the user has allowed before
/// stays as it is, and nothing is asked for or changed in Windows that was not already.
pub fn renew(bundle: &Bundle) -> Outcome {
    let home = kit::settings::folder();
    if obstacle().is_some() || !is_installed() {
        return Outcome::Failed;
    }
    // This one may have waited for its moment while somebody installed a newer one by hand.
    if registry::string(USER, ENTRY, "DisplayVersion").as_deref().and_then(seal::version).is_some_and(|there| there > seal::own()) {
        return Outcome::Done;
    }
    if alone::is_installed() {
        return alone::renew(bundle);
    }
    if is_the_browser_open(&home) {
        return Outcome::InTheWay;
    }
    let Ok(fresh) = unpack(bundle, &home, &|_| true, &|_, _| ()) else { return Outcome::Failed };
    // Unpacking takes a while.
    let outcome = if is_the_browser_open(&home) { Outcome::InTheWay } else { swap(bundle, &home, &fresh) };
    let _ = std::fs::remove_dir_all(&fresh);
    if outcome == Outcome::Done {
        if Part::Replace.record().exists() {
            retire(&home);
        }
        let more = if Part::Tune.record().exists() { tune::still_on() } else { 0 };
        let _ = notice::is_here(seal::own(), more);
    }
    outcome
}

/// A newer version may replace more of Windows' programs than the one before did.
fn retire(home: &Path) {
    let record = home.join(REPLACED);
    if packages::remove(&packages::newly_replaced(&record), &record).is_ok() {
        // They take their kinds of files along.
        run(home, BAR, &["--claim", "again"]);
    }
}

fn swap(bundle: &Bundle, home: &Path, fresh: &Path) -> Outcome {
    let messenger = if uses_the_engine(home) { cord::end() } else { None };
    let outcome = if has_the_engine_ended(home) { swap_files(bundle, home, fresh) } else { Outcome::InTheWay };
    messenger.iter().map(cord::Cord::back).for_each(|(cord, how)| start_with(cord, how));
    outcome
}

/// Whether the browser or Kcord holds on to the engine.
fn uses_the_engine(home: &Path) -> bool {
    !running::below(&home.join("Tangerine")).is_empty()
}

/// Tangerine goes on for a moment after Kcord, to write down what Discord's app keeps. It stays if somebody has
/// opened the browser just now.
pub fn has_the_engine_ended(home: &Path) -> bool {
    const PATIENCE: usize = 100;
    (0..PATIENCE).any(|_| {
        let has_ended = !uses_the_engine(home);
        if !has_ended {
            std::thread::sleep(Duration::from_millis(100));
        }
        has_ended
    })
}

fn swap_files(bundle: &Bundle, home: &Path, fresh: &Path) -> Outcome {
    let before = home.join(UPDATE).join(BEFORE);
    stop_the_bar(home);
    let exchange = match files::exchange(fresh, home, &before, &names(bundle)) {
        Ok(exchange) => exchange,
        Err(problem) => {
            let _ = std::fs::write(home.join(UPDATE).join(PROBLEM), problem.to_string());
            start(&home.join(BAR));
            return Outcome::Failed;
        }
    };
    introduce(home);
    start(&home.join(BAR));
    if does_the_bar_live(home) {
        enter(home, bundle.size(), false);
        exchange.settle();
        return Outcome::Done;
    }
    bars(home).iter().for_each(running::Program::end);
    exchange.undo();
    introduce(home);
    start(&home.join(BAR));
    Outcome::Undone
}

/// Lets the programs tell Windows about themselves, and fills the Start menu.
fn introduce(home: &Path) {
    run(home, BAR, &["--claim", "on"]);
    run(home, BROWSER, &["--register"]);
    run(home, BAR, &["--claim", "again"]);
    run(home, BAR, &["--index"]);
}

/// Whether somebody may be busy with the browser, or with Discord's app in Kcord, which Tangerine shows as well.
/// A Tangerine that only keeps a Kcord going which nobody sees or hears is not in the way.
pub fn is_the_browser_open(home: &Path) -> bool {
    let engine = running::below(&home.join("Tangerine"));
    !engine.is_empty() && (engine.iter().any(running::Program::has_window) || !cord::is_quiet())
}

fn bars(home: &Path) -> Vec<running::Program> {
    running::below(home).into_iter().filter(|program| program.path.ends_with(BAR)).collect()
}

/// Whether the bar comes up and is still the same one a little later. After a crash it starts over.
fn does_the_bar_live(home: &Path) -> bool {
    const PATIENCE: usize = 100;
    const TRIAL: Duration = Duration::from_secs(6);
    let shown = || bars(home).iter().find(|bar| bar.owns(BAR_WINDOW)).map(|bar| bar.id);
    let first = (0..PATIENCE).find_map(|_| {
        std::thread::sleep(Duration::from_millis(200));
        shown()
    });
    std::thread::sleep(if first.is_some() { TRIAL } else { Duration::ZERO });
    first.is_some() && shown() == first
}

fn names(bundle: &Bundle) -> Vec<String> {
    bundle.names().map(String::from).collect()
}

/// Unpacks the files with the names that `is_wanted` likes. Returns the folder where they lie now.
pub fn unpack(bundle: &Bundle, home: &Path, is_wanted: &(dyn Fn(&str) -> bool + Sync), say: Say) -> Result<PathBuf> {
    const SPARE: u64 = 300 << 20;
    let (fresh, done) = (home.join("new"), AtomicU64::new(0));
    let _ = std::fs::remove_dir_all(&fresh);
    if files::room(home).is_some_and(|room| room < bundle.size_of(&|name| is_wanted(name)) + SPARE) {
        return Err(Error::other("There is not enough room on the disk."));
    }
    std::thread::scope(|scope| {
        let work = scope.spawn(|| bundle.unpack(&|name| is_wanted(name), &fresh, &done));
        while !work.is_finished() {
            say(0.45 * done.load(Relaxed) as f32 / bundle.size() as f32, "Unpacking");
            std::thread::sleep(Duration::from_millis(30));
        }
        work.join().unwrap_or_else(|_| Err(Error::other("The files could not be unpacked.")))
    })?;
    if home.join("settings.txt").exists() {
        kit::settings::Settings::load();
    }
    icons::dress(&fresh, &home.join("icons"));
    Ok(fresh)
}

/// Gives Windows everything back, and then removes the suite. Returns false if some of the replaced
/// programs of Windows are not back yet.
pub fn remove(say: Say) -> Result<bool> {
    if alone::is_installed() {
        return alone::remove(say);
    }
    let home = kit::settings::folder();
    cord::end();
    wait_until_closed(&home, &|text| say(0.0, text));
    say(0.05, "Waiting for your permission");
    let begun = || {
        say(0.1, RETURNING);
        // The microphones let go of the effect before it is gone.
        run(&home, "ksound.exe", &["--detach"]);
    };
    if !machine::ask(&Part::ALL, false, &begun) {
        return Err(Error::other("Windows was not given permission, so everything is still here."));
    }
    say(0.2, RETURNING);
    forget(AT_NEXT_SIGN_IN, "K Suite");
    change::undo(&home.join(TUNED_VALUES));
    say(0.25, RETURNING);
    let is_whole = packages::bring_back(&home.join(REPLACED)).is_ok_and(|missing| missing.is_empty());
    say(0.4, RETURNING);
    let _ = packages::bring_back(&home.join(TUNED));
    let _ = packages::bring_back(&home.join(SCREENS));
    say(0.55, RETURNING);
    bloat::bring_back(&home);
    pointers::turn(false);
    say(0.8, "Removing K Suite");
    run(&home, BAR, &["--claim", "off"]);
    run(&home, BAR, &["--desktop", "off"]);
    run(&home, "kwall.exe", &["--stop"]);
    run(&home, "kcord.exe", &["--forget"]);
    run(&home, "kmusic.exe", &["--undress"]);
    run(&home, BROWSER, &["--unregister"]);
    stop_the_bar(&home);
    running::below(&home).iter().for_each(running::Program::end);
    hide_the_taskbar(registry::number(USER, ENTRY, HIDES) == Some(1));
    notice::leave();
    leave(&home);
    files::take_away(&home);
    say(1.0, "");
    Ok(is_whole)
}

/// Tells Windows what is installed and what starts with it.
fn enter(home: &Path, size: u64, is_new: bool) {
    let path = |name: &str| home.join(name).display().to_string();
    list(home, "K Suite", size);
    alone::forget();
    set_text(RUN, "kshell", &format!("\"{}\"", path(BAR)));
    if is_new {
        set_number(ENTRY, HIDES, does_the_taskbar_hide() as u32);
        set_text(RUN, "kblur", &format!("\"{}\"", path(BLUR)));
    }
}

/// Puts what is installed into Windows' list of apps.
pub fn list(home: &Path, called: &str, size: u64) {
    let path = |name: &str| home.join(name).display().to_string();
    for (name, text) in [
        ("DisplayName", called.into()),
        ("DisplayIcon", path(if called == alone::NAME { alone::CORD } else { "ksetup.exe" })),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("Publisher", "K Suite".into()),
        ("InstallLocation", home.display().to_string()),
        ("UninstallString", format!("\"{}\" --uninstall", path("ksetup.exe"))),
    ] {
        set_text(ENTRY, name, &text);
    }
    for (name, number) in [("EstimatedSize", (size >> 10) as u32), ("NoModify", 1), ("NoRepair", 1)] {
        set_number(ENTRY, name, number);
    }
}

pub fn leave(home: &Path) {
    // Whoever keeps one of the programs elsewhere has it start from there.
    let ours = |name: &str| registry::string(USER, RUN, name).is_some_and(|line| line.to_lowercase().contains(&home.to_string_lossy().to_lowercase()));
    for name in ["kshell", "kblur"].into_iter().filter(|name| ours(name)) {
        forget(RUN, name);
    }
    for name in registry::values(USER, ENTRY) {
        forget(ENTRY, &name);
    }
}

pub fn run(home: &Path, program: &str, options: &[&str]) {
    let _ = Command::new(home.join(program)).args(options).creation_flags(CREATE_NO_WINDOW.0).status();
}

fn stop_the_bar(home: &Path) {
    const PATIENCE: usize = 50;
    for name in [BAR, "kwall.exe"].into_iter().filter(|name| home.join(name).exists()) {
        run(home, name, &["--quit"]);
        let left = || running::below(home).into_iter().filter(|program| program.path.ends_with(name));
        let gone = (0..PATIENCE).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            left().next().is_none()
        });
        if !gone {
            left().for_each(|program| program.end());
        }
    }
}

/// Asks for the programs to be closed that lie in `folder` and show a window.
pub fn wait_until_closed(folder: &Path, say: &dyn Fn(&str)) {
    let is_quiet = |program: &running::Program| QUIET.iter().any(|name| program.path.ends_with(name)) || program.is_marked("Program Manager", OWN_DESKTOP);
    let left = || running::below(folder).into_iter().filter(|program| !is_quiet(program));
    while let Some(program) = left().find(running::Program::has_window) {
        let name = kit::program::description(&program.path.to_string_lossy()).unwrap_or("the open window".into());
        say(&format!("Please close {name} to go on"));
        std::thread::sleep(Duration::from_millis(300));
    }
    // A program without its window is about to end, but may still be saving something.
    for _ in 0..50 {
        if left().next().is_none() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    left().for_each(|program| program.end());
}

/// Lets the desktop start a program, so that it does not take over the rights and the surroundings of this one.
fn start(program: &Path) {
    start_with(program, "");
}

pub fn start_with(program: &Path, options: &str) {
    let through_the_desktop = || unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut window = 0;
        let desktop = windows.FindWindowSW(&VARIANT::from(CSIDL_DESKTOP as i32), &VARIANT::default(), SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = desktop.cast::<IServiceProvider>()?.QueryService(&SID_STopLevelBrowser)?;
        let view: IShellFolderViewDual = browser.QueryActiveShellView()?.GetItemObject::<IDispatch>(SVGIO_BACKGROUND)?.cast()?;
        let shell: IShellDispatch2 = view.Application()?.cast()?;
        let nothing = VARIANT::default();
        shell.ShellExecute(&BSTR::from(program.to_string_lossy().as_ref()), &VARIANT::from(options), &nothing, &nothing, &nothing)
    };
    if through_the_desktop().is_err() {
        let _ = Command::new(program).args(options.split_whitespace()).creation_flags(CREATE_NO_WINDOW.0).spawn();
    }
}

fn does_the_taskbar_hide() -> bool {
    let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut bar) as u32 & ABS_AUTOHIDE != 0 }
}

fn hide_the_taskbar(on: bool) {
    let state = windows::Win32::Foundation::LPARAM(if on { ABS_AUTOHIDE as isize } else { 0 });
    let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, lParam: state, ..Default::default() };
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut bar) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::*;

    #[test]
    #[ignore = "gives this process a registry of its own, which other tests must not share"]
    fn windows_knows_the_suite_and_forgets_it() {
        const OWN: PCWSTR = w!(r"Software\ksuite install test");
        let (home, mut own) = (Path::new(r"C:\Users\someone\AppData\Local\ksuite"), HKEY::default());
        unsafe {
            RegCreateKeyW(HKEY_CURRENT_USER, OWN, &mut own).ok().unwrap();
            RegOverridePredefKey(HKEY_CURRENT_USER, Some(own)).ok().unwrap();
        }
        let text = |key: &str, name: &str| registry::string(USER, key, name);
        set_text(RUN, "Other", "stays");
        enter(home, 5 << 20, true);
        let seen = (text(RUN, "kshell"), text(RUN, "kblur"), text(ENTRY, "UninstallString"), registry::number(USER, ENTRY, "EstimatedSize"));
        set_text(RUN, "kblur", r#""D:\elsewhere\kblur.exe""#);
        leave(home);
        let left = (text(RUN, "kshell"), text(RUN, "kblur"), text(ENTRY, "DisplayName"), text(RUN, "Other"));
        let gone = registry::values(USER, ENTRY).is_empty();
        unsafe {
            RegOverridePredefKey(HKEY_CURRENT_USER, None).ok().unwrap();
            RegDeleteTreeW(HKEY_CURRENT_USER, OWN).ok().unwrap();
        }
        let quoted = |name: &str| Some(format!("\"{}\"", home.join(name).display()));
        assert_eq!(seen, (quoted(BAR), quoted(BLUR), quoted("ksetup.exe").map(|path| path + " --uninstall"), Some(5 << 10)));
        assert_eq!(left, (None, Some(r#""D:\elsewhere\kblur.exe""#.into()), None, Some("stays".into())));
        assert!(gone);
    }
}
