//! Kcord without the rest of the suite. Windows 10 gets only that, because the rest stands in for what Windows 11 has.

use crate::install::{self, Outcome, Say, ENTRY};
use crate::{cord, files, notice, running};
use crate::bundle::Bundle;
use kit::registry::{number, set_number, string, MACHINE, USER};
use std::io::Result;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{Interface, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

pub const NAME: &str = "Kcord";
pub const CORD: &str = "kcord.exe";
const ENGINE: &str = "Tangerine";
const WINDOWS_11: u32 = 22000;
/// Tangerine's engine is not made for anything older.
const OLDEST: u32 = 17763;
/// Is 1 where nothing but Kcord was installed.
const MARK: &str = "Alone";
/// Is 1 where the engine had kept nothing before Kcord came, so all that it keeps goes with Kcord.
const NEW_ENGINE: &str = "NewEngine";

fn build() -> Option<u32> {
    string(MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")?.parse().ok()
}

/// Whether Kcord is all that this Windows can have.
pub fn is_all() -> bool {
    build().is_some_and(|build| build < WINDOWS_11)
}

pub fn is_too_old() -> bool {
    build().is_some_and(|build| build < OLDEST)
}

/// Stays true when Windows itself becomes a newer one: the rest only comes if somebody opens the installer.
pub fn is_installed() -> bool {
    number(USER, ENTRY, MARK) == Some(1)
}

/// The suite has come, so Kcord is not alone anymore.
pub fn forget() {
    if is_installed() {
        [MARK, NEW_ENGINE].iter().for_each(|name| kit::registry::forget(ENTRY, name));
        let _ = std::fs::remove_file(shortcut());
    }
}

fn brings(name: &str) -> bool {
    [CORD, "ksetup.exe", "Licences.txt"].contains(&name) || [r"Tangerine\", r"Kcord plugins\"].iter().any(|folder| name.replace('/', r"\").starts_with(folder))
}

pub fn install(bundle: &Bundle, say: Say) -> Result<bool> {
    let (is_new, home) = (!install::is_installed(), kit::settings::folder());
    let fresh = install::unpack(bundle, &home, &brings, say)?;
    while cord::is_busy() {
        say(0.45, "Please end your call in Kcord to go on");
        std::thread::sleep(Duration::from_millis(300));
    }
    let before = cord::end();
    install::wait_until_closed(&home.join(ENGINE), &|text| say(0.45, text));
    if is_new && !engine_home().exists() {
        set_number(ENTRY, NEW_ENGINE, 1);
    }
    say(0.6, "Copying");
    let done = exchange(bundle, &home, &fresh, &home.join(files::OLD)).map(files::Exchange::settle);
    let _ = std::fs::remove_dir_all(&fresh);
    if done.is_ok() {
        enter(bundle, &home)?;
        if is_new && install::likes_dark() {
            kit::settings::change("mode", "dark");
        }
    }
    say(0.97, "Starting");
    match &before {
        Some(cord) => bring_back(cord),
        None => install::start_with(&home.join(CORD), ""),
    }
    done.map(|_| {
        say(1.0, "");
        true
    })
}

/// Exchanges the files without a window. Kcord ends for a moment, unless somebody is in a call.
pub fn renew(bundle: &Bundle) -> Outcome {
    let home = kit::settings::folder();
    let Ok(fresh) = install::unpack(bundle, &home, &brings, &|_, _| ()) else { return Outcome::Failed };
    // Unpacking takes a while.
    let outcome = if cord::is_busy() { Outcome::InTheWay } else { swap(bundle, &home, &fresh) };
    let _ = std::fs::remove_dir_all(&fresh);
    outcome
}

fn swap(bundle: &Bundle, home: &Path, fresh: &Path) -> Outcome {
    let before = cord::end();
    let outcome = match install::has_the_engine_ended(home).then(|| exchange(bundle, home, fresh, &home.join(install::UPDATE).join(install::BEFORE))) {
        None => Outcome::InTheWay,
        Some(Err(_)) => Outcome::Failed,
        Some(Ok(exchange)) => {
            exchange.settle();
            enter(bundle, home).map_or(Outcome::Failed, |_| Outcome::Done)
        }
    };
    before.iter().for_each(bring_back);
    outcome
}

fn bring_back(cord: &cord::Cord) {
    let (path, how) = cord.back();
    install::start_with(path, how);
}

fn exchange(bundle: &Bundle, home: &Path, fresh: &Path, old: &Path) -> Result<files::Exchange> {
    let names: Vec<String> = bundle.names().filter(|name| brings(name)).map(String::from).collect();
    files::exchange(fresh, home, old, &names)
}

fn enter(bundle: &Bundle, home: &Path) -> Result<()> {
    install::list(home, NAME, bundle.size_of(&brings));
    set_number(ENTRY, MARK, 1);
    Ok(link(&home.join(CORD))?)
}

/// Where the engine keeps what belongs to the person.
fn engine_home() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Tangerine")
}

fn shortcut() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Kcord.lnk")
}

/// Puts Kcord into the Start menu.
fn link(program: &Path) -> windows::core::Result<()> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        link.SetPath(&HSTRING::from(program.as_os_str()))?;
        link.SetWorkingDirectory(&HSTRING::from(program.parent().unwrap_or(program).as_os_str()))?;
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_os_str()), true)
    }
}

pub fn remove(say: Say) -> Result<bool> {
    let home = kit::settings::folder();
    say(0.2, "Removing Kcord");
    cord::end();
    install::wait_until_closed(&home, &|text| say(0.2, text));
    install::run(&home, CORD, &["--forget"]);
    say(0.6, "Removing Kcord");
    running::below(&home).iter().for_each(running::Program::end);
    // Somebody may have used the engine as a browser all the same.
    if number(USER, ENTRY, NEW_ENGINE) == Some(1) && !engine_home().join(r"User Data\Default\Bookmarks").exists() {
        let _ = std::fs::remove_dir_all(engine_home());
    }
    notice::leave();
    install::leave(&home);
    let _ = std::fs::remove_file(shortcut());
    let _ = std::fs::remove_file(home.join("settings.txt"));
    let _ = std::fs::remove_dir_all(home.join(install::UPDATE));
    files::take_away(&home);
    say(1.0, "");
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_kcord_needs_comes_along() {
        assert!(["kcord.exe", "ksetup.exe", r"Tangerine\libcef.dll", "Tangerine/locales/de.pak", r"Kcord plugins\example.dll"].into_iter().all(brings));
        assert!(!["kshell.exe", "kblur.exe", "kfiles.exe", r"Pointers\arrow.cur", "Tangerine.txt"].into_iter().any(brings));
    }
}
