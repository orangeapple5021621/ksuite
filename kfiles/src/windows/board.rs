//! The desktop without Explorer: the icons on it, and everything that can be done with them.

use crate::folder::{self, By, Entry};
use crate::icons::Icons;
use crate::native::desk::{self, Looks, Outcome, Wish};
use crate::native::reception::Reception;
use crate::native::screens::Sign;
use crate::native::seats::{Seat, Seats};
use crate::native::shell::{self, Picked, SharedDrops};
use crate::native::watch::Watch;
use crate::native::{bin, ground, kinds};
use crate::view::{draw_band, in_two_lines};
use crate::work;
use kit::canvas::rgba;
use kit::window::{key_down, later, modal};
use kit::{theme, Align, Button, Canvas, Event, Input, Rect, Shuffle, Spot, Style, Text, View, Win};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Profile, FOLDERID_PublicDesktop};
use windows::Win32::UI::WindowsAndMessaging::*;

const START: u32 = WM_APP + 1;
const PICTURES: u32 = WM_APP + 2;
const CHANGED: u32 = WM_APP + 3;
const PICKED: u32 = WM_APP + 4;
const MOVED: u32 = WM_APP + 5;
const BIN: u32 = WM_APP + 6;
const KINDS: u32 = WM_APP + 8;
/// The menu of the desktop itself is wanted at this place on the screen.
pub const MENU: u32 = WM_APP + 7;
/// Goes off when the Recycle Bin has settled after a change.
const SETTLED: usize = 1;

const LABEL: Style = Style::ui(12.5, 400);
const LINE: f32 = 16.0;
const EDGE: f32 = 10.0;
/// How long after a drop new files still belong to it.
const LANDS: Duration = Duration::from_secs(60);

thread_local! {
    static ENDED: Cell<Option<Ended>> = const { Cell::new(None) };
}

/// How a menu ended.
enum Ended {
    Open,
    Rename,
    Wish(Wish),
    Made(PathBuf),
}

/// What is on the desktop without being a file there.
struct Special {
    class: &'static str,
    name: &'static str,
    shown: bool,
}

pub const THIS_PC: &str = "{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
const OWN_FILES: &str = "{59031A47-3F72-44A7-89C5-5595FE6B30EE}";
const SPECIALS: [Special; 3] = [
    Special { class: THIS_PC, name: "This PC", shown: false },
    Special { class: OWN_FILES, name: "My files", shown: false },
    Special { class: bin::ID, name: "Recycle Bin", shown: true },
];

fn specials() -> Vec<Entry> {
    // Windows' own setting for these icons.
    const HIDDEN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel";
    let is_shown = |special: &&Special| kit::registry::number(HKEY_CURRENT_USER, HIDDEN, special.class).map_or(special.shown, |hidden| hidden == 0);
    let entry = |special: &Special| Entry {
        name: special.name.into(),
        path: format!("::{}", special.class).into(),
        folder: true,
        size: 0,
        // A bin with something in it looks different.
        modified: (special.class == bin::ID && bin::is_filled()) as u64,
        attributes: FILE_ATTRIBUTE_READONLY.0,
        within: None,
    };
    SPECIALS.iter().filter(is_shown).map(entry).collect()
}

pub fn is_special(path: &Path) -> bool {
    path.to_string_lossy().starts_with("::")
}

/// What Files is to show for it.
pub fn place_behind(path: &Path) -> PathBuf {
    match path.to_string_lossy().trim_start_matches("::") {
        bin::ID => bin::PLACE.into(),
        THIS_PC => crate::view::first_folder(),
        OWN_FILES => shell::known_folder(&FOLDERID_Profile).unwrap_or_default(),
        _ => path.into(),
    }
}

struct Press {
    at: (f32, f32),
    on: Option<usize>,
    /// It was chosen already: letting go without a drag leaves only this one.
    alone: bool,
    before: HashSet<PathBuf>,
}

struct Naming {
    path: PathBuf,
    input: Input,
    /// The ending that shortcuts keep without showing it.
    ending: String,
}

