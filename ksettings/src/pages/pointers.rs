//! The mouse pointer: whole sets of pointers, single ones, its size and what it does.

use super::mouse::{get, give};
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, set_text, string, values, MACHINE, USER};
use std::path::Path;
use windows::core::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const POINTERS: &str = r"Control Panel\Cursors";
const OWN: &str = r"Control Panel\Cursors\Schemes";
const ALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Control Panel\Cursors\Schemes";
/// In the order in which a set lists them.
pub const PARTS: [(&str, &str); 17] = [
    ("Arrow", "Arrow"),
    ("Help", "Help"),
    ("AppStarting", "Working in the background"),
    ("Wait", "Busy"),
    ("Crosshair", "Cross"),
    ("IBeam", "Text"),
    ("NWPen", "Pen"),
    ("No", "Not possible"),
    ("SizeNS", "Up and down"),
    ("SizeWE", "Left and right"),
    ("SizeNWSE", "Corner, falling"),
    ("SizeNESW", "Corner, rising"),
    ("SizeAll", "Move"),
    ("UpArrow", "Another choice"),
    ("Hand", "Link"),
    ("Pin", "Place"),
    ("Person", "Person"),
];
const TAKES_NEW_SIZE: u32 = 0x2029;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Set {
    pub name: String,
    pub files: Vec<String>,
}

pub fn read() -> Vec<Group> {
    let now = now().files;
    let mut sets = sets();
    let same = |set: &Set| set.files.iter().zip(&now).all(|(a, b)| full(a).eq_ignore_ascii_case(&full(b)));
    let chosen = sets.iter().position(same).unwrap_or_else(|| {
        sets.push(Set { name: "Your own mix".into(), files: now.clone() });
        sets.len() - 1
    });
    let names = sets.iter().map(|set| set.name.clone()).collect();
    let size = number(USER, POINTERS, "CursorBaseSize").unwrap_or(32).clamp(32, 256);
    let mut rows = vec![
        Row::pick("\u{E8B0}", "Set", names, chosen, move |i| wear(&sets[i])),
        Row::level("\u{E8B0}", "Size", (size - 32) as f32 / 224.0, |at| format!("{:.0}", 1.0 + (at * 14.0).round()), |at| {
            let size = 32 + (at * 14.0).round() as u32 * 16;
            set_number(POINTERS, "CursorBaseSize", size);
            give(SYSTEM_PARAMETERS_INFO_ACTION(TAKES_NEW_SIZE), 0, size as usize);
        }),
        Row::switch("", "Leaves a trail", get::<u32>(SPI_GETMOUSETRAILS) > 1, |on| give(SPI_SETMOUSETRAILS, if on { 7 } else { 0 }, 0)),
        Row::switch("", "Hides while you type", get::<BOOL>(SPI_GETMOUSEVANISH).as_bool(), |on| give(SPI_SETMOUSEVANISH, 0, on as usize)),
        Row::switch("", "Ctrl shows where it is", get::<BOOL>(SPI_GETMOUSESONAR).as_bool(), |on| give(SPI_SETMOUSESONAR, 0, on as usize)),
        Row::switch("", "Jumps to the main button of a new window", get::<BOOL>(SPI_GETSNAPTODEFBUTTON).as_bool(), |on| give(SPI_SETSNAPTODEFBUTTON, on as u32, 0)),
    ];
    let (first, second): (Vec<Row>, Vec<Row>) = (rows.drain(..2).collect(), rows);
    let single = PARTS.iter().zip(&now).map(|((part, name), file)| {
        let shown = Path::new(file).file_name().map_or("As Windows has it".into(), |name| name.to_string_lossy().into_owned());
        Row::button("", *name, "Change\u{2026}", move || if let Some(file) = crate::picker::ask(crate::picker::POINTERS) {
            set_text(POINTERS, part, &file);
            reload();
        }).note(shown)
    });
    vec![Group::new("", first), Group::new("What it does", second), Group::new("One by one", single.collect())]
}

pub fn now() -> Set {
    let files = PARTS.iter().map(|(part, _)| string(USER, POINTERS, part).unwrap_or_default()).collect();
    Set { name: string(USER, POINTERS, "").unwrap_or_default(), files }
}

fn sets() -> Vec<Set> {
    let read = |root, key: &str| values(root, key).into_iter().filter_map(|name| Some(Set { files: files(&string(root, key, &name)?), name })).collect::<Vec<_>>();
    let mut all = read(MACHINE, ALL);
    all.sort_by_key(|set| set.name.to_lowercase());
    all.insert(0, Set { name: "The plain ones".into(), files: files("") });
    all.extend(read(USER, OWN).into_iter().filter(|set| !set.name.is_empty()));
    all
}

/// One place for each part; what a set leaves out stays empty.
fn files(list: &str) -> Vec<String> {
    let mut files: Vec<String> = list.split(',').map(|file| file.trim().to_string()).take(PARTS.len()).collect();
    files.resize(PARTS.len(), String::new());
    files
}

fn full(file: &str) -> String {
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let lower = file.to_lowercase();
    ["%systemroot%", "%windir%"].iter().find_map(|name| lower.strip_prefix(name)).map_or(file.to_string(), |rest| format!("{windows}{rest}"))
}

pub fn wear(set: &Set) {
    for ((part, _), file) in PARTS.iter().zip(&set.files) {
        set_text(POINTERS, part, file);
    }
    set_text(POINTERS, "", &set.name);
    reload();
}

fn reload() {
    give(SPI_SETCURSORS, 0, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_are_read() {
        let set = files("a.cur,, %SystemRoot%\\b.ani ,c.cur,d,e,f,g,h,i,j,k,l,m,n,o,p,@main.cpl,-1");
        assert_eq!((set.len(), set[0].as_str(), set[1].as_str(), set[2].as_str(), set[16].as_str()), (17, "a.cur", "", r"%SystemRoot%\b.ani", "p"));
        assert!(full(&set[2]).to_lowercase().ends_with(r"windows\b.ani") && files("").iter().all(String::is_empty));
        assert!(sets().iter().any(|set| set.name.contains("Aero")));
    }
}
