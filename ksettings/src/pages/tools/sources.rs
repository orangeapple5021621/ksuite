//! Databases that programs reach by a name, instead of the "ODBC Data Source Administrator".

use super::{ask, complain, List};
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::worker;
use kit::registry::{forget, has, text, values, MACHINE, USER};
use std::ffi::c_void;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;

const FILE: &str = r"ODBC\ODBC.INI";
const NAMES: &str = "ODBC Data Sources";
const DRIVERS: &str = r"ODBC\ODBCINST.INI";
/// The commands of the installer that every driver answers with a window of its own.
const ADD: u16 = 1;
const CHANGE: u16 = 2;

static LIST: List = List::new();
static CHOSEN: Mutex<usize> = Mutex::new(0);

windows::core::link!("odbccp32.dll" "system" fn SQLConfigDataSourceW(window: HWND, request: u16, driver: PCWSTR, about: *const c_void) -> BOOL);

/// Where a kind of sources lies.
#[derive(Clone, Copy, PartialEq)]
struct Shelf {
    name: &'static str,
    title: &'static str,
    is_own: bool,
    software: &'static str,
}

const SHELVES: [Shelf; 3] = [
    Shelf { name: "own", title: "Only for you", is_own: true, software: "Software" },
    Shelf { name: "all", title: "For everybody on this PC", is_own: false, software: "SOFTWARE" },
    Shelf { name: "old", title: "For everybody, in programs of 32 bits", is_own: false, software: r"SOFTWARE\WOW6432Node" },
];

impl Shelf {
    fn root(&self) -> HKEY {
        if self.is_own { USER } else { MACHINE }
    }

    fn key(&self, inside: &str) -> String {
        format!(r"{}\{FILE}\{inside}", self.software)
    }

    fn sources(&self) -> Vec<(String, String)> {
        let names = self.key(NAMES);
        values(self.root(), &names).into_iter().filter(|name| !name.is_empty()).map(|name| (text(self.root(), &names, &name).unwrap_or_default(), name)).map(|(driver, name)| (name, driver)).collect()
    }
}

pub fn read() -> Vec<Group> {
    let drivers = drivers("SOFTWARE");
    let mut groups = vec![Group::new("", if drivers.is_empty() {
        vec![Row::value("\u{E968}", "There is no driver for databases", "").note("It comes with the database, or from its maker")]
    } else {
        let chosen = (*CHOSEN.lock().unwrap()).min(drivers.len() - 1);
        let driver = drivers[chosen].clone();
        vec![
            Row::pick("\u{E968}", "Kind of database", drivers, chosen, |at| *CHOSEN.lock().unwrap() = at),
            Row::button("\u{E710}", "Add a database for you", "Add", move || open(ADD, &driver, "")).note("The driver asks in a window of its own for what it needs"),
        ]
    })];
    for shelf in SHELVES {
        let rows: Vec<Row> = shelf.sources().into_iter().flat_map(|(name, driver)| rows(shelf, name, driver)).collect();
        groups.push(Group::new(shelf.title, rows));
    }
    if groups.iter().skip(1).all(|group| group.rows.is_empty()) {
        groups.push(Group::new("Databases", vec![Row::value("\u{E968}", "None yet", "").note("Most programs bring their own and need none here")]));
    }
    let old = self::drivers(r"SOFTWARE\WOW6432Node");
    if !old.is_empty() {
        groups.push(Group::new("Drivers for programs of 32 bits", old.into_iter().map(|name| Row::value("\u{E950}", name, "")).collect()));
    }
    groups
}

fn rows(shelf: Shelf, name: String, driver: String) -> Vec<Row> {
    LIST.entry(&format!("{} {name}", shelf.name), "\u{E968}", name.clone(), driver.clone(), || {
        let key = shelf.key(&name);
        let known = |value: &str| text(shelf.root(), &key, value).filter(|text| !text.is_empty());
        let mut rows: Vec<Row> = [("Server", "Where it is"), ("Database", "Its name there"), ("DBQ", "Its file")].into_iter()
            .filter_map(|(value, title)| Some(Row::value("", title, known(value)?))).collect();
        if shelf.is_own {
            let (name, driver) = (name.clone(), driver.clone());
            rows.push(Row::button("", "Change it", "Open", move || open(CHANGE, &driver, &name)));
        }
        let name = name.clone();
        rows.push(Row::careful("", "Remove it", "Remove", move || if shelf.is_own {
            remove(shelf, &name);
        } else {
            ask(&["forget database", shelf.name, &name]);
        }).note("Only its name goes, the database itself stays"));
        rows
    })
}

/// Drivers that are said to be installed.
fn drivers(software: &str) -> Vec<String> {
    let key = format!(r"{software}\{DRIVERS}\ODBC Drivers");
    let mut all: Vec<String> = values(MACHINE, &key).into_iter().filter(|name| !name.is_empty() && has(MACHINE, &format!(r"{software}\{DRIVERS}\{name}"))).collect();
    all.sort_by_key(|name| name.to_lowercase());
    all
}

/// The driver's window waits for the person, so it must not hold up the page.
fn open(request: u16, driver: &str, name: &str) {
    let window = unsafe { GetForegroundWindow() }.0 as usize;
    let (driver, about) = (HSTRING::from(driver), about(name));
    std::thread::spawn(move || {
        worker::prepare();
        let before = SHELVES[0].sources().len();
        let is_done = unsafe { SQLConfigDataSourceW(HWND(window as *mut c_void), request, PCWSTR(driver.as_ptr()), about.as_ptr().cast()) }.as_bool();
        // A closed window and one that never came give the same answer.
        if !is_done && request == ADD && SHELVES[0].sources().len() == before {
            complain("Nothing was added");
        }
        worker::load(Page::Sources);
    });
}

/// `DSN=name` with two ends, as the installer wants it.
fn about(name: &str) -> Vec<u16> {
    let line = if name.is_empty() { String::new() } else { format!("DSN={name}\0") };
    line.encode_utf16().chain([0, 0]).collect()
}

fn remove(shelf: Shelf, name: &str) -> bool {
    if !shelf.sources().iter().any(|(known, _)| known == name) || name.contains('\\') {
        return false;
    }
    if shelf.is_own {
        forget(&shelf.key(NAMES), name);
    } else {
        crate::admin::remove(&shelf.key(NAMES), name);
    }
    let _ = unsafe { RegDeleteTreeW(shelf.root(), &HSTRING::from(shelf.key(name))) };
    !shelf.sources().iter().any(|(known, _)| known == name)
}

/// This runs with administrator rights.
pub fn forget_for_all(shelf: &str, name: &str) -> bool {
    SHELVES.into_iter().find(|known| known.name == shelf && !known.is_own).is_some_and(|shelf| remove(shelf, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_is_listed_and_removed() {
        const NAME: &str = "K Suite test";
        let own = SHELVES[0];
        kit::registry::set_text(&own.key(NAMES), NAME, "SQL Server");
        kit::registry::set_text(&own.key(NAME), "Server", "localhost");
        assert!(own.sources().contains(&(NAME.into(), "SQL Server".into())));
        assert!(!remove(own, "another") && remove(own, NAME) && !has(USER, &own.key(NAME)));
        assert!(!forget_for_all("own", NAME) && !forget_for_all("anything", NAME));
    }

    #[test]
    fn the_line_for_the_driver_has_two_ends() {
        assert_eq!(String::from_utf16(&about("a b")).unwrap(), "DSN=a b\0\0\0");
        assert_eq!(about(""), [0, 0]);
    }
}
