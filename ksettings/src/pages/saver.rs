//! Screen savers, instead of the old "Screen Saver Settings".

use crate::rows::Row;
use kit::registry::{forget, set_text, text, USER};
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::*;
use windows::Win32::Foundation::{FreeLibrary, HINSTANCE};
use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_AS_DATAFILE};
use windows::Win32::UI::WindowsAndMessaging::*;

const DESKTOP: &str = r"Control Panel\Desktop";
const CHOSEN: &str = "SCRNSAVE.EXE";
const MINUTES: [u32; 9] = [1, 2, 3, 5, 10, 15, 20, 30, 60];
/// Every screen saver says its name with this text.
const NAME: u32 = 1;

pub fn read() -> Vec<Row> {
    let (mut all, now) = (installed(), chosen());
    all.extend(now.clone().filter(|now| !all.iter().any(|known| is_same(known, now))));
    let at = now.as_ref().and_then(|now| all.iter().position(|known| is_same(known, now))).map_or(0, |at| at + 1);
    let names = std::iter::once("None".into()).chain(all.iter().map(|file| name(file))).collect();
    let mut rows = vec![Row::pick("\u{E7F4}", "Screen saver", names, at, move |i| choose(i.checked_sub(1).map(|i| all[i].as_path())))];
    let Some(now) = now else { return rows };
    let after = asked(SPI_GETSCREENSAVETIMEOUT) / 60;
    let mut minutes = MINUTES.to_vec();
    if !minutes.contains(&after) {
        minutes.push(after);
        minutes.sort();
    }
    let options = minutes.iter().map(|minutes| if *minutes == 1 { "1 minute".into() } else { format!("{minutes} minutes") }).collect();
    let (shown, own) = (now.clone(), now);
    rows.extend([
        Row::pick("", "Comes after", options, minutes.iter().position(|minutes| *minutes == after).unwrap_or(0), move |i| tell(SPI_SETSCREENSAVETIMEOUT, minutes[i] * 60)),
        Row::switch("", "Asks for your password afterwards", asked(SPI_GETSCREENSAVESECURE) != 0, |on| tell(SPI_SETSCREENSAVESECURE, on as u32)),
        Row::button("", "How it looks", "Try it", move || start(&shown, "/s")).note("Move the mouse to end it"),
        Row::button("", "Its own settings", "Open", move || start(&own, "/c")).note("Some have none"),
    ]);
    rows
}

/// Those that Windows and other programs have put where screen savers belong.
fn installed() -> Vec<PathBuf> {
    let folder = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join("System32");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut all: Vec<PathBuf> = files.filter(|file| file.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("scr"))).collect();
    all.sort_by_key(|file| name(file).to_lowercase());
    all
}

/// Windows writes some with short names, so only the last part counts.
fn is_same(one: &Path, other: &Path) -> bool {
    let last = |file: &Path| file.file_name().map(|name| name.to_string_lossy().to_lowercase());
    last(one) == last(other)
}

pub fn chosen() -> Option<PathBuf> {
    text(USER, DESKTOP, CHOSEN).filter(|file| !file.is_empty()).map(PathBuf::from)
}

pub fn choose(file: Option<&Path>) {
    match file {
        Some(file) => set_text(DESKTOP, CHOSEN, &file.to_string_lossy()),
        None => forget(DESKTOP, CHOSEN),
    }
    tell(SPI_SETSCREENSAVEACTIVE, file.is_some() as u32);
}

/// Only what is installed already. A file from elsewhere may not bring a program with it.
pub fn known(file: &str) -> Option<PathBuf> {
    installed().into_iter().find(|known| is_same(known, Path::new(file)))
}

fn name(file: &Path) -> String {
    said(file).unwrap_or_else(|| file.file_stem().unwrap_or_default().to_string_lossy().into_owned())
}

fn said(file: &Path) -> Option<String> {
    let mut words = [0u16; 128];
    let long = unsafe {
        let module = LoadLibraryExW(&HSTRING::from(file), None, LOAD_LIBRARY_AS_DATAFILE).ok()?;
        let long = LoadStringW(Some(HINSTANCE(module.0)), NAME, PWSTR(words.as_mut_ptr()), words.len() as i32);
        let _ = FreeLibrary(module);
        long
    };
    Some(String::from_utf16_lossy(&words[..long.max(0) as usize])).filter(|name| !name.trim().is_empty())
}

fn asked(what: SYSTEM_PARAMETERS_INFO_ACTION) -> u32 {
    let mut value = 0u32;
    let _ = unsafe { SystemParametersInfoW(what, 0, Some((&mut value as *mut u32).cast()), Default::default()) };
    value
}

fn tell(what: SYSTEM_PARAMETERS_INFO_ACTION, value: u32) {
    let _ = unsafe { SystemParametersInfoW(what, value, None, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
}

fn start(file: &Path, how: &str) {
    let _ = Command::new(file).arg(how).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screen_savers_have_names() {
        let all = installed();
        assert!(all.iter().all(|file| !name(file).is_empty()));
        assert!(is_same(Path::new(r"C:\WINDOWS\system32\Bubbles.scr"), Path::new("bubbles.SCR")) && known(r"C:\Users\x\virus.scr").is_none());
    }

    #[test]
    #[ignore = "changes the screen saver of this PC"]
    fn a_screen_saver_is_chosen() {
        let (was, first) = (chosen(), installed().remove(0));
        choose(Some(&first));
        tell(SPI_SETSCREENSAVETIMEOUT, 600);
        tell(SPI_SETSCREENSAVESECURE, 1);
        assert_eq!((chosen(), asked(SPI_GETSCREENSAVEACTIVE), asked(SPI_GETSCREENSAVETIMEOUT), asked(SPI_GETSCREENSAVESECURE)), (Some(first), 1, 600, 1));
        tell(SPI_SETSCREENSAVESECURE, 0);
        choose(was.as_deref());
        assert_eq!((chosen(), asked(SPI_GETSCREENSAVEACTIVE)), (was.clone(), was.is_some() as u32));
    }
}