pub struct Board {
    text: Text,
    icons: Icons,
    labels: HashMap<String, [String; 2]>,
    folders: Vec<PathBuf>,
    watches: Vec<Watch>,
    bin: Vec<Watch>,
    seats: Seats,
    entries: Vec<Entry>,
    at: Vec<Seat>,
    size: (f32, f32),
    chosen: HashSet<PathBuf>,
    cursor: usize,
    over: Option<usize>,
    press: Option<Press>,
    /// Where the icons were taken that are being dragged.
    grabbed: (f32, f32),
    band: Option<Rect>,
    naming: Option<Naming>,
    /// Something new or renamed, and whether it still needs a name.
    expected: Option<(PathBuf, bool)>,
    landing: Option<Seat>,
    cut: Vec<PathBuf>,
    typed: (String, Instant),
    shuffle: Shuffle,
    drops: SharedDrops,
}

/// `--desktop`: runs until the user signs out.
pub fn run() {
    let is_first = unsafe { CreateMutexW(None, false, w!("Local\\ksuite desktop")).is_ok_and(|_| GetLastError() != ERROR_ALREADY_EXISTS) };
    if !is_first {
        return;
    }
    let drops = SharedDrops::default();
    let Ok(win) = Win::backdrop("Desktop", Box::new(Board::new(drops.clone()))) else { return };
    let _ = ground::lay(win);
    lay(win);
    win.tell(Event::User(START, 0, 0));
    shell::accept_drops(win, drops);
    win.show(SW_SHOWNOACTIVATE);
    let _reception = Reception::new(win);
    let _sign = Sign::new();
    crate::native::alone::watch();
    kit::window::trim_memory();
    kit::window::run();
}

/// `--learn-desktop`: remembers where Explorer has the icons, so they stay there when it goes.
pub fn learn() {
    let (Some(found), Some(free)) = (desk::arrangement(), free_area()) else { return };
    let (_, scale) = kit::window::screen_at(POINT { x: free.left, y: free.top }, true);
    let mut seats = Seats::default();
    (seats.side, seats.arranged, seats.shown) = (found.side, found.arranged, found.shown);
    let size = ((free.right - free.left) as f32 / scale, (free.bottom - free.top) as f32 / scale);
    let ((wide, high), grid) = (cell(seats.side), grid(seats.side, size));
    let seat = |(path, at): (PathBuf, POINT)| {
        let special = SPECIALS.iter().find(|special| path.to_string_lossy().eq_ignore_ascii_case(&format!("::{}", special.class)));
        let name = special.map_or_else(|| path.file_name().unwrap_or_default().to_string_lossy().into_owned(), |special| special.name.into());
        let (x, y) = ((at.x - free.left) as f32 / scale - EDGE, (at.y - free.top) as f32 / scale - EDGE);
        (name, ((x / wide).round() as i32, (y / high).round() as i32))
    };
    seats.adopt(found.places.into_iter().map(seat).collect(), grid);
    seats.save();
}

fn cell(side: i32) -> (f32, f32) {
    let side = side as f32;
    (side.max(48.0) + 38.0, side + 2.0 * LINE + 24.0)
}

/// How many columns and rows fit.
fn grid(side: i32, size: (f32, f32)) -> Seat {
    let (w, h) = cell(side);
    ((((size.0 - 2.0 * EDGE) / w) as i32).max(1), (((size.1 - 2.0 * EDGE) / h) as i32).max(1))
}

fn free_area() -> Option<RECT> {
    let mut free = RECT::default();
    unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, Some((&raw mut free).cast()), Default::default()) }.ok().map(|_| free)
}

/// Over the part of the main screen that no bar takes. A window over all of it would look like a game to others.
fn lay(win: Win) {
    if let Some(free) = free_area() {
        win.place(free.left, free.top, free.right - free.left, free.bottom - free.top);
    }
}

impl Board {
    fn new(drops: SharedDrops) -> Self {
        let own = shell::desktop();
        (drops.borrow_mut().here, drops.borrow_mut().seats) = (own.clone(), Some(MOVED));
        let folders = std::iter::once(own).chain(shell::known_folder(&FOLDERID_PublicDesktop)).collect();
        Self {
            text: Text::new(),
            icons: Icons::default(),
            labels: HashMap::new(),
            folders,
            watches: Vec::new(),
            bin: Vec::new(),
            seats: Seats::load(),
            entries: Vec::new(),
            at: Vec::new(),
            size: (0.0, 0.0),
            chosen: HashSet::new(),
            cursor: 0,
            over: None,
            press: None,
            grabbed: (0.0, 0.0),
            band: None,
            naming: None,
            expected: None,
            landing: None,
            cut: Vec::new(),
            typed: (String::new(), Instant::now()),
            shuffle: Shuffle::default(),
            drops,
        }
    }

