//! Whether every driver is what its maker released, and a hard test for them, instead of `sigverif` and `verifier`.

use super::{ask, services, List};
use crate::admin::ending;
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use crate::worker;
use kit::registry::{number, string, text, MACHINE};
use std::sync::Mutex;

const MEMORY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
/// What `verifier` answers when it is done, and when the PC has to start anew for it.
const DONE: [i32; 2] = [0, 2];

static LIST: List = List::new();
static FOUND: Mutex<State> = Mutex::new(State::Unknown);

enum State {
    Unknown,
    Looking,
    /// How many there are, and those that nobody has signed.
    Seen(usize, Vec<Driver>),
}

struct Driver {
    device: String,
    file: String,
    maker: String,
}

pub fn read() -> Vec<Group> {
    let mut groups = vec![Group::new("Are they genuine?", signatures())];
    let tested = tested();
    let others = others();
    let mut rows = vec![if tested.is_empty() {
        Row::careful("\u{E9D9}", "Test drivers that are not from Microsoft", "Test them", || ask(&["test drivers", "on"]))
            .note("For a PC that crashes and nobody knows why. From the next start Windows watches them closely. If one makes a mistake, the PC stops with a blue screen that names it, and the test ends by itself")
    } else {
        Row::button("\u{E9D9}", "Drivers are being tested", "End the test", || ask(&["test drivers", "off"])).note(format!("{}. Counts from the next start, and slows the PC down a little", tested.join(", ")))
    }];
    rows.extend(others.iter().flat_map(|driver| {
        let note = if tested.iter().any(|name| name.eq_ignore_ascii_case(&driver.file)) { format!("{}  \u{B7}  is tested", driver.maker) } else { driver.maker.clone() };
        LIST.entry(&driver.file, "\u{E950}", driver.device.clone(), note, || vec![Row::value("", "File", driver.file.clone())])
    }));
    groups.push(Group::new("Do they make mistakes?", rows));
    groups
}

fn signatures() -> Vec<Row> {
    let look = || Row::button("\u{EB95}", "Look for drivers that nobody has signed", "Look", look);
    match &*FOUND.lock().unwrap() {
        State::Unknown => vec![look().note("A signature shows who made a driver, and that nobody has changed it since")],
        State::Looking => vec![Row::value("\u{EB95}", "Look for drivers that nobody has signed", "Looks\u{2026}")],
        State::Seen(all, strange) if strange.is_empty() => vec![look().note(format!("All {all} are signed"))],
        State::Seen(all, strange) => {
            let mut rows = vec![look().note(format!("{} of {all} are not signed", strange.len()))];
            rows.extend(strange.iter().map(|driver| Row::value("\u{E7BA}", driver.device.clone(), driver.file.clone()).note(driver.maker.clone())));
            rows
        }
    }
}

fn look() {
    *FOUND.lock().unwrap() = State::Looking;
    std::thread::spawn(|| {
        worker::prepare();
        let all = Directory::open(r"root\cimv2").and_then(|directory| directory.find("SELECT DeviceName, InfName, Manufacturer, DriverVersion, IsSigned FROM Win32_PnPSignedDriver")).unwrap_or_default();
        // Parts without a driver of their own are in the list, too.
        let real: Vec<_> = all.iter().filter(|driver| !driver.text("InfName").is_empty()).collect();
        let strange = real.iter().filter(|driver| !driver.is("IsSigned"));
        let strange = strange.map(|driver| Driver { device: driver.text("DeviceName"), file: driver.text("InfName"), maker: driver.text("Manufacturer") }).collect();
        *FOUND.lock().unwrap() = if real.is_empty() { State::Unknown } else { State::Seen(real.len(), strange) };
        worker::load(Page::Checks);
    });
}

/// Those that run and are not from Microsoft.
fn others() -> Vec<Driver> {
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let mut all: Vec<Driver> = services::running_drivers().into_iter().filter_map(|(name, title)| {
        let path = file_of(&windows, &name, string(MACHINE, &format!(r"SYSTEM\CurrentControlSet\Services\{name}"), "ImagePath"));
        let maker = kit::program::maker(&path).filter(|maker| !maker.starts_with("Microsoft"))?;
        let device = if title == name { kit::program::description(&path).unwrap_or(title) } else { title };
        Some(Driver { device, file: path.rsplit('\\').next()?.to_lowercase(), maker })
    }).collect();
    all.sort_by_key(|driver| driver.device.to_lowercase());
    all.dedup_by(|a, b| a.file == b.file);
    all
}

/// Windows writes the place of a driver in four ways, and leaves it out for the usual one.
fn file_of(windows: &str, name: &str, written: Option<String>) -> String {
    let written = written.filter(|path| !path.is_empty()).unwrap_or_else(|| format!(r"System32\drivers\{name}.sys"));
    let path = written.trim_matches('"').trim_start_matches(r"\??\");
    let inside = path.get(..12).filter(|start| start.eq_ignore_ascii_case(r"\SystemRoot\")).map_or(path, |start| &path[start.len()..]);
    if inside.contains(':') { inside.into() } else { format!(r"{windows}\{inside}") }
}

/// The drivers that Windows watches, or will watch after the next start.
fn tested() -> Vec<String> {
    let names = text(MACHINE, MEMORY, "VerifyDrivers").unwrap_or_default();
    if number(MACHINE, MEMORY, "VerifyDriverLevel").is_none_or(|level| level == 0) { Vec::new() } else { split(&names) }
}

fn split(names: &str) -> Vec<String> {
    names.split_whitespace().map(String::from).collect()
}

/// This runs with administrator rights.
pub fn set(what: &str) -> bool {
    match what {
        "on" => {
            worker::prepare();
            let files: Vec<String> = others().into_iter().map(|driver| driver.file).filter(|file| is_a_file(file)).collect();
            // A driver that fails at every start would otherwise keep the PC from ever starting again.
            let mut words = vec!["/standard", "/bootmode", "resetonunusualshutdown", "/driver"];
            words.extend(files.iter().map(String::as_str));
            !files.is_empty() && ending("verifier.exe", &words).is_some_and(|code| DONE.contains(&code))
        }
        "off" => ending("verifier.exe", &["/reset"]).is_some_and(|code| DONE.contains(&code)),
        _ => false,
    }
}

fn is_a_file(name: &str) -> bool {
    name.ends_with(".sys") && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_of_drivers_are_passed_on() {
        assert!(is_a_file("nvlddmkm.sys") && is_a_file("rt640x64.sys"));
        assert!(!is_a_file("/reset") && !is_a_file("a b.sys") && !is_a_file("*") && !is_a_file("a.exe"));
        assert_eq!(split(" a.sys  b.sys"), ["a.sys", "b.sys"]);
        assert!(!set("anything"));
    }

    #[test]
    fn a_driver_is_found_however_it_is_written() {
        let of = |written: Option<&str>| file_of(r"C:\Windows", "abc", written.map(String::from));
        for written in [r"\SystemRoot\System32\drivers\abc.sys", r"\systemroot\System32\drivers\abc.sys", r"System32\drivers\abc.sys", r"\??\C:\Windows\System32\drivers\abc.sys"] {
            assert_eq!(of(Some(written)), r"C:\Windows\System32\drivers\abc.sys");
        }
        assert_eq!(of(None), r"C:\Windows\System32\drivers\abc.sys");
        assert_eq!(of(Some(r"\??\D:\Game\x.sys")), r"D:\Game\x.sys");
    }

    #[test]
    fn drivers_of_others_are_found() {
        assert!(others().iter().all(|driver| is_a_file(&driver.file) && !driver.maker.is_empty()));
    }
}
