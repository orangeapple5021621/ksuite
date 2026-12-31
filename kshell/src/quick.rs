//! What the Windows key does together with some other keys: the programs pinned in Start by their number, the next
//! language, and Win+X, a menu of what has to do with the PC itself.

use crate::apps::{self, Library};
use crate::running::{self, Task};
use crate::{keys, spawn};
use kit::popup::{self, Item};
use kit::window::{monitor_at_cursor, switch_to};
use kit::{Canvas, Event, View, Win};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Goes to the pinned program with this number, counted from 0, or starts it. If it is in front already, its next
/// window comes, and a single one is put away.
pub fn program(number: usize) {
    let library = Library::load();
    let Some(app) = library.pinned().get(number).map(|app| &library.apps[*app]) else { return };
    let file = file_of(&app.path);
    let windows: Vec<Task> = running::list().into_iter().filter(|task| belongs(task, &app.path, &file)).collect();
    match &windows[..] {
        [] => spawn(&["--open", &app.path, "open"]),
        [only] if running::is_in_front(only) => _ = unsafe { PostMessageW(Some(only.window), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0)) },
        [first, .., last] if running::is_in_front(first) => switch_to(last.window),
        [first, ..] => switch_to(first.window),
    }
}

fn belongs(task: &Task, path: &str, file: &str) -> bool {
    let is_same = |known: &str| known.eq_ignore_ascii_case(path) || known.eq_ignore_ascii_case(file);
    is_same(&task.program) || is_same(&unsafe { running::store_app(task.window) })
}

/// The file of a pinned program, which Windows may only know by an id or beside a folder of its own.
fn file_of(path: &str) -> String {
    let within = || {
        let (folder, rest) = path.split_once('\\').filter(|(folder, _)| folder.starts_with('{'))?;
        let folder = GUID::try_from(folder.trim_matches(['{', '}'])).ok()?;
        unsafe {
            let place = SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None).ok()?;
            let text = place.to_string().ok();
            CoTaskMemFree(Some(place.0 as *const _));
            text.map(|folder| format!("{folder}\\{rest}"))
        }
    };
    apps::own_version(path).or_else(within).unwrap_or_else(|| path.into())
}

/// Win+Space: the window in front types in the next language.
pub fn next_language() {
    const FORWARD: usize = 2;
    let _ = unsafe { PostMessageW(Some(GetForegroundWindow()), WM_INPUTLANGCHANGEREQUEST, WPARAM(FORWARD), LPARAM(0)) };
}

/// Holds the keyboard while the menu is open; nothing of it is seen.
struct Holder;

impl View for Holder {
    fn event(&mut self, _: Win, _: Event) {}

    fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
        false
    }
}

/// Pages of Settings in the menu, by their number in it.
const PAGES: [(&str, &str, &str); 9] = [
    ("Installed apps", "\u{E71D}", "apps"),
    ("On the go", "\u{E7F8}", "mobile"),
    ("Power", "\u{E945}", "power"),
    ("Events", "\u{E7BA}", "events"),
    ("This PC", "\u{E977}", "about"),
    ("Devices and drivers", "\u{E950}", "drivers"),
    ("Network", "\u{E774}", "network"),
    ("Disks", "\u{EDA2}", "disks"),
    ("Tools", "\u{E90F}", "tools"),
];
const TERMINAL: u32 = 20;
const TERMINAL_AS_ADMIN: u32 = 21;
const TASKS: u32 = 22;
const SETTINGS: u32 = 23;
const FILES: u32 = 24;
const SEARCH: u32 = 25;
const RUN: u32 = 26;
const DESKTOP: u32 = 27;
const POWER: u32 = 30;
/// How far the menu keeps away from the edges.
const GAP: i32 = 8;

/// `--links`: the menu of Win+X, at the upper left where the bar begins.
pub fn show() {
    kit::window::init();
    kit::settings::Settings::load();
    let Ok(holder) = Win::overlay("kshell links", WINDOW_EX_STYLE(0), Box::new(Holder)) else { return };
    let area = monitor_at_cursor();
    let at = POINT { x: area.x as i32 + GAP, y: area.y as i32 + GAP };
    let front = unsafe { GetForegroundWindow() };
    holder.place(at.x, at.y, 1, 1);
    holder.show(SW_SHOWNOACTIVATE);
    holder.focus();
    let picked = popup::show(holder, at, entries());
    switch_to(front);
    holder.hide();
    match picked {
        Some(id) if id >= POWER => crate::system::power(apps::POWER[(id - POWER) as usize].1.trim_start_matches("power:")),
        Some(id) => open(id),
        None => {}
    }
}

fn entries() -> Vec<Item> {
    let entry = |id, name: &str, glyph| Item::new(id, name).glyph(glyph);
    let mut all: Vec<Item> = (1..).zip(PAGES).map(|(id, (name, glyph, _))| entry(id, name, glyph)).collect();
    let power = (POWER..).zip(apps::POWER).map(|(id, (name, _, glyph, _))| entry(id, name, glyph)).collect();
    all.extend([
        entry(TERMINAL, "Terminal", "\u{E756}"),
        entry(TERMINAL_AS_ADMIN, "Terminal as administrator", "\u{E7EF}"),
        Item::line(),
        entry(TASKS, "Task Manager", "\u{E9D9}").keys("Ctrl+Shift+Esc"),
        entry(SETTINGS, "Settings", "\u{E713}").keys("Win+I"),
        entry(FILES, "Files", "\u{E8B7}").keys("Win+E"),
        entry(SEARCH, "Search", "\u{E721}").keys("Win+S"),
        entry(RUN, "Run", "\u{E768}").keys("Win+R"),
        Item::line(),
        entry(0, "Shut down or sign out", "\u{E7E8}").with(power),
        entry(DESKTOP, "Desktop", "\u{E7F4}").keys("Win+D"),
    ]);
    all
}

fn open(id: u32) {
    let ours = |program: &str, words: &str, verb: &str| _ = kit::sibling(program).map(|program| apps::execute_with(&program, words, verb));
    match id {
        TERMINAL => ours("kterm.exe", "", "open"),
        TERMINAL_AS_ADMIN => ours("kterm.exe", "", "runas"),
        TASKS => ours("ktask.exe", "", "open"),
        SETTINGS => ours("ksettings.exe", "", "open"),
        FILES => ours("kfiles.exe", "", "open"),
        SEARCH => crate::tell_running(keys::TAPPED, 0),
        RUN => spawn(&["--command"]),
        DESKTOP => crate::tell_running(keys::DESKTOP, 0),
        page => ours("ksettings.exe", PAGES[page as usize - 1].2, "open"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pin_leads_to_its_file() {
        let system = std::env::var("SystemRoot").unwrap() + "\\System32\\msra.exe";
        assert!(file_of("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\msra.exe").eq_ignore_ascii_case(&system));
        assert_eq!(file_of("C:\\a\\b.exe"), "C:\\a\\b.exe");
        assert_eq!(file_of("Some.Store.App!App"), "Some.Store.App!App");
    }

    #[test]
    fn windows_are_told_apart_by_their_program() {
        let task = Task::sample("A".into(), "C:\\Programs\\A.exe".into());
        assert!(belongs(&task, "some id", "c:\\programs\\a.exe") && belongs(&task, "C:\\Programs\\A.exe", "") && !belongs(&task, "b", "b"));
    }
}