    fn cell(&self) -> (f32, f32) {
        cell(self.seats.side)
    }

    fn grid(&self) -> Seat {
        grid(self.seats.side, self.size)
    }

    fn seat_at(&self, x: f32, y: f32) -> Seat {
        let ((w, h), (columns, rows)) = (self.cell(), self.grid());
        ((((x - EDGE) / w) as i32).clamp(0, columns - 1), (((y - EDGE) / h) as i32).clamp(0, rows - 1))
    }

    fn body(&self, i: usize) -> Rect {
        let ((w, h), (column, row)) = (self.cell(), self.at[i]);
        Rect::new(EDGE + column as f32 * w, EDGE + row as f32 * h, w, h).inset(2.0)
    }

    fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.entries.len()).filter(|_| self.seats.shown).find(|i| self.body(*i).has(x, y))
    }

    fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    fn load(&mut self) {
        self.entries = specials();
        let files = self.folders.iter().filter_map(|folder| folder::read(folder).ok()).flatten().filter(|entry| !entry.hidden());
        self.entries.extend(folder::sort(files.collect(), By::Name, false));
        self.chosen.retain(|path| self.entries.iter().any(|entry| entry.path == *path));
        self.over = None;
        self.seat();
        let names: Vec<&str> = self.entries.iter().map(|entry| entry.name.as_str()).collect();
        self.seats.keep_only(&names);
        self.seats.save();
        if let Some((path, needs_name)) = self.expected.take() {
            match self.entries.iter().position(|entry| entry.path == path) {
                Some(i) => {
                    self.choose_only(i);
                    if needs_name {
                        self.start_rename();
                    }
                }
                None => self.expected = Some((path, needs_name)),
            }
        }
    }

    /// Gives every icon its place. They glide there.
    fn seat(&mut self) {
        let landed = self.drops.borrow().landed.filter(|(_, when)| when.elapsed() < LANDS);
        let (landing, grid) = (self.landing.take().or(landed.map(|_| self.landed_at())), self.grid());
        let names: Vec<&str> = self.entries.iter().map(|entry| entry.name.as_str()).collect();
        let at = self.seats.assign(&names, grid, landing);
        if at != self.at {
            self.shuffle.begin(0.0);
        }
        self.at = at;
        self.mark_drops();
    }

    /// Folders and programs take what is dropped on them.
    fn mark_drops(&mut self) {
        let takes = |entry: &&(usize, &Entry)| entry.1.folder || ["exe", "lnk", "bat", "cmd"].contains(&entry.1.ending().as_str());
        let areas = self.entries.iter().enumerate().filter(|entry| takes(&entry)).map(|(i, entry)| (self.body(i), entry.path.clone())).collect();
        self.drops.borrow_mut().areas = areas;
    }

    fn landed_at(&self) -> Seat {
        let (x, y) = BOARD.get().zip(self.drops.borrow().landed).map_or((0.0, 0.0), |(win, (at, _))| win.inside(at));
        self.seat_at(x, y)
    }

    /// The icons that were dragged go as far as the pointer went.
    fn move_dragged(&mut self) {
        let (from, to) = (self.seat_at(self.grabbed.0, self.grabbed.1), self.landed_at());
        self.drops.borrow_mut().landed = None;
        let moved: HashSet<usize> = (0..self.entries.len()).filter(|i| self.chosen.contains(&self.entries[*i].path)).collect();
        if self.seats.arranged || from == to {
            return;
        }
        let names: Vec<String> = self.names().into_iter().map(String::from).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let grid = self.grid();
        self.seats.shift(&names, &self.at, &moved, (to.0 - from.0, to.1 - from.1), grid);
        self.seats.save();
        self.seat();
    }

    fn choose_only(&mut self, i: usize) {
        self.chosen = HashSet::from([self.entries[i].path.clone()]);
        self.cursor = i;
    }

    /// Everything in the box between the last one that was chosen and this one.
    fn choose_to(&mut self, i: usize) {
        let (Some(from), to) = (self.at.get(self.cursor).copied(), self.at[i]) else { return self.choose_only(i) };
        let between = |seat: &Seat| (from.0.min(to.0)..=from.0.max(to.0)).contains(&seat.0) && (from.1.min(to.1)..=from.1.max(to.1)).contains(&seat.1);
        self.chosen = self.entries.iter().zip(&self.at).filter(|(_, seat)| between(seat)).map(|(entry, _)| entry.path.clone()).collect();
    }

    /// The nearest icon in that direction, as far as possible in the same row or column.
    fn step(&mut self, across: i32, down: i32) {
        let Some(from) = self.at.get(self.cursor).copied() else { return };
        if self.chosen.is_empty() {
            return self.choose_only(self.cursor);
        }
        let way = |seat: &Seat| {
            let (x, y) = (seat.0 - from.0, seat.1 - from.1);
            let (ahead, aside) = if across != 0 { (x * across, y) } else { (y * down, x) };
            (ahead > 0).then(|| ahead + aside.abs() * 4)
        };
        let next = (0..self.at.len()).filter_map(|i| Some((way(&self.at[i])?, i))).min();
        next.into_iter().for_each(|(_, i)| self.choose_only(i));
    }

    fn picks(&self) -> Vec<PathBuf> {
        self.entries.iter().map(|entry| &entry.path).filter(|path| self.chosen.contains(*path)).cloned().collect()
    }

    fn open_chosen(&self, win: Win) {
        for path in self.picks() {
            shell::show_or_open(win, &if is_special(&path) { place_behind(&path) } else { path });
        }
    }

    fn command(&mut self, win: Win, verb: &'static str) {
        let paths = self.picks();
        if !paths.is_empty() {
            let forever = verb == "delete" && key_down(VK_SHIFT);
            self.cut = if verb == "cut" { paths.clone() } else { Vec::new() };
            later(move || modal(|| shell::command(win, &paths, verb, forever)));
        }
    }

    fn paste(&self, win: Win) {
        let here = self.folders[0].clone();
        later(move || modal(|| shell::paste(win, &here)));
    }

    fn start_rename(&mut self) {
        let entry = self.entries.get(self.cursor).filter(|entry| self.chosen.contains(&entry.path) && !is_special(&entry.path));
        self.naming = entry.map(|entry| {
            let shown = entry.label();
            let input = Input::new(shown, entry.stem_length().min(shown.len()));
            Naming { path: entry.path.clone(), input, ending: entry.name[shown.len()..].into() }
        });
    }

    fn finish_rename(&mut self, win: Win) {
        let Some(Naming { path, input, ending }) = self.naming.take() else { return };
        let name = format!("{}{ending}", input.text().trim());
        let old = path.file_name().map(|old| old.to_string_lossy().into_owned()).unwrap_or_default();
        if input.text().trim().is_empty() || name == old {
            return;
        }
        let new = path.with_file_name(&name);
        self.seats.rename(&old, &name);
        self.shuffle.rename(&path, &new);
        self.expected = Some((new, false));
        later(move || {
            modal(|| work::rename(win, &path, &name));
            win.post(CHANGED, 0, 0);
        });
    }

    fn naming_area(&self, i: usize) -> Rect {
        let body = self.body(i);
        Rect::new(body.x - 6.0, body.y + self.seats.side as f32 + 10.0, body.w + 12.0, 24.0)
    }

    fn show_menu(&mut self, win: Win, at: POINT) {
        let (x, y) = win.inside(at);
        let here = self.folders[0].clone();
        match self.item_at(x, y).filter(|_| self.size.0 > x && self.size.1 > y) {
            Some(i) => {
                if !self.chosen.contains(&self.entries[i].path) {
                    self.choose_only(i);
                }
                let paths = self.picks();
                later(move || {
                    end(win, match shell::menu(win, &here, &paths, at, Vec::new(), &|| ()) {
                        Picked::Open => Some(Ended::Open),
                        Picked::Rename => Some(Ended::Rename),
                        Picked::Made(path) => Some(Ended::Made(path)),
                        Picked::Nothing | Picked::Own(_) => None,
                    });
                });
            }
            None => {
                self.chosen.clear();
                self.landing = Some(self.seat_at(x, y));
                let looks = Looks { side: self.seats.side, sorted: None, arranged: self.seats.arranged, grid: None, shown: self.seats.shown };
                later(move || {
                    end(win, match desk::background(win, Some(looks), &here, at, &|| ()) {
                        Outcome::Made(path) => Some(Ended::Made(path)),
                        Outcome::Act(id) => Wish::of(id).map(Ended::Wish),
                        Outcome::Nothing => None,
                    });
                });
            }
        }
    }

    fn ended(&mut self, win: Win, ended: Ended) {
        match ended {
            Ended::Open => self.open_chosen(win),
            Ended::Rename => self.start_rename(),
            Ended::Made(path) => {
                self.expected = Some((path, true));
                self.load();
                win.focus();
            }
            Ended::Wish(wish) => {
                self.landing = None;
                match wish {
                    Wish::Side(side) => {
                        self.seats.side = side;
                        self.labels.clear();
                    }
                    Wish::Arrange => self.seats.arranged ^= true,
                    Wish::Icons => self.seats.shown ^= true,
                    Wish::Sort(by) => self.sort(by),
                    Wish::Refresh => return self.refresh(),
                }
                self.seats.save();
                self.seat();
            }
        }
    }

    fn sort(&mut self, by: By) {
        let (specials, files): (Vec<Entry>, Vec<Entry>) = std::mem::take(&mut self.entries).into_iter().partition(|entry| is_special(&entry.path));
        self.entries = specials;
        // Those that change over time begin with the newest.
        self.entries.extend(folder::sort(files, by, by == By::Modified));
        self.seats.clear();
    }

    fn refresh(&mut self) {
        self.icons.forget();
        self.load();
    }

    fn key(&mut self, win: Win, key: u16) {
        if let Some(naming) = &mut self.naming {
            match VIRTUAL_KEY(key) {
                VK_ESCAPE => self.naming = None,
                VK_RETURN | VK_TAB => self.finish_rename(win),
                _ => _ = naming.input.key(key),
            }
            return;
        }
        let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), key_down(VK_MENU));
        match VIRTUAL_KEY(key) {
            VK_ESCAPE => self.chosen.clear(),
            VK_RETURN if alt => self.command(win, "properties"),
            VK_RETURN => self.open_chosen(win),
            VK_LEFT => self.step(-1, 0),
            VK_RIGHT => self.step(1, 0),
            VK_UP => self.step(0, -1),
            VK_DOWN => self.step(0, 1),
            VK_F2 => self.start_rename(),
            VK_F5 => self.refresh(),
            VK_DELETE => self.command(win, "delete"),
            VK_A if ctrl => self.chosen = self.entries.iter().map(|entry| entry.path.clone()).collect(),
            VK_C if ctrl => self.command(win, "copy"),
            VK_X if ctrl => self.command(win, "cut"),
            VK_V if ctrl => self.paste(win),
            VK_Z if ctrl => work::undo(win, shift),
            VK_Y if ctrl => work::undo(win, true),
            VK_N if ctrl && shift => {
                self.expected = shell::new_folder(&self.folders[0]).ok().map(|path| (path, true));
                self.load();
            }
            VK_APPS => self.menu_by_keys(win),
            VK_F10 if shift => self.menu_by_keys(win),
            _ => {}
        }
    }

    fn menu_by_keys(&mut self, win: Win) {
        let chosen = self.entries.get(self.cursor).filter(|entry| self.chosen.contains(&entry.path));
        let (x, y) = chosen.map_or((self.size.0 / 2.0, self.size.1 / 2.0), |_| self.body(self.cursor).centre());
        self.show_menu(win, win.screen(x, y));
    }

    fn char(&mut self, c: char) {
        if let Some(naming) = &mut self.naming {
            return naming.input.char(c);
        }
        if c.is_control() || c == ' ' && self.typed.0.is_empty() {
            return;
        }
        if self.typed.1.elapsed() > Duration::from_millis(900) {
            self.typed.0.clear();
        }
        self.typed.0.extend(c.to_lowercase());
        self.typed.1 = Instant::now();
        let found = self.entries.iter().position(|entry| entry.name.to_lowercase().starts_with(&self.typed.0));
        found.into_iter().for_each(|i| self.choose_only(i));
    }

    fn down(&mut self, win: Win, button: Button, x: f32, y: f32) {
        let named = self.naming.as_ref().and_then(|naming| self.entries.iter().position(|entry| entry.path == naming.path));
        let area = named.map(|i| self.naming_area(i)).filter(|area| area.has(x, y));
        if let Some((area, naming)) = area.zip(self.naming.as_mut()) {
            return naming.input.click(&mut self.text, LABEL, area.x + 6.0, x);
        }
        self.finish_rename(win);
        let over = self.item_at(x, y);
        if button == Button::Right {
            if let Some(i) = over {
                if !self.chosen.contains(&self.entries[i].path) {
                    self.choose_only(i);
                }
                self.press = Some(Press { at: (x, y), on: Some(i), alone: false, before: HashSet::new() });
                win.capture(true);
            }
        }
        if button != Button::Left {
            return;
        }
        match over {
            Some(i) => {
                let path = self.entries[i].path.clone();
                let mut alone = false;
                if key_down(VK_SHIFT) {
                    self.choose_to(i);
                } else if key_down(VK_CONTROL) {
                    if !self.chosen.remove(&path) {
                        self.chosen.insert(path);
                    }
                    self.cursor = i;
                } else if self.chosen.contains(&path) {
                    alone = true;
                } else {
                    self.choose_only(i);
                }
                self.press = Some(Press { at: (x, y), on: Some(i), alone, before: HashSet::new() });
                win.capture(true);
            }
            None => {
                if !key_down(VK_CONTROL) && !key_down(VK_SHIFT) {
                    self.chosen.clear();
                }
                self.press = Some(Press { at: (x, y), on: None, alone: false, before: self.chosen.clone() });
                win.capture(true);
            }
        }
    }

    /// Grows the selection box, or turns a press on an icon into a drag.
    fn pull(&mut self, win: Win, x: f32, y: f32) {
        let Some(press) = &self.press else { return };
        if press.on.is_some() {
            if (x - press.at.0).hypot(y - press.at.1) > 6.0 {
                win.capture(false);
                self.grabbed = press.at;
                self.press = None;
                let (paths, drops) = (self.picks(), self.drops.clone());
                later(move || {
                    drops.borrow_mut().own = true;
                    shell::drag(win, &paths);
                    drops.borrow_mut().own = false;
                });
            }
            return;
        }
        let (x, y) = (x.clamp(0.0, self.size.0), y.clamp(0.0, self.size.1));
        let band = Rect::new(x.min(press.at.0), y.min(press.at.1), (x - press.at.0).abs(), (y - press.at.1).abs());
        let touches = |r: Rect| r.x < band.right() && r.right() > band.x && r.y < band.bottom() && r.bottom() > band.y;
        let within = (0..self.entries.len()).filter(|i| self.seats.shown && touches(self.body(*i))).map(|i| self.entries[i].path.clone());
        self.chosen = press.before.iter().cloned().chain(within).collect();
        self.band = Some(band);
    }

    fn up(&mut self, win: Win, button: Button, x: f32, y: f32) {
        self.band = None;
        if let Some(press) = self.press.take() {
            win.capture(false);
            if let (Some(i), true) = (press.on, press.alone) {
                self.choose_only(i);
            }
        }
        if button == Button::Right {
            self.show_menu(win, win.screen(x, y));
        }
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        // Windows passes clicks through where a window is not there at all.
        c.clear(rgba(0x000000, 1));
        if self.seats.shown {
            self.shuffle.step(dt);
            for i in 0..self.entries.len() {
                self.draw_icon(c, i);
            }
        }
        draw_band(c, self.band);
        self.icons.tidy();
        self.seats.shown && self.shuffle.moving()
    }

    fn draw_icon(&mut self, c: &mut Canvas, i: usize) {
        let (entry, side) = (self.entries[i].clone(), self.seats.side as f32);
        let home = self.body(i);
        let from = Spot { x: home.centre().0, y: home.y + 6.0 + side / 2.0, side };
        let (spot, there) = self.shuffle.place(&entry.path, from);
        let body = Rect { x: home.x + spot.x - from.x, y: home.y + spot.y - from.y, ..home };
        let is_target = self.drops.borrow().over.as_ref() == Some(&entry.path);
        let is_named = self.naming.as_ref().is_some_and(|naming| naming.path == entry.path);
        if self.chosen.contains(&entry.path) && !is_named {
            c.fill(body, 8.0, rgba(0xFFFFFF, 52));
            c.stroke(body, 8.0, 1.0, rgba(0xFFFFFF, 60));
        } else if self.over == Some(i) && self.press.is_none() || is_target {
            c.fill(body, 8.0, rgba(0xFFFFFF, if is_target { 70 } else { 28 }));
        }
        let there = if self.cut.contains(&entry.path) { there * 0.5 } else { there };
        if let Some(picture) = self.icons.get(&entry, self.seats.side, true) {
            c.sprite(picture, Rect::around(spot.x, spot.y, spot.side, spot.side), there);
        }
        if let Some(naming) = self.naming.as_ref().filter(|_| is_named) {
            let area = self.naming_area(i);
            c.fill(area, 6.0, theme::sheet());
            c.stroke(area, 6.0, 1.5, theme::accent());
            return naming.input.draw(c, &mut self.text, LABEL, Rect::new(area.x + 6.0, area.y, area.w - 12.0, area.h), theme::ink());
        }
        let wide = body.w - 6.0;
        let text = &mut self.text;
        let lines = self.labels.entry(entry.label().to_string()).or_insert_with_key(|name| in_two_lines(text, name, LABEL, wide));
        for (line, y) in lines.iter().zip([0.0, LINE]) {
            let at = (spot.x, body.y + 6.0 + side + 14.0 + y);
            text.draw_halo(c, line, LABEL, at, Align::Centre, rgba(0x000000, 120).fade(there));
            text.draw(c, line, LABEL, at, Align::Centre, theme::WHITE.fade(there));
        }
    }
}

thread_local! {
    static BOARD: Cell<Option<Win>> = const { Cell::new(None) };
}

fn end(win: Win, ended: Option<Ended>) {
    if ended.is_some() {
        ENDED.set(ended);
        win.post(PICKED, 0, 0);
    }
}

impl View for Board {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                BOARD.set(Some(win));
                self.size = win.size();
                self.icons.start(win, PICTURES);
                self.watches = self.folders.iter().filter_map(|folder| Watch::new(folder, win, CHANGED)).collect();
                self.bin = bin::watch(win, BIN);
                kinds::watch(win, KINDS);
                self.load();
            }
            Event::User(PICTURES, ..) => self.icons.collect(),
            Event::User(CHANGED, ..) => self.load(),
            Event::User(KINDS, ..) => self.refresh(),
            Event::User(BIN, ..) => return win.timer(SETTLED, 300, 50),
            Event::Timer(SETTLED) => {
                win.stop_timer(SETTLED);
                self.load();
            }
            Event::User(MOVED, ..) => self.move_dragged(),
            Event::User(MENU, x, y) => self.show_menu(win, POINT { x: x as i32, y: y as i32 }),
            Event::User(PICKED, ..) => ENDED.take().into_iter().for_each(|ended| self.ended(win, ended)),
            Event::User(WM_DISPLAYCHANGE | WM_SETTINGCHANGE, ..) => {
                lay(win);
                self.size = win.size();
                self.seat();
            }
            Event::Move(x, y) => {
                let before = (self.over, self.band);
                self.pull(win, x, y);
                self.over = self.item_at(x, y);
                if before == (self.over, self.band) {
                    return;
                }
            }
            Event::Leave => self.over = None,
            Event::Down(button, x, y) => self.down(win, button, x, y),
            Event::Up(button, x, y) => self.up(win, button, x, y),
            Event::Double(x, y) => match self.item_at(x, y) {
                Some(_) => {
                    self.press = None;
                    self.open_chosen(win);
                }
                None => self.down(win, Button::Left, x, y),
            },
            Event::Key(key) => self.key(win, key),
            // Alt+F4 with nothing else in front.
            Event::Close => _ = kit::sibling("kshell.exe").map(|bar| std::process::Command::new(bar).arg("--leave").spawn()),
            Event::Char(c) => self.char(c),
            Event::Active(false) => {
                self.finish_rename(win);
                (self.press, self.band) = (None, None);
            }
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }
}
