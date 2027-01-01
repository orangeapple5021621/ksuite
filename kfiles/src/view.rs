//! The window: places on the left, files on the right, everything else on demand.

use crate::ask::{Ask, Mode};
use crate::phone::{self, Meets};
use crate::{archive, bin, unpack};
use crate::folder::{self, By, Entry, Search, Watch};
use crate::icons::Icons;
use crate::native::{Listing, Wishes};
use crate::places::{self, Kind, Place};
use crate::shell::{self, Picked, SharedDrops};
use crate::work;
use kit::window::{key_down, later, modal};
use kit::canvas::Cut;
use kit::popup::{self, Item};
use kit::{theme, Align, Button, Canvas, Color, Event, Hit, Input, Magnet, Rect, Scroll, Shuffle, Spot, Spring, Stretch, Style, Text, View, Win};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 1;
const LOADED: u32 = WM_APP + 2;
pub const CHANGED: u32 = WM_APP + 3;
const FOUND: u32 = WM_APP + 4;
const PICTURES: u32 = WM_APP + 5;
const PICKED: u32 = WM_APP + 6;
thread_local! {
    /// What a menu has just made.
    static MADE: Cell<Option<PathBuf>> = const { Cell::new(None) };
}
const WISHED: u32 = WM_APP + 7;
const BIN: u32 = WM_APP + 8;
const SCROLL: u32 = WM_APP + 9;
const ABOVE: u32 = WM_APP + 10;
/// Comes with a boxed folder that was just unpacked, or with a list of files that were unpacked to be copied.
const UNPACKED: u32 = WM_APP + 11;
const TAKEN: u32 = WM_APP + 12;
/// The phones and cameras are known.
const PHONES: u32 = WM_APP + 13;
/// Goes off once the first folder has faded in.
const ARRIVED: usize = 1;
/// Goes off when the Recycle Bin has settled after a change.
const SETTLED: usize = 2;
/// Goes off when nothing was plugged in or out for a moment.
const PLUGGED: usize = 3;
/// Goes off to try a phone again that did not show its files.
const AGAIN: usize = 4;

const HEADER: f32 = 58.0;
const SIDE: f32 = 204.0;
const FOOTER: f32 = 34.0;
/// The footer while files are chosen for another program.
const CHOOSER: f32 = 62.0;
const EDGE: f32 = 14.0;
const TILE: (f32, f32) = (118.0, 122.0);
const PICTURE: f32 = 64.0;
const ROW: f32 = 34.0;
const COLUMNS: f32 = 36.0;
const PLACE: f32 = 34.0;

const TITLE: Style = Style::ui(14.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const LABEL: Style = Style::ui(12.5, 400);
const SMALL: Style = Style::ui(12.0, 400);
const BUTTON: Style = Style::ui(12.5, 600);

/// How the user likes the window; kept between runs.
#[derive(Clone, PartialEq, Debug)]
pub struct Taste {
    pub grid: bool,
    pub hidden: bool,
    pub by: By,
    pub down: bool,
    pub size: (i32, i32),
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("files.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let words: Vec<&str> = text.split_whitespace().collect();
        let number = |at: usize| words.get(at).and_then(|w| w.parse().ok());
        let by = match words.get(2) {
            Some(&"modified") => By::Modified,
            Some(&"size") => By::Size,
            Some(&"type") => By::Type,
            _ => By::Name,
        };
        Self {
            grid: words.first() != Some(&"list"),
            hidden: words.get(1) == Some(&"hidden"),
            by,
            down: words.get(3) == Some(&"down"),
            size: (number(4).unwrap_or(1060).max(620), number(5).unwrap_or(660).max(420)),
        }
    }

    fn write(&self) -> String {
        let pick = |on: bool, yes: &'static str, no: &'static str| if on { yes } else { no };
        let by = match self.by {
            By::Name => "name",
            By::Modified => "modified",
            By::Size => "size",
            By::Type => "type",
        };
        let (grid, hidden) = (pick(self.grid, "grid", "list"), pick(self.hidden, "hidden", "visible"));
        format!("{grid} {hidden} {by} {} {} {}", pick(self.down, "down", "up"), self.size.0, self.size.1)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Back,
    Forward,
    Layout,
    Find,
    ClearFind,
    Path,
    Crumb(usize),
    Place(usize),
    By(By),
    Item(usize),
    /// The footer of the Recycle Bin.
    PutBack,
    Unpack,
    Empty,
    /// The footer while files are chosen for another program.
    Name,
    Type,
    Misfits,
    Cancel,
    Done,
    NewFolder,
}

/// Which text field the keyboard goes to.
enum Field {
    Name(PathBuf, Input),
    Path(Input),
    Find,
    /// The name to save under, which is kept in the request.
    Save,
}

/// A mouse button held down on a file or on empty space.
struct Press {
    at: (f32, f32),
    on: Option<usize>,
    /// The click chooses this file alone, unless a drag starts first.
    alone: bool,
    /// The chosen files a selection box adds to.
    before: HashSet<PathBuf>,
}

/// How the files in the window appear.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Arrival {
    Fade,
    /// Out of the folder that was opened, at this place in the window.
    Into(f32, f32),
    /// Back around the folder that was left, which is the chosen one.
    OutOf,
    /// Icons glide between the two layouts and only the names fade in.
    Relaid,
}

/// Something that is on its way out: the icon of a file that was opened or is gone.
struct Leaving {
    entry: Entry,
    /// In the window, but for the scrolling.
    from: Spot,
    /// Seconds since it started.
    age: f32,
    grows: bool,
}

const LEAVES: f32 = 0.36;

#[derive(Default, Clone, Copy)]
struct Grid {
    area: Rect,
    columns: usize,
    cell: (f32, f32),
}

pub struct Files {
    taste: Taste,
    /// Set while another program waits for files from this window.
    ask: Option<Ask>,
    text: Text,
    icons: Icons,
    drops: SharedDrops,
    places: Vec<Place>,
    here: PathBuf,
    /// Set while that is in an archive.
    inside: Option<unpack::Place>,
    past: Vec<PathBuf>,
    future: Vec<PathBuf>,
    /// Everything in the folder, search results from below it, and what is shown of both.
    all: Vec<Entry>,
    found: Vec<Entry>,
    /// How many files are left out because the program that asks wants another type.
    misfits: usize,
    entries: Vec<Entry>,
    /// With whether that is all.
    loading: Option<Receiver<(std::io::Result<Vec<Entry>>, bool)>>,
    problem: Option<String>,
    watches: Vec<Watch>,
    listing: Option<Listing>,
    /// How the program that waits for this window has written the folder.
    address: Option<shell::Entry>,
    wishes: Wishes,
    search: Search,
    find: Input,
    field: Option<Field>,
    chosen: HashSet<PathBuf>,
    cut: Vec<PathBuf>,
    /// The file the arrow keys start from, and the other end of a Shift selection.
    cursor: usize,
    anchor: usize,
    /// Chosen as soon as it shows up in the folder; the flag starts renaming it.
    expected: Option<(PathBuf, bool)>,
    /// The old and the new name of a file, until the new one shows up.
    renamed: Option<(PathBuf, PathBuf)>,
    typed: (String, Instant),
    press: Option<Press>,
    mouse: (f32, f32),
    band: Option<Rect>,
    grid: Grid,
    labels: HashMap<String, [String; 2]>,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    magnet: Magnet,
    arrive: Spring,
    arrival: Arrival,
    /// The last folder: to be kept from the next frame on, and then its picture, which fades.
    turning: bool,
    last: Option<Cut>,
    leaving: Vec<Leaving>,
    shuffle: Shuffle,
    /// The highlight behind the place that is open, if one is.
    mark: Stretch,
    marked: bool,
    scroll: Scroll,
}

/// The folder a new window shows: `files start` in the settings, by name or full path.
pub fn first_folder() -> PathBuf {
    let settings = kit::settings::Settings::load();
    let wanted = settings.text("files start");
    let named = places::all().into_iter().find(|p| p.name.eq_ignore_ascii_case(wanted)).map(|p| p.path);
    let path = named.unwrap_or_else(|| PathBuf::from(wanted));
    if shell::is_folder(&path) == Some(true) { path } else { std::env::var("USERPROFILE").unwrap_or_default().into() }
}

fn name_of(folder: &Path) -> String {
    if bin::is(folder) {
        return "Recycle Bin".into();
    }
    if phone::is(folder) && folder.parent().is_none_or(|above| above.as_os_str().is_empty()) {
        return "Phones and cameras".into();
    }
    folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().trim_end_matches('\\').to_string()
}

impl Files {
    pub fn new(taste: Taste, drops: SharedDrops, here: PathBuf, select: Option<PathBuf>) -> Self {
        Self {
            taste,
            ask: None,
            text: Text::new(),
            icons: Icons::default(),
            drops,
            places: places::all(),
            here,
            inside: None,
            past: Vec::new(),
            future: Vec::new(),
            all: Vec::new(),
            found: Vec::new(),
            misfits: 0,
            entries: Vec::new(),
            loading: None,
            problem: None,
            watches: Vec::new(),
            listing: None,
            address: None,
            wishes: Wishes::default(),
            search: Search::default(),
            find: Input::default(),
            field: None,
            chosen: HashSet::new(),
            cut: Vec::new(),
            cursor: 0,
            anchor: 0,
            expected: select.map(|path| (path, false)),
            renamed: None,
            typed: (String::new(), Instant::now()),
            press: None,
            mouse: (0.0, 0.0),
            band: None,
            grid: Grid::default(),
            labels: HashMap::new(),
            hot: Vec::new(),
            over: None,
            magnet: Magnet::default(),
            arrive: Spring::default(),
            arrival: Arrival::Fade,
            turning: false,
            last: None,
            leaving: Vec::new(),
            shuffle: Shuffle::default(),
            mark: Stretch::default(),
            marked: false,
            scroll: Scroll::default(),
        }
    }

    /// Chooses files for another program instead of just showing them.
    pub fn asked(mut self, ask: Ask) -> Self {
        self.field = (ask.mode == Mode::Save).then_some(Field::Save);
        self.ask = Some(ask);
        self.places = self.places_now();
        self
    }

    pub fn awaited(mut self, address: Option<shell::Entry>) -> Self {
        self.address = address;
        self
    }

    fn takes_several(&self) -> bool {
        self.ask.as_ref().is_none_or(|ask| ask.mode == Mode::Many)
    }

    fn in_bin(&self) -> bool {
        bin::is(&self.here)
    }

    fn go(&mut self, win: Win, to: PathBuf) {
        self.arrival = self.way_to(&to);
        self.move_to(win, to);
    }

    /// A folder in sight opens out of its icon.
    fn way_to(&self, folder: &Path) -> Arrival {
        self.visible().find(|i| self.entries[*i].path == folder).map_or(Arrival::Fade, |i| self.out_of(i))
    }

    fn out_of(&self, i: usize) -> Arrival {
        let icon = self.home(i);
        Arrival::Into(icon.x, icon.y - self.scroll.x())
    }

    /// Without what no other program can take files from, while one waits for some.
    fn places_now(&self) -> Vec<Place> {
        let mut all = places::all();
        all.retain(|place| self.ask.is_none() || !matches!(place.kind, Kind::Bin | Kind::Phone));
        all
    }

    fn move_to(&mut self, win: Win, to: PathBuf) {
        if to != self.here {
            self.past.push(self.here.clone());
            self.future.clear();
            self.open_folder(win, to);
        }
    }

    fn step_back(&mut self, win: Win, forward: bool) {
        let (from, to) = if forward { (&mut self.future, &mut self.past) } else { (&mut self.past, &mut self.future) };
        if let Some(folder) = from.pop() {
            to.push(self.here.clone());
            self.arrival = self.way_to(&folder);
            self.open_folder(win, folder);
        }
    }

    fn open_folder(&mut self, win: Win, to: PathBuf) {
        // Going up, the folder just left stays chosen.
        let left = self.here.ancestors().find(|a| a.parent() == Some(&to)).map(|a| (a.to_path_buf(), false));
        if left.is_some() {
            self.arrival = Arrival::OutOf;
        }
        self.expected = self.expected.take().or(left);
        self.inside = unpack::Place::of(&to);
        self.here = to;
        self.find.clear();
        self.search.stop();
        self.found.clear();
        self.field = self.field.take().filter(|field| matches!(field, Field::Save));
        self.chosen.clear();
        self.labels.clear();
        self.icons.forget_waiting();
        (self.cursor, self.anchor) = (0, 0);
        self.scroll = Scroll::default();
        self.arrive = Spring { x: 0.0, v: 0.0, to: 1.0 };
        self.turning = true;
        self.leaving.clear();
        self.shuffle.forget();
        self.drops.borrow_mut().here = self.here.clone();
        self.watches = match &self.inside {
            Some(place) => place.archive.parent().and_then(|folder| Watch::new(folder, win, CHANGED)).into_iter().collect(),
            None if self.in_bin() => bin::watch(win, BIN),
            None if phone::is(&self.here) => Vec::new(),
            None => [Watch::new(&self.here, win, CHANGED), Watch::above(&self.here, win, ABOVE)].into_iter().flatten().collect(),
        };
        if self.ask.is_none() {
            win.title(&name_of(&self.here));
        }
        self.load(win);
        if let Some(listing) = &self.listing {
            listing.moved_to(&self.here);
        }
    }

    /// Reads on a thread, so a slow or missing drive never freezes the window.
    fn load(&mut self, win: Win) {
        let (send, answer) = channel();
        let (here, inside, window) = (self.here.clone(), self.inside.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let win = Win { hwnd: HWND(window as *mut _) };
            let tell = |result, is_all| {
                let is_wanted = send.send((result, is_all)).is_ok();
                win.post(LOADED, 0, 0);
                is_wanted
            };
            let result = match inside {
                Some(place) => archive::read(&place.archive, &place.inside),
                None if bin::is(&here) => bin::read(),
                None if phone::is(&here) => phone::read(&here, &mut |some| tell(Ok(some.to_vec()), false)),
                None => folder::read(&here),
            };
            tell(result, true);
        });
        match answer.recv_timeout(Duration::from_millis(150)) {
            Ok((result, is_all)) => {
                self.loaded(win, result);
                self.loading = (!is_all).then_some(answer);
            }
            Err(_) => {
                self.all.clear();
                self.loading = Some(answer);
                self.arrange();
            }
        }
    }

    fn loaded(&mut self, win: Win, result: std::io::Result<Vec<Entry>>) {
        if self.loading.take().is_some() && self.all.is_empty() {
            self.arrive = Spring { x: 0.0, v: 0.0, to: 1.0 };
        }
        let is_gone = !self.watches.is_empty() && result.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if let Some(above) = self.here.ancestors().skip(1).find(|folder| is_gone && folder.is_dir()) {
            self.arrival = Arrival::Fade;
            return self.open_folder(win, above.into());
        }
        self.problem = result.as_ref().err().map(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "This folder does not exist any more".into(),
            std::io::ErrorKind::PermissionDenied => "Windows does not let you look in here".into(),
            _ => e.to_string(),
        });
        if self.problem.is_some() && phone::is(&self.here) {
            win.timer(AGAIN, 2000, 500);
        }
        self.all = result.unwrap_or_default();
        self.arrange();
        let there: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        self.chosen.retain(|path| there.contains(path));
        self.cut.retain(|path| path.parent() != Some(&self.here) || there.contains(path));
        self.expect(win);
        win.redraw();
    }

    /// Chooses the file that was announced, once it has arrived.
    fn expect(&mut self, win: Win) {
        let Some((path, rename)) = &self.expected else { return };
        let Some(at) = self.entries.iter().position(|e| e.path.as_os_str().eq_ignore_ascii_case(path)) else { return };
        let rename = *rename;
        self.expected = None;
        self.choose_only(at);
        self.reveal(at);
        // In a folder that is only just opening there is nothing to scroll away from.
        if self.arrive.x == 0.0 {
            self.scroll.arrive();
        }
        if rename {
            self.start_rename();
        }
        win.redraw();
    }

    /// Filters and sorts what is known about the folder into what is shown.
    fn arrange(&mut self) {
        let find = self.find.text().trim().to_lowercase();
        let hidden = self.taste.hidden;
        let fits = |e: &&Entry| self.ask.as_ref().is_none_or(|ask| ask.fits(e));
        let shown = |e: &&Entry| (hidden || !e.hidden()) && (find.is_empty() || e.name.to_lowercase().contains(&find));
        let (entries, misfits): (Vec<&Entry>, Vec<&Entry>) = self.all.iter().filter(shown).chain(&self.found).partition(fits);
        self.misfits = misfits.len();
        let entries = folder::sort(entries.into_iter().cloned().collect(), self.taste.by, self.taste.down);
        let before = self.visible();
        let before = std::mem::replace(&mut self.entries, entries).drain(before).collect::<Vec<_>>();
        self.shuffle.begin(0.0);
        if let Some((old, new)) = self.renamed.take_if(|(_, new)| self.entries.iter().any(|e| e.path == *new)) {
            self.shuffle.rename(&old, &new);
        }
        self.part_with(before);
        self.cursor = self.cursor.min(self.entries.len().saturating_sub(1));
        self.anchor = self.anchor.min(self.cursor.max(self.anchor)).min(self.entries.len().saturating_sub(1));
    }

    fn choose_type(&mut self, kind: usize) {
        if let Some(ask) = &mut self.ask {
            ask.choose_type(kind);
            ask.replaces = None;
        }
        self.arrange();
    }

    /// Files that were in sight and are gone now shrink away.
    fn part_with(&mut self, before: Vec<Entry>) {
        let there: HashSet<&PathBuf> = self.entries.iter().map(|e| &e.path).collect();
        let gone = before.into_iter().filter(|e| !there.contains(&e.path));
        let gone = gone.filter_map(|entry| self.shuffle.before(&entry.path).map(|(from, _)| Leaving { entry, from, age: 0.0, grows: false }));
        self.leaving.extend(gone.collect::<Vec<_>>());
    }

    fn find_changed(&mut self, win: Win) {
        self.found.clear();
        self.scroll.go(0.0);
        self.chosen.clear();
        let text = self.find.text().trim().to_string();
        if let Some(place) = self.inside.as_ref().filter(|_| !text.is_empty()) {
            self.found = archive::find(&place.archive, &place.inside, &text);
        } else if text.chars().count() >= 2 && !self.in_bin() && !phone::is(&self.here) {
            self.search.start(self.here.clone(), &text, self.taste.hidden, win, FOUND);
        } else {
            self.search.stop();
        }
        self.arrange();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        let fixed = self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot);
        fixed.or_else(|| self.item_at(x, y).map(Hot::Item))
    }

    fn cell(&self, i: usize) -> Rect {
        let (g, (w, h)) = (&self.grid, self.grid.cell);
        let (column, row) = (i % g.columns.max(1), i / g.columns.max(1));
        Rect::new(g.area.x + column as f32 * w, g.area.y + 4.0 + row as f32 * h - self.scroll.x(), w, h)
    }

    fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        let g = &self.grid;
        if !g.area.has(x, y) || g.columns == 0 {
            return None;
        }
        let row = ((y - g.area.y - 4.0 + self.scroll.x()) / g.cell.1).floor().max(0.0) as usize;
        let column = (((x - g.area.x) / g.cell.0) as usize).min(g.columns - 1);
        let i = row * g.columns + column;
        // The gaps between tiles are free for drawing a selection box.
        (i < self.entries.len() && self.body_of(i).has(x, y)).then_some(i)
    }

    /// The part of a cell that belongs to the file.
    fn body_of(&self, i: usize) -> Rect {
        let cell = self.cell(i);
        if self.taste.grid { Rect::around(cell.centre().0, cell.centre().1, TILE.0 - 10.0, TILE.1 - 6.0) } else { cell.inset(1.0) }
    }

    fn visible(&self) -> std::ops::Range<usize> {
        let g = &self.grid;
        if g.columns == 0 {
            return 0..0;
        }
        let first = ((self.scroll.x() - 4.0) / g.cell.1).floor().max(0.0) as usize * g.columns;
        let rows = (g.area.h / g.cell.1).ceil() as usize + 1;
        first.min(self.entries.len())..(first + rows * g.columns).min(self.entries.len())
    }

    fn furthest(&self) -> f32 {
        let rows = self.entries.len().div_ceil(self.grid.columns.max(1));
        (rows as f32 * self.grid.cell.1 + 10.0 - self.grid.area.h).max(0.0)
    }

    fn reveal(&mut self, i: usize) {
        let g = &self.grid;
        if g.columns > 0 {
            let top = (i / g.columns) as f32 * g.cell.1;
            self.scroll.go(self.scroll.goal().clamp((top + g.cell.1 + 8.0 - g.area.h).clamp(0.0, top), top));
        }
    }

    fn choose_only(&mut self, i: usize) {
        self.chosen.clear();
        if let Some(entry) = self.entries.get(i) {
            self.chosen.insert(entry.path.clone());
            (self.cursor, self.anchor) = (i, i);
        }
    }

    fn choose_to(&mut self, i: usize) {
        let (from, to) = (self.anchor.min(i), self.anchor.max(i));
        self.chosen = self.entries[from..=to].iter().map(|e| e.path.clone()).collect();
        self.cursor = i;
    }

    fn move_cursor(&mut self, to: isize) {
        if self.entries.is_empty() {
            return;
        }
        // The first arrow press lands on the first file instead of skipping it.
        self.go_to(if self.chosen.is_empty() { self.cursor as isize } else { to });
    }

    fn go_to(&mut self, to: isize) {
        let to = to.clamp(0, self.entries.len() as isize - 1) as usize;
        if key_down(VK_SHIFT) && self.takes_several() { self.choose_to(to) } else { self.choose_only(to) }
        self.reveal(to);
    }

    /// The chosen files in the order they are shown.
    fn picks(&self) -> Vec<PathBuf> {
        self.entries.iter().filter(|e| self.chosen.contains(&e.path)).map(|e| e.path.clone()).collect()
    }

    fn open_entry(&mut self, win: Win, i: usize) {
        let Some(entry) = self.entries.get(i) else { return };
        let path = entry.path.clone();
        let leads_to = if entry.ending() == "lnk" { shell::target_of(&path).filter(|p| p.is_dir()) } else { None };
        if let Some(folder) = entry.folder.then(|| path.clone()).or(leads_to).filter(|_| !self.in_bin()) {
            self.arrival = self.out_of(i);
            return self.move_to(win, folder);
        }
        if self.in_bin() {
            self.problem = Some(format!("Put {} back to open it", entry.name));
            return;
        }
        if self.ask.is_some() {
            self.choose_only(i);
            self.suggest(i);
            return self.confirm(win);
        }
        if let Some(place) = self.inside.clone() {
            let name = self.names_of(&[path]).remove(0);
            return unpack::open(win, place, name);
        }
        if phone::is(&path) {
            return phone::open(win, path);
        }
        if archive::opens(&path) {
            self.arrival = self.out_of(i);
            return self.move_to(win, path);
        }
        self.leaving.push(Leaving { entry: entry.clone(), from: self.home(i), age: 0.0, grows: true });
        shell::open(win, &path);
    }

    fn open_chosen(&mut self, win: Win) {
        let chosen: Vec<usize> = (0..self.entries.len()).filter(|i| self.chosen.contains(&self.entries[*i].path)).collect();
        match chosen[..] {
            [one] => self.open_entry(win, one),
            _ if self.ask.is_some() => self.confirm(win),
            // Opening dozens of windows at once is never what someone wanted.
            _ => {
                let files = chosen.into_iter().filter(|i| !self.entries[*i].folder).take(15).collect::<Vec<_>>();
                files.into_iter().for_each(|i| self.open_entry(win, i));
            }
        }
    }

    /// How these are called in the archive that is open, seen from the open folder.
    fn names_of(&self, paths: &[PathBuf]) -> Vec<String> {
        paths.iter().filter_map(|path| Some(path.strip_prefix(&self.here).ok()?.to_string_lossy().into_owned())).collect()
    }

    /// Says that nothing can be changed here, if that is so.
    fn is_fixed(&mut self) -> bool {
        if self.inside.is_some() {
            self.problem = Some("Unpack it first to change something in it".into());
        }
        self.inside.is_some() || phone::is(&self.here) && !phone::takes_files(&self.here)
    }

    /// Unpacks what is chosen, or everything, into a new folder and goes there.
    fn unpack(&mut self, win: Win) {
        if phone::is(&self.here) {
            return self.bring_over(win);
        }
        let Some(place) = self.inside.clone() else { return };
        let (names, window) = (self.names_of(&self.picks()), win.hwnd.0 as isize);
        work::aside(move || {
            if let Some(folder) = unpack::beside(&place.archive, if names.is_empty() { "" } else { &place.inside }, &names) {
                Win { hwnd: HWND(window as *mut _) }.post(UNPACKED, 0, Box::into_raw(Box::new(folder)) as isize);
            }
        });
    }

    /// Copies what is chosen on a phone, or everything, to this PC and goes there.
    fn bring_over(&mut self, win: Win) {
        let picks = self.picks();
        let paths = if picks.is_empty() { self.entries.iter().map(|e| e.path.clone()).collect() } else { picks };
        let window = win.hwnd.0 as isize;
        work::aside(move || {
            if let Some(folder) = phone::bring_over(&paths) {
                Win { hwnd: HWND(window as *mut _) }.post(UNPACKED, 0, Box::into_raw(Box::new(folder)) as isize);
            }
        });
    }

    /// Does something to what is on a phone and then looks at it again.
    fn change_phone(&self, win: Win, job: impl FnOnce() + Send + 'static) {
        let window = win.hwnd.0 as isize;
        work::aside(move || {
            job();
            Win { hwnd: HWND(window as *mut _) }.post(CHANGED, 0, 0);
        });
    }

    fn command(&mut self, win: Win, verb: &'static str) {
        let paths = self.picks();
        if phone::is(&self.here) {
            match verb {
                _ if paths.is_empty() || !phone::takes_files(&self.here) => {}
                "copy" => phone::copy(win, &paths),
                "delete" => self.change_phone(win, move || _ = phone::delete(&paths)),
                _ => {}
            }
            return;
        }
        if let (Some(place), "copy", false) = (&self.inside, verb, paths.is_empty()) {
            return unpack::take(win, place.clone(), self.names_of(&paths), TAKEN);
        }
        if !paths.is_empty() && !self.is_fixed() {
            if self.in_bin() {
                return later(move || _ = modal(|| bin::command(win, &paths, verb)));
            }
            let forever = verb == "delete" && key_down(VK_SHIFT);
            self.cut = if verb == "cut" { paths.clone() } else { Vec::new() };
            later(move || modal(|| shell::command(win, &paths, verb, forever)));
        }
    }

    fn paste(&mut self, win: Win) {
        if !self.in_bin() && !self.is_fixed() {
            let here = self.here.clone();
            later(move || modal(|| shell::paste(win, &here)));
        }
    }

    fn start_rename(&mut self) {
        if self.is_fixed() {
            return;
        }
        let entry = self.entries.get(self.cursor).filter(|e| self.chosen.contains(&e.path) && !self.in_bin());
        self.field = entry.map(|e| Field::Name(e.path.clone(), Input::new(&e.name, e.stem_length())));
    }

    fn finish_rename(&mut self, win: Win) {
        let Some(Field::Name(path, name)) = self.field.take() else { return };
        let name = name.text().trim().to_string();
        if name.is_empty() || path.file_name().is_some_and(|old| old == name.as_str()) {
            return;
        }
        self.expected = Some((path.with_file_name(&name), false));
        self.renamed = Some((path.clone(), path.with_file_name(&name)));
        if phone::is(&path) {
            return self.change_phone(win, move || phone::rename(&path, &name));
        }
        later(move || modal(|| work::rename(win, &path, &name)));
    }

    /// Puts the name of an existing file into the name field, as a start or to replace it.
    fn suggest(&mut self, i: usize) {
        if let (Some(ask), Some(entry)) = (self.ask.as_mut().filter(|ask| ask.mode == Mode::Save), self.entries.get(i).filter(|e| !e.folder)) {
            ask.call(&entry.name);
            ask.replaces = None;
        }
    }

    /// Gives the program what was chosen, or goes on into a folder.
    fn confirm(&mut self, win: Win) {
        let Some(mode) = self.ask.as_ref().map(|ask| ask.mode) else { return };
        let picks = self.picks();
        let paths = match (mode, &picks[..]) {
            (Mode::Save, _) => match self.save_as(win) {
                Some(path) => vec![path],
                None => return,
            },
            (Mode::Folder, []) => vec![self.here.clone()],
            (Mode::Folder, _) => picks[..1].to_vec(),
            (_, [one]) if one.is_dir() => return self.go(win, one.clone()),
            _ => picks.iter().map(|path| shell::target_of(path).unwrap_or(path.clone())).filter(|path| !path.is_dir()).collect(),
        };
        if !paths.is_empty() {
            self.answer(win, &paths);
        }
    }

    /// The file to write, once the name in the field is good and the user knows what it replaces.
    fn save_as(&mut self, win: Win) -> Option<PathBuf> {
        let ask = self.ask.as_mut()?;
        let typed = expand(ask.name.text().trim().trim_matches('"'));
        if typed.is_empty() {
            return None;
        }
        let path = self.here.join(&typed);
        if path.is_dir() {
            ask.name.clear();
            self.go(win, tidy(&path));
            return None;
        }
        let path = ask.finish(&path);
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if name.is_empty() || name.contains(['<', '>', ':', '"', '|', '?', '*', '/']) {
            self.problem = Some("This name does not work".into());
            return None;
        }
        if path.exists() {
            if ask.overwrite && ask.replaces.as_ref() != Some(&path) {
                ask.replaces = Some(path);
                return None;
            }
        } else if let Err(e) = std::fs::File::create_new(&path) {
            self.problem = Some(match e.kind() {
                std::io::ErrorKind::PermissionDenied => "Windows does not let you save here".into(),
                std::io::ErrorKind::NotFound => "This folder does not exist".into(),
                _ => "This name does not work".into(),
            });
            return None;
        } else {
            let _ = std::fs::remove_file(&path);
        }
        Some(path)
    }

    fn answer(&mut self, win: Win, paths: &[PathBuf]) {
        if let Some(ask) = &self.ask {
            ask.answer(paths);
            win.hide();
            kit::window::quit();
        }
    }

    fn type_menu(&mut self, win: Win) {
        let Some(ask) = &self.ask else { return };
        let labels: Vec<String> = ask.types.iter().map(|t| t.label.clone()).collect();
        let area = self.hot.iter().find(|(_, hot)| *hot == Hot::Type).map(|(r, _)| *r).unwrap_or_default();
        let (point, kind) = (win.screen(area.x, area.y), ask.kind);
        later(move || {
            if let Some(kind) = shell::choice(win, point, &labels, Some(kind)) {
                win.post(PICKED, 100 + kind, 0);
            }
        });
    }

    fn bin_menu(&mut self, win: Win, x: f32, y: f32) {
        let over = match self.at(x, y) {
            Some(Hot::Item(i)) => Some(i),
            _ if !self.grid.area.has(x, y) || self.entries.is_empty() => return,
            _ => None,
        };
        let labels = if over.is_some() { vec!["Put back".into(), "Delete for good".into()] } else { vec!["Empty the Recycle Bin".into()] };
        match over {
            Some(i) if !self.chosen.contains(&self.entries[i].path) => self.choose_only(i),
            None => self.chosen.clear(),
            _ => {}
        }
        let point = win.screen(x, y);
        later(move || {
            if let Some(picked) = shell::choice(win, point, &labels, None) {
                win.post(PICKED, if over.is_none() { 22 } else { 20 + picked }, 0);
            }
        });
    }

    fn archive_menu(&mut self, win: Win, x: f32, y: f32) {
        match self.at(x, y) {
            Some(Hot::Item(i)) if !self.chosen.contains(&self.entries[i].path) => self.choose_only(i),
            Some(Hot::Item(_)) => {}
            _ => self.chosen.clear(),
        }
        let point = win.screen(x, y);
        let items = if self.chosen.is_empty() {
            vec![Item::new(32, "Unpack everything").glyph("\u{E8B7}")]
        } else {
            vec![
                Item::new(30, "Open").glyph("\u{E8A7}").keys("Enter"),
                Item::line(),
                Item::new(31, "Copy").glyph("\u{E8C8}").keys("Ctrl+C"),
                Item::new(32, "Unpack").glyph("\u{E8B7}"),
            ]
        };
        later(move || {
            if let Some(picked) = popup::show(win, point, items) {
                win.post(PICKED, picked as usize, 0);
            }
        });
    }

    fn phone_menu(&mut self, win: Win, x: f32, y: f32) {
        match self.at(x, y) {
            Some(Hot::Item(i)) if !self.chosen.contains(&self.entries[i].path) => self.choose_only(i),
            Some(Hot::Item(_)) => {}
            _ => self.chosen.clear(),
        }
        let point = win.screen(x, y);
        let (takes_files, count) = (phone::takes_files(&self.here), self.chosen.len());
        let mut items = Vec::new();
        if count > 0 {
            items.push(Item::new(30, "Open").glyph("\u{E8A7}").keys("Enter"));
        }
        if takes_files && count > 0 {
            items.extend([
                Item::line(),
                Item::new(32, "Copy to this PC").glyph("\u{E896}"),
                Item::new(31, "Copy").glyph("\u{E8C8}").keys("Ctrl+C"),
                Item::line(),
                Item::new(33, "Rename").glyph("\u{E8AC}").keys("F2").off(count > 1),
                Item::new(21, "Delete for good").glyph("\u{E74D}").keys("Del"),
            ]);
        } else if takes_files {
            items.extend([
                Item::new(35, "New folder").glyph("\u{E8F4}"),
                Item::new(34, "Paste").glyph("\u{E77F}").keys("Ctrl+V").off(!shell::can_paste() || phone::has_copied()),
                Item::line(),
                Item::new(32, "Copy everything to this PC").glyph("\u{E896}").off(self.entries.is_empty()),
            ]);
        }
        if items.is_empty() {
            return;
        }
        later(move || {
            if let Some(picked) = popup::show(win, point, items) {
                win.post(PICKED, picked as usize, 0);
            }
        });
    }

    fn new_folder(&mut self, win: Win) {
        if self.in_bin() || self.is_fixed() {
            return;
        }
        let made = if phone::is(&self.here) { phone::new_folder(&self.here) } else { shell::new_folder(&self.here) };
        match made {
            Ok(path) => {
                self.expected = Some((path, true));
                self.load(win);
            }
            Err(e) => self.problem = Some(format!("No folder could be made here: {e}")),
        }
    }

    fn show_menu(&mut self, win: Win, at: (f32, f32), paths: Vec<PathBuf>, own: Vec<Item>) {
        let (here, point) = (self.here.clone(), win.screen(at.0, at.1));
        later(move || {
            let code = match shell::menu(win, &here, &paths, point, own, &|| ()) {
                Picked::Nothing => return,
                Picked::Open => 1,
                Picked::Rename => 2,
                Picked::Own(i) => 10 + i,
                Picked::Made(path) => {
                    MADE.set(Some(path));
                    3
                }
            };
            win.post(PICKED, code, paths.is_empty() as isize);
        });
    }

    fn picked(&mut self, win: Win, code: usize, background: bool) {
        match (code, background) {
            (20, _) => self.command(win, "undelete"),
            (21, _) => self.command(win, "delete"),
            (22, _) => later(|| modal(bin::empty)),
            (30, _) => self.open_chosen(win),
            (31, _) => self.command(win, "copy"),
            (32, _) => self.unpack(win),
            (33, _) => self.start_rename(),
            (34, _) => self.paste(win),
            (35, _) => self.new_folder(win),
            (100.., _) => self.choose_type(code - 100),
            (1, _) => self.open_chosen(win),
            (2, _) => self.start_rename(),
            (3, _) => {
                self.expected = MADE.take().map(|path| (path, true));
                self.load(win);
            }
            (10, true) => self.new_folder(win),
            (11, true) => self.toggle_hidden(),
            (10, false) => self.picks().first().into_iter().for_each(|p| new_window(win, p)),
            (11, false) => {
                self.picks().first().into_iter().for_each(|p| places::toggle_pin(p));
                self.places = places::all();
            }
            _ => {}
        }
    }

    fn toggle_hidden(&mut self) {
        self.taste.hidden ^= true;
        self.keep_taste();
        if self.ask.is_none() && !cfg!(test) {
            shell::show_hidden_everywhere(self.taste.hidden);
        }
        self.arrange();
    }

    fn menu_at(&mut self, win: Win, x: f32, y: f32) {
        match self.at(x, y) {
            Some(Hot::Item(_)) | None if self.in_bin() => self.bin_menu(win, x, y),
            Some(Hot::Item(_)) | None if self.inside.is_some() => self.archive_menu(win, x, y),
            Some(Hot::Item(_)) | None if phone::is(&self.here) => self.phone_menu(win, x, y),
            Some(Hot::Place(i)) if self.places[i].kind == Kind::Phone => {}
            Some(Hot::Item(i)) => {
                if !self.chosen.contains(&self.entries[i].path) {
                    self.choose_only(i);
                }
                let paths = self.picks();
                let single_folder = paths.len() == 1 && self.entries[i].folder;
                let pinned = self.places.iter().any(|p| p.kind == Kind::Pinned && p.path == paths[0]);
                let side = if pinned { Item::new(2, "Remove from the sidebar").glyph("\u{E77A}") } else { Item::new(2, "Add to the sidebar").glyph("\u{E718}") };
                let own = if single_folder { vec![Item::new(1, "Open in a new window").glyph("\u{E78B}"), side] } else { Vec::new() };
                self.show_menu(win, (x, y), paths, own);
            }
            Some(Hot::Place(i)) => {
                let (path, here, point) = (self.places[i].path.clone(), self.here.clone(), win.screen(x, y));
                let pinned = self.places[i].kind == Kind::Pinned;
                later(move || {
                    let own = if pinned { vec![Item::new(1, "Remove from the sidebar").glyph("\u{E77A}")] } else { Vec::new() };
                    match shell::menu(win, &here, std::slice::from_ref(&path), point, own, &|| ()) {
                        Picked::Own(_) => places::toggle_pin(&path),
                        Picked::Open => new_window(win, &path),
                        _ => {}
                    }
                    win.post(CHANGED, 1, 0);
                });
            }
            None if self.grid.area.has(x, y) => {
                self.chosen.clear();
                let hidden = if self.taste.hidden { Item::new(2, "Hide hidden files").glyph("\u{ED1A}") } else { Item::new(2, "Show hidden files").glyph("\u{E7B3}") };
                self.show_menu(win, (x, y), Vec::new(), vec![Item::new(1, "New folder").glyph("\u{E8F4}"), hidden]);
            }
            _ => {}
        }
    }

    fn click(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => self.leave(win),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Back => self.step_back(win, false),
            Hot::Forward => self.step_back(win, true),
            Hot::Layout => {
                self.taste.grid ^= true;
                self.keep_taste();
                self.shuffle.begin(-self.scroll.x());
                self.leaving.clear();
                self.scroll = Scroll::default();
                self.arrival = Arrival::Relaid;
                self.arrive = Spring { x: 0.0, v: 0.0, to: 1.0 };
            }
            Hot::ClearFind => {
                self.find.clear();
                self.field = None;
                self.find_changed(win);
            }
            Hot::Path => {
                let path = self.here.to_string_lossy().into_owned();
                self.field = Some(Field::Path(Input::new(&path, path.len())));
            }
            Hot::Crumb(i) => {
                if let Some(folder) = self.here.ancestors().nth(i) {
                    self.go(win, folder.into());
                }
            }
            Hot::Place(i) => {
                let path = self.places[i].path.clone();
                self.go(win, path);
            }
            Hot::By(by) => {
                self.taste.down = if by == self.taste.by { !self.taste.down } else { by != By::Name };
                self.taste.by = by;
                self.keep_taste();
                self.arrange();
            }
            Hot::PutBack => self.command(win, "undelete"),
            Hot::Unpack => self.unpack(win),
            Hot::Empty => later(|| modal(bin::empty)),
            Hot::Type => self.type_menu(win),
            Hot::Misfits => {
                if let Some(kind) = self.ask.as_ref().and_then(Ask::type_for_all) {
                    self.choose_type(kind);
                }
            }
            Hot::Cancel => self.leave(win),
            Hot::Done => self.confirm(win),
            Hot::NewFolder => self.new_folder(win),
            Hot::Find | Hot::Name | Hot::Item(_) => {}
        }
    }

    /// So that the next window looks the same. Choosing files for another program leaves no traces.
    fn keep_taste(&self) {
        if self.ask.is_none() && !cfg!(test) {
            let _ = std::fs::write(Taste::file(), self.taste.write());
        }
    }

    fn leave(&mut self, win: Win) {
        if self.ask.is_some() {
            return self.answer(win, &[]);
        }
        if !win.maximised() && !win.minimised() {
            self.taste.size = win.outer_size();
        }
        self.keep_taste();
        // Must happen while Windows' services still run; at the very end of the program it hangs.
        self.listing = None;
        kit::window::quit();
    }

    /// Goes to a typed path, or opens the file it names.
    fn go_typed(&mut self, win: Win, text: &str) {
        let text = expand(text.trim().trim_matches('"'));
        let path = PathBuf::from(if text.ends_with(':') { format!("{text}\\") } else { text });
        self.field = None;
        let Some(is_folder) = shell::is_folder(&path) else { return self.problem = Some(format!("{} does not answer", path.display())) };
        if is_folder || self.ask.is_none() && (bin::is(&path) || phone::is(&path) || archive::split(&path).is_some_and(|(archive, inside)| !inside.is_empty() || archive::opens(&archive))) {
            self.go(win, tidy(&path));
        } else if self.ask.is_some() {
            self.go_near(win, &path);
        } else if path.is_file() || path.to_string_lossy().contains(':') && !path.is_absolute() {
            shell::open(win, &path);
        } else if !path.as_os_str().is_empty() {
            self.problem = Some(format!("{} was not found", path.display()));
        }
    }

    /// Shows a file whose whole path was typed while choosing one.
    fn go_near(&mut self, win: Win, path: &Path) {
        match path.parent().filter(|_| path.is_file()) {
            Some(folder) if folder == self.here => {
                self.expected = Some((path.into(), false));
                self.expect(win);
            }
            Some(folder) => {
                self.expected = Some((path.into(), false));
                self.go(win, folder.into());
            }
            None => self.problem = Some(format!("{} was not found", path.display())),
        }
    }

    fn field_key(&mut self, win: Win, key: u16) -> bool {
        let enter = key == VK_RETURN.0;
        if key == VK_ESCAPE.0 {
            match self.field.take() {
                None | Some(Field::Save) => return false,
                Some(Field::Find) if !self.find.is_empty() => {
                    self.find.clear();
                    self.find_changed(win);
                }
                _ => {}
            }
            return true;
        }
        match &mut self.field {
            None => false,
            Some(Field::Name(..)) if enter || key == VK_TAB.0 => {
                self.finish_rename(win);
                true
            }
            Some(Field::Name(_, input)) => input.key(key) || !key_down(VK_MENU),
            Some(Field::Path(input)) if enter => {
                let text = input.text().to_string();
                self.go_typed(win, &text);
                true
            }
            Some(Field::Path(input)) => input.key(key) || !key_down(VK_MENU),
            Some(Field::Save) if enter => {
                self.confirm(win);
                true
            }
            Some(Field::Save) if key == VK_TAB.0 || key == VK_UP.0 || key == VK_DOWN.0 => {
                self.field = None;
                self.move_cursor(self.cursor as isize);
                true
            }
            Some(Field::Save) => match &mut self.ask {
                Some(ask) => {
                    ask.replaces = None;
                    ask.name.key(key) || !key_down(VK_MENU) && !key_down(VK_CONTROL)
                }
                None => false,
            },
            // From the search field the keyboard moves on to the results.
            Some(Field::Find) if enter || key == VK_DOWN.0 || key == VK_TAB.0 => {
                self.field = None;
                self.chosen.clear();
                self.cursor = 0;
                self.move_cursor(0);
                if enter {
                    self.open_chosen(win);
                }
                true
            }
            Some(Field::Find) => {
                let before = self.find.text().to_string();
                let taken = self.find.key(key);
                if self.find.text() != before {
                    self.find_changed(win);
                }
                taken
            }
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        if self.field_key(win, key) {
            return;
        }
        let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), key_down(VK_MENU));
        let (at, across) = (self.cursor as isize, if self.taste.grid { self.grid.columns as isize } else { 1 });
        let page = (self.grid.area.h / self.grid.cell.1.max(1.0)) as isize * self.grid.columns as isize;
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.ask.is_some() => self.leave(win),
            VK_ESCAPE => self.chosen.clear(),
            VK_LEFT if alt => self.step_back(win, false),
            VK_RIGHT if alt => self.step_back(win, true),
            VK_UP if alt => self.go_up(win),
            VK_BACK => self.step_back(win, false),
            VK_RETURN if alt => self.command(win, "properties"),
            VK_RETURN => self.open_chosen(win),
            VK_LEFT if self.taste.grid => self.move_cursor(at - 1),
            VK_RIGHT if self.taste.grid => self.move_cursor(at + 1),
            VK_UP => self.move_cursor(at - across),
            VK_DOWN => self.move_cursor(at + across),
            VK_PRIOR => self.move_cursor(at - page),
            VK_NEXT => self.move_cursor(at + page),
            VK_HOME if !self.entries.is_empty() => self.go_to(0),
            VK_END if !self.entries.is_empty() => self.go_to(isize::MAX),
            VK_F2 => self.start_rename(),
            VK_F5 => {
                self.places = self.places_now();
                self.load(win);
            }
            VK_DELETE => self.command(win, "delete"),
            VK_A if ctrl && self.takes_several() => self.chosen = self.entries.iter().map(|e| e.path.clone()).collect(),
            VK_C if ctrl && shift => {
                let lines: Vec<String> = self.picks().iter().map(|p| p.display().to_string()).collect();
                kit::input::copy(&lines.join("\r\n"));
            }
            VK_C if ctrl => self.command(win, "copy"),
            VK_X if ctrl => self.command(win, "cut"),
            VK_V if ctrl => self.paste(win),
            VK_Z if ctrl => work::undo(win, shift),
            VK_Y if ctrl => work::undo(win, true),
            VK_N if ctrl && shift => self.new_folder(win),
            VK_N if ctrl => new_window(win, &self.here),
            VK_W if ctrl => self.leave(win),
            VK_F if ctrl => self.field = Some(Field::Find),
            VK_F3 => self.field = Some(Field::Find),
            VK_L if ctrl => self.click(win, Hot::Path),
            VK_D if alt => self.click(win, Hot::Path),
            VK_H if ctrl => self.toggle_hidden(),
            VK_1 if ctrl && !self.taste.grid => self.click(win, Hot::Layout),
            VK_2 if ctrl && self.taste.grid => self.click(win, Hot::Layout),
            _ => {}
        }
    }

    fn go_up(&mut self, win: Win) {
        if let Some(parent) = self.here.parent().filter(|p| !p.as_os_str().is_empty()) {
            self.go(win, parent.into());
        }
    }

    fn char(&mut self, win: Win, c: char) {
        match &mut self.field {
            Some(Field::Name(_, input)) => {
                if !r#"\/:*?"<>|"#.contains(c) {
                    input.char(c);
                }
            }
            Some(Field::Path(input)) => input.char(c),
            // Enter also arrives as a letter, and must not take back what it has just asked.
            Some(Field::Save) if !c.is_control() => {
                if let (Some(ask), false) = (&mut self.ask, r#"/*?"<>|"#.contains(c)) {
                    ask.replaces = None;
                    ask.name.char(c);
                }
            }
            Some(Field::Find) if !c.is_control() => {
                self.find.char(c);
                self.find_changed(win);
            }
            None if !c.is_control() => self.jump_to(c),
            _ => {}
        }
    }

    /// Typing a few letters chooses the first file that starts with them. The beginning of a path is one.
    fn jump_to(&mut self, c: char) {
        if self.typed.1.elapsed() > Duration::from_millis(900) {
            self.typed.0.clear();
        }
        self.typed.0.extend(c.to_lowercase());
        self.typed.1 = Instant::now();
        let typed = &self.typed.0;
        let is_drive = typed.len() == 2 && typed.ends_with(':') && typed.starts_with(|c: char| c.is_ascii_alphabetic());
        if is_drive || typed == r"\\" {
            let mut input = Input::default();
            typed.to_uppercase().chars().for_each(|c| input.char(c));
            self.field = Some(Field::Path(input));
        } else if let Some(at) = self.entries.iter().position(|e| e.name.to_lowercase().starts_with(typed)) {
            self.choose_only(at);
            self.reveal(at);
        }
    }

    fn down(&mut self, win: Win, button: Button, x: f32, y: f32) {
        let hot = self.at(x, y);
        match (&mut self.field, hot) {
            (Some(Field::Name(path, input)), Some(Hot::Item(i))) if self.entries[i].path == *path => {
                let left = self.naming_area(i).x + 6.0;
                if let Some(Field::Name(_, input)) = &mut self.field {
                    input.click(&mut self.text, LABEL, left, x);
                }
                return;
            }
            (Some(Field::Path(input)), Some(Hot::Path)) => return input.click(&mut self.text, PLAIN, SIDE + 96.0, x),
            (Some(Field::Name(..)), _) => self.finish_rename(win),
            _ => self.field = None,
        }
        if let (Some(Hot::Name), Some(ask)) = (hot, &mut self.ask) {
            self.field = Some(Field::Save);
            let area = self.hot.iter().find(|(_, h)| *h == Hot::Name).map(|(r, _)| *r).unwrap_or_default();
            return ask.name.click(&mut self.text, PLAIN, area.x + 14.0, x);
        }
        if hot == Some(Hot::Find) {
            self.field = Some(Field::Find);
            let area = self.hot.iter().find(|(_, h)| *h == Hot::Find).map(|(r, _)| *r).unwrap_or_default();
            return self.find.click(&mut self.text, PLAIN, area.x + 32.0, x);
        }
        match (button, hot) {
            (Button::Back, _) => self.step_back(win, false),
            (Button::Forward, _) => self.step_back(win, true),
            (Button::Left, Some(Hot::Item(i))) => {
                let path = self.entries[i].path.clone();
                let mut alone = false;
                let several = self.takes_several();
                if key_down(VK_SHIFT) && several {
                    self.choose_to(i);
                } else if key_down(VK_CONTROL) && several {
                    if !self.chosen.remove(&path) {
                        self.chosen.insert(path);
                    }
                    (self.cursor, self.anchor) = (i, i);
                } else if self.chosen.contains(&path) {
                    alone = true;
                } else {
                    self.choose_only(i);
                }
                self.suggest(i);
                self.press = Some(Press { at: (x, y), on: Some(i), alone, before: HashSet::new() });
                win.capture(true);
            }
            (Button::Right, Some(Hot::Item(i))) => {
                if !self.chosen.contains(&self.entries[i].path) {
                    self.choose_only(i);
                }
                self.press = Some(Press { at: (x, y), on: Some(i), alone: false, before: HashSet::new() });
                win.capture(true);
            }
            (Button::Left, None) if self.grid.area.has(x, y) => {
                if !key_down(VK_CONTROL) && !key_down(VK_SHIFT) {
                    self.chosen.clear();
                }
                if self.takes_several() {
                    let before = self.chosen.clone();
                    self.press = Some(Press { at: (x, y + self.scroll.x()), on: None, alone: false, before });
                    win.capture(true);
                }
            }
            _ => {}
        }
    }

    /// Grows the selection box, or turns a press on a file into a drag.
    fn pull(&mut self, win: Win, x: f32, y: f32) {
        let Some(press) = &self.press else { return };
        if press.on.is_some() {
            if (x - press.at.0).hypot(y - press.at.1) > 6.0 {
                win.capture(false);
                self.press = None;
                let paths = self.picks();
                if let Some(place) = self.inside.clone() {
                    let picks = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).filter_map(|e| Some((self.names_of(std::slice::from_ref(&e.path)).pop()?, e.folder))).collect();
                    later(move || unpack::drag(win, place, picks));
                } else if phone::takes_files(&self.here) {
                    let picks = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).map(|e| (e.name.clone(), e.folder)).collect();
                    let drops = self.drops.clone();
                    later(move || {
                        let Ok(folder) = archive::aside(Path::new("From a phone")) else { return };
                        let into = folder.clone();
                        // What comes from a phone need not go back there.
                        drops.borrow_mut().own = true;
                        unpack::drag_later(win, &folder, picks, move || phone::fetch(&paths, &into, Meets::Replaces).is_some());
                        drops.borrow_mut().own = false;
                    });
                } else if !self.in_bin() && !phone::is(&self.here) {
                    later(move || shell::drag(win, &paths));
                }
            }
            return;
        }
        let area = self.grid.area;
        let (x, y) = (x.clamp(area.x, area.right()), y.clamp(area.y, area.bottom()));
        let from = (press.at.0, press.at.1 - self.scroll.x());
        let band = Rect::new(x.min(from.0), y.min(from.1), (x - from.0).abs(), (y - from.1).abs());
        let mut chosen = press.before.clone();
        for i in 0..self.entries.len() {
            let r = self.body_of(i);
            if r.x < band.right() && r.right() > band.x && r.y < band.bottom() && r.bottom() > band.y {
                chosen.insert(self.entries[i].path.clone());
                self.cursor = i;
            }
        }
        self.chosen = chosen;
        self.band = Some(band);
    }

    fn up(&mut self, win: Win, button: Button, x: f32, y: f32) {
        self.band = None;
        if let Some(press) = self.press.take() {
            win.capture(false);
            if let (Some(i), true) = (press.on, press.alone) {
                self.choose_only(i);
            }
            if button != Button::Right {
                return;
            }
        }
        match (button, self.at(x, y)) {
            (Button::Left, Some(hot)) => self.click(win, hot),
            (Button::Middle, Some(Hot::Item(i))) if self.entries[i].folder => new_window(win, &self.entries[i].path),
            (Button::Middle, Some(Hot::Place(i))) => new_window(win, &self.places[i].path),
            (Button::Right, _) => self.menu_at(win, x, y),
            _ => {}
        }
    }
}

/// Opens another window of this program.
fn new_window(_: Win, folder: &Path) {
    if let Ok(program) = std::env::current_exe() {
        let _ = std::process::Command::new(program).arg(folder).spawn();
    }
}

/// The path with backslashes only; Windows finds no icons under names typed with a slash.
pub fn tidy(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().replace('/', "\\")).components().collect()
}

/// Fills in names such as %appdata%.
fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut out = parts.next().unwrap_or_default().to_string();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.next()) {
            (Ok(value), Some(rest)) => out += &(value + rest),
            (_, rest) => out += &format!("%{name}{}", rest.map_or(String::new(), |r| format!("%{r}"))),
        }
    }
    out
}

/// Asking the devices takes a moment, so it is done on a thread.
fn look_for_phones(win: Win) {
    let window = win.hwnd.0 as isize;
    std::thread::spawn(move || {
        phone::look();
        Win { hwnd: HWND(window as *mut _) }.post(PHONES, 0, 0);
    });
}

/// Where the path is, and where the search. In a narrow window that one is only a sign until it is wanted, and then
/// it takes the room of the path.
fn head_areas(w: f32, is_searching: bool) -> (Rect, Rect) {
    const FIELD: f32 = 196.0;
    const PATH: f32 = 150.0;
    let (left, right, y) = (SIDE + 82.0, w - 176.0, HEADER / 2.0 - 16.0);
    let is_narrow = right - left < FIELD + PATH;
    let wide = match is_narrow {
        true if is_searching => right - left,
        true => 36.0,
        false => FIELD,
    };
    let search = Rect::new(right - wide, y, wide, 32.0);
    (Rect::new(left, y, (search.x - 14.0 - left).max(0.0), 32.0), search)
}

impl View for Files {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                self.icons.start(win, PICTURES);
                self.ask.iter().for_each(|ask| ask.belong(win));
                let here = std::mem::take(&mut self.here);
                self.open_folder(win, here);
                win.timer(ARRIVED, 250, 0);
                look_for_phones(win);
            }
            Event::User(PHONES, ..) => {
                let phones = |places: &[Place]| places.iter().filter(|place| place.kind == Kind::Phone).map(|place| place.path.clone()).collect::<Vec<_>>();
                let places = self.places_now();
                if phones(&places) == phones(&self.places) {
                    return;
                }
                self.places = places;
                if phone::is(&self.here) {
                    self.load(win);
                }
            }
            // Settings or another window may have changed it.
            Event::User(WM_SETTINGCHANGE, ..) => {
                let hidden = Taste::load().hidden;
                if self.ask.is_some() || hidden == self.taste.hidden {
                    return;
                }
                self.taste.hidden = hidden;
                self.arrange();
            }
            // One stick or phone brings many of these.
            Event::User(WM_DEVICECHANGE, ..) => return win.timer(PLUGGED, 600, 100),
            Event::Timer(PLUGGED) => {
                win.stop_timer(PLUGGED);
                self.places = self.places_now();
                look_for_phones(win);
            }
            Event::Timer(AGAIN) => {
                win.stop_timer(AGAIN);
                if !phone::is(&self.here) {
                    return;
                }
                self.load(win);
            }
            // Telling Explorer about the window takes several frames, which would show while it appears.
            Event::Timer(ARRIVED) => {
                win.stop_timer(ARRIVED);
                if self.ask.is_some() {
                    return;
                }
                self.listing = Listing::new(win, &self.here, self.address.take(), WISHED, self.wishes.clone()).ok();
                return;
            }
            Event::User(LOADED, ..) => match self.loading.take() {
                Some(answer) => match answer.try_recv() {
                    Ok((result, is_all)) => {
                        self.loaded(win, result);
                        if !is_all {
                            // More pours in; gliding would never let them rest.
                            self.shuffle.forget();
                            self.loading = Some(answer);
                        }
                    }
                    Err(_) => self.loading = Some(answer),
                },
                None => return,
            },
            Event::User(CHANGED, places, _) => {
                if places == 1 {
                    self.places = self.places_now();
                }
                self.load(win);
            }
            Event::User(ABOVE, ..) => {
                if !self.here.is_dir() {
                    self.load(win);
                }
            }
            // Emptying a full bin brings hundreds of these.
            Event::User(BIN, ..) => return win.timer(SETTLED, 200, 50),
            Event::Timer(SETTLED) => {
                win.stop_timer(SETTLED);
                if !self.in_bin() {
                    return;
                }
                self.load(win);
            }
            Event::User(FOUND, ..) => {
                self.found.append(&mut self.search.found.lock().unwrap());
                self.arrange();
                // Results pour in; gliding would never let them rest.
                self.shuffle.forget();
            }
            Event::User(PICTURES, ..) => self.icons.collect(),
            Event::User(UNPACKED, _, folder) => {
                let folder = unsafe { Box::from_raw(folder as *mut PathBuf) };
                self.go(win, *folder);
            }
            Event::User(TAKEN, _, paths) => {
                let paths = unsafe { Box::from_raw(paths as *mut Vec<PathBuf>) };
                later(move || modal(|| shell::command(win, &paths, "copy", false)));
            }
            Event::User(SCROLL, _, by) => {
                let (now, most) = (self.scroll.x(), self.furthest());
                self.scroll.wheel((by as f32).clamp(-now.max(0.0), (most - now).max(0.0)), most);
            }
            Event::User(WISHED, ..) => {
                let wish = self.wishes.borrow_mut().pop();
                self.expected = wish.map(|path| (path, false));
                self.expect(win);
                win.focus();
            }
            Event::User(PICKED, code, background) => self.picked(win, code, background == 1),
            Event::Move(x, y) => {
                self.mouse = (x, y);
                self.pull(win, x, y);
                self.over = self.at(x, y);
                self.magnet.follow(x, y, x < SIDE || self.taste.grid && self.grid.area.has(x, y));
            }
            Event::Leave => {
                self.over = None;
                self.magnet.release();
            }
            Event::Down(button, x, y) => {
                self.problem = self.problem.take().filter(|_| self.all.is_empty());
                self.down(win, button, x, y);
            }
            Event::Up(button, x, y) => self.up(win, button, x, y),
            Event::Double(x, y) => match self.at(x, y) {
                Some(Hot::Item(i)) if self.field.is_none() => {
                    self.press = None;
                    self.open_entry(win, i);
                }
                _ => self.down(win, Button::Left, x, y),
            },
            Event::Wheel(turns) => {
                self.scroll.wheel(-turns * 96.0, self.furthest());
                self.pull(win, self.mouse.0, self.mouse.1);
            }
            Event::Key(key) => self.key(win, key),
            Event::Char(c) => self.char(win, c),
            Event::Active(false) => {
                self.finish_rename(win);
                self.press = None;
                self.band = None;
            }
            Event::Close => self.leave(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt, win.maximised())
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }
}

impl Files {
    fn draw(&mut self, c: &mut Canvas, dt: f32, maximised: bool) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let head = if self.taste.grid { 0.0 } else { COLUMNS };
        let area = Rect::new(SIDE + EDGE, HEADER + head, w - SIDE - EDGE * 2.0, h - HEADER - head - self.foot());
        let columns = self.grid.columns;
        self.grid = if self.taste.grid {
            let columns = (area.w / TILE.0).floor().max(1.0);
            Grid { area, columns: columns as usize, cell: (area.w / columns, TILE.1) }
        } else {
            Grid { area, columns: 1, cell: (area.w, ROW) }
        };
        // In a window of another width the files find other neighbours.
        if self.taste.grid && columns > 1 && columns != self.grid.columns {
            self.shuffle.begin_within(TILE.0 * 2.0);
        }
        if std::mem::take(&mut self.turning) && columns > 0 {
            self.last = Some(c.cut(Rect::new(SIDE, HEADER, w - SIDE, h - HEADER - self.foot())));
        }
        let mut moving = self.scroll.step(dt, self.furthest()) | self.arrive.step(dt, 0.40, 0.86) | self.magnet.step(dt, 0.8);
        self.shuffle.step(dt);
        self.leaving.iter_mut().for_each(|leaving| leaving.age += dt);
        self.leaving.retain(|leaving| leaving.age < LEAVES);
        moving |= !self.leaving.is_empty();
        c.clear(theme::sheet());
        self.hot.clear();
        if self.taste.grid { self.tiles(c) } else { self.rows(c) }
        moving |= self.shuffle.moving();
        self.leavings(c);
        self.last = self.last.take().filter(|_| self.arrive.x < 0.5);
        if let Some(last) = &self.last {
            c.paste(last, SIDE as i32, HEADER as i32, 1.0 - self.arrive.x * 2.0);
        }
        self.scrollbar(c);
        self.message(c);
        moving |= self.sidebar(c, h, dt);
        self.header(c, w, maximised);
        if self.ask.is_some() { self.chooser(c, w, h) } else { self.footer(c, w, h) }
        self.mark_drops();
        self.icons.tidy();
        moving
    }

    /// Tells the drop handler which folders are where.
    fn mark_drops(&mut self) {
        let mut areas: Vec<_> = (self.visible()).filter(|i| self.entries[*i].folder && !self.in_bin() && self.inside.is_none()).map(|i| (self.body_of(i), self.entries[i].path.clone())).collect();
        areas.retain(|(r, _)| self.grid.area.has(r.centre().0, r.centre().1));
        let places = self.hot.iter().filter_map(|(r, hot)| match hot {
            Hot::Place(i) => Some((*r, self.places[*i].path.clone())),
            _ => None,
        });
        areas.extend(places);
        let mut drops = self.drops.borrow_mut();
        (drops.areas, drops.list) = (areas, Some((self.grid.area, SCROLL)));
    }

    fn is_drop_target(&self, path: &Path) -> bool {
        self.drops.borrow().over.as_deref() == Some(path)
    }

    fn sidebar(&mut self, c: &mut Canvas, h: f32, dt: f32) -> bool {
        c.fill(Rect::new(0.0, 0.0, SIDE, h), 0.0, theme::side());
        c.fill(Rect::new(SIDE - 1.0, 0.0, 1.0, h), 0.0, theme::line());
        let mut y = HEADER - 6.0;
        let (mut last, mut areas) = (Kind::Folder, Vec::new());
        for (i, place) in self.places.iter().enumerate() {
            let drive = matches!(place.kind, Kind::Drive(_));
            if drive != matches!(last, Kind::Drive(_)) || place.kind == Kind::Bin {
                y += 10.0;
            }
            last = place.kind;
            let r = Rect::new(10.0, y, SIDE - 20.0, if drive { 50.0 } else { PLACE });
            y += r.h + 1.0;
            if y > h {
                break;
            }
            areas.push((r, i));
        }
        let mut moving = false;
        let open = areas.iter().find(|(_, i)| self.places[*i].path == self.here).map(|(r, _)| (r.y, r.bottom()));
        if let Some((low, high)) = open {
            if self.marked { self.mark.go(low, high) } else { self.mark.jump(low, high) }
            moving = self.mark.step(dt);
            c.fill(Rect::new(10.0, self.mark.low.x, SIDE - 20.0, self.mark.high.x - self.mark.low.x), 9.0, theme::press().fade(0.8));
        }
        self.marked = open.is_some();
        for (r, i) in areas {
            let place = &self.places[i];
            if self.over == Some(Hot::Place(i)) && place.path != self.here {
                c.fill(r, 9.0, theme::hover());
            }
            if self.is_drop_target(&place.path) {
                c.stroke(r, 9.0, 2.0, theme::accent());
            }
            let line = r.y + if matches!(place.kind, Kind::Drive(_)) { 16.0 } else { PLACE / 2.0 };
            let grown = 1.0 + 0.3 * self.magnet.pull(r.x + 20.0, line, 60.0, 0.0).strength;
            self.text.draw_zoomed(c, place.glyph, Style::icon(15.0), (r.x + 20.0, line), grown, Align::Centre, theme::accent());
            self.text.draw_fit(c, &place.name, PLAIN, (r.x + 38.0, line - 0.5), r.w - 46.0, theme::ink());
            if let Kind::Drive(full) = place.kind {
                self.text.draw_fit(c, &place.note, Style::ui(11.0, 400), (r.x + 38.0, r.y + 32.0), r.w - 46.0, theme::muted());
                let track = Rect::new(r.x + 38.0, r.y + 42.0, r.w - 50.0, 3.0);
                c.fill(track, 1.5, theme::shade(22));
                c.fill(Rect { w: (track.w * full).max(3.0), ..track }, 1.5, theme::accent());
            }
            self.hot.push((r, Hot::Place(i)));
        }
        moving
    }

    fn icon_button(&mut self, c: &mut Canvas, x: f32, glyph: &str, size: f32, hot: Hot, on: bool) {
        let area = Rect::around(x, HEADER / 2.0, 32.0, 32.0);
        if on && self.over == Some(hot) {
            c.fill(area, 9.0, theme::hover());
        }
        let ink = if on { theme::ink() } else { theme::faint() };
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, ink);
        self.hot.push((area, hot));
    }

    fn header(&mut self, c: &mut Canvas, w: f32, maximised: bool) {
        c.fill(Rect::new(SIDE, 0.0, w - SIDE, HEADER - 2.0), 0.0, theme::sheet());
        self.icon_button(c, SIDE + 28.0, "\u{E76B}", 13.0, Hot::Back, !self.past.is_empty());
        self.icon_button(c, SIDE + 60.0, "\u{E76C}", 13.0, Hot::Forward, !self.future.is_empty());
        let (path, search) = head_areas(w, matches!(self.field, Some(Field::Find)) || !self.find.is_empty());
        if path.w > 0.0 {
            self.crumbs(c, path);
        }
        self.finder(c, search);
        self.icon_button(c, w - 152.0, if self.taste.grid { "\u{E8FD}" } else { "\u{F0E2}" }, 15.0, Hot::Layout, true);
        match self.ask {
            Some(_) => self.icon_button(c, w - 102.0, "\u{E8F4}", 14.0, Hot::NewFolder, true),
            None => self.icon_button(c, w - 102.0, "\u{E921}", 10.5, Hot::Minimise, true),
        }
        self.icon_button(c, w - 68.0, if maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, true);
        self.icon_button(c, w - 34.0, "\u{E8BB}", 10.5, Hot::Close, true);
    }

    /// The path as clickable folder names, or as text while it is being typed.
    fn crumbs(&mut self, c: &mut Canvas, area: Rect) {
        if let Some(Field::Path(input)) = &self.field {
            c.fill(area, 10.0, theme::side());
            c.stroke(area, 10.0, 1.5, theme::accent());
            input.draw(c, &mut self.text, PLAIN, Rect::new(area.x + 14.0, area.y, area.w - 28.0, area.h), theme::ink());
            return self.hot.push((area, Hot::Path));
        }
        let names: Vec<String> = self.here.ancestors().filter(|a| !a.as_os_str().is_empty()).map(name_of).collect();
        let mut wide = Vec::new();
        let mut room = area.w - 24.0;
        for (i, name) in names.iter().enumerate() {
            let style = if i == 0 { TITLE } else { PLAIN };
            let each = (self.text.width(name, style).min(220.0) + 16.0).min(area.w);
            if i > 0 && each + 12.0 > room {
                break;
            }
            room -= each + 12.0;
            wide.push(each);
        }
        // The empty rest of the bar moves the window; its last bit opens the text form.
        let mut x = area.x;
        for i in (0..wide.len()).rev() {
            let r = Rect::new(x, area.y + 2.0, wide[i], area.h - 4.0);
            if i > 0 && self.over == Some(Hot::Crumb(i)) {
                c.fill(r, 8.0, theme::hover());
            }
            let (style, ink) = if i == 0 { (TITLE, theme::ink()) } else { (PLAIN, theme::muted()) };
            self.text.draw_fit(c, &names[i], style, (r.x + 8.0, r.centre().1 - 0.5), wide[i] - 15.0, ink);
            self.hot.push((r, if i == 0 { Hot::Path } else { Hot::Crumb(i) }));
            x = r.right();
            if i > 0 {
                self.text.draw(c, "\u{E76C}", Style::icon(8.0), (x + 6.0, area.centre().1), Align::Centre, theme::faint());
                x += 12.0;
            }
        }
    }

    fn finder(&mut self, c: &mut Canvas, area: Rect) {
        let active = matches!(self.field, Some(Field::Find));
        c.fill(area, 16.0, theme::side());
        c.stroke(area, 16.0, if active { 1.5 } else { 1.0 }, if active { theme::accent() } else { theme::line() });
        self.text.draw(c, "\u{E721}", Style::icon(12.5), (area.x + 18.0, area.centre().1), Align::Centre, theme::muted());
        let inner = Rect::new(area.x + 32.0, area.y, area.w - 58.0, area.h);
        self.hot.push((area, Hot::Find));
        if active || !self.find.is_empty() {
            let (find, text) = (&self.find, &mut self.text);
            if active {
                find.draw(c, text, PLAIN, inner, theme::ink());
            } else {
                text.draw_fit(c, find.text(), PLAIN, (inner.x, inner.centre().1 - 0.5), inner.w, theme::ink());
            }
        } else if inner.w > 0.0 {
            self.text.draw(c, "Search", PLAIN, (inner.x, inner.centre().1 - 0.5), Align::Left, theme::faint());
        }
        if !self.find.is_empty() {
            let cross = Rect::around(area.right() - 17.0, area.centre().1, 24.0, 24.0);
            self.text.draw(c, "\u{E711}", Style::icon(9.0), cross.centre(), Align::Centre, theme::muted());
            self.hot.push((cross, Hot::ClearFind));
        }
    }

    fn message(&mut self, c: &mut Canvas) {
        let empty = match (&self.problem, self.entries.is_empty()) {
            (Some(problem), true) => problem.as_str(),
            (_, true) if self.loading.is_some() => "Opening\u{2026}",
            (_, true) if !self.find.is_empty() => "Nothing found",
            (_, true) if self.in_bin() => "The Recycle Bin is empty",
            (_, true) if self.inside.is_some() => "This archive is empty",
            (_, true) if self.ask.as_ref().is_some_and(|ask| ask.mode == Mode::Folder) => "No folders in here",
            (_, true) if !self.all.is_empty() => "Nothing that fits in here",
            (_, true) => "This folder is empty",
            _ => return,
        };
        let (x, y) = self.grid.area.centre();
        self.text.draw(c, empty, Style::ui(14.0, 400), (x, y - 20.0), Align::Centre, theme::muted());
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        c.fill(Rect::new(SIDE, h - FOOTER, w - SIDE, FOOTER), 0.0, theme::sheet());
        let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
        let bytes: u64 = chosen.iter().filter(|e| !e.folder).map(|e| e.size).sum();
        let count = |n: usize| if n == 1 { "1 item".to_string() } else { format!("{n} items") };
        let note = match (&self.problem, chosen.len()) {
            (Some(problem), _) if !self.entries.is_empty() => problem.clone(),
            (_, 0) => count(self.entries.len()),
            (_, n) if bytes > 0 => format!("{n} of {} chosen, {}", count(self.entries.len()), kit::amount(bytes)),
            (_, n) => format!("{n} of {} chosen", count(self.entries.len())),
        };
        let y = h - FOOTER / 2.0 - 1.0;
        self.text.draw(c, &note, SMALL, ((SIDE + w) / 2.0, y), Align::Centre, theme::muted());
        let offer = match (self.in_bin(), self.inside.is_some(), self.chosen.is_empty()) {
            _ if self.entries.is_empty() => None,
            (true, _, true) => Some(("Empty", Hot::Empty)),
            (true, _, false) => Some(("Put back", Hot::PutBack)),
            _ if phone::is(&self.here) => match (phone::takes_files(&self.here), self.chosen.is_empty()) {
                (false, _) => None,
                (_, true) => Some(("Copy everything to this PC", Hot::Unpack)),
                (_, false) => Some(("Copy to this PC", Hot::Unpack)),
            },
            (_, true, true) => Some(("Unpack everything", Hot::Unpack)),
            (_, true, false) => Some(("Unpack", Hot::Unpack)),
            _ => None,
        };
        if let Some((label, hot)) = offer {
            let wide = self.text.width(label, BUTTON) + 24.0;
            let area = Rect::new(w - EDGE - wide, y - 13.0, wide, 26.0);
            if self.over == Some(hot) {
                c.fill(area, 8.0, theme::hover());
            }
            self.text.draw(c, label, BUTTON, (area.centre().0, y), Align::Centre, theme::accent());
            self.hot.push((area, hot));
        }
    }

    fn foot(&self) -> f32 {
        if self.ask.is_some() { CHOOSER } else { FOOTER }
    }

    /// A button at the right end `x` of the footer; returns where it starts.
    fn push_button(&mut self, c: &mut Canvas, (x, y): (f32, f32), label: &str, hot: Hot, back: Option<Color>) -> f32 {
        let wide = (self.text.width(label, BUTTON) + 34.0).clamp(84.0, 190.0);
        let area = Rect::new(x - wide, y - 17.0, wide, 34.0);
        let over = self.over == Some(hot);
        match back {
            Some(back) => c.fill(area, 10.0, if over { back.fade(0.88) } else { back }),
            None => {
                c.fill(area, 10.0, if over { theme::press() } else { theme::hover() });
            }
        }
        let ink = if back.is_some() { theme::WHITE } else { theme::ink() };
        let label = self.text.fit(label, BUTTON, wide - 16.0);
        self.text.draw(c, &label, BUTTON, (area.centre().0, y - 0.5), Align::Centre, ink);
        self.hot.push((area, hot));
        area.x
    }

    /// The footer while another program waits: the name, the type and the two buttons.
    fn chooser(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let Some(ask) = &self.ask else { return };
        let y = h - CHOOSER / 2.0;
        c.fill(Rect::new(SIDE, h - CHOOSER, w - SIDE, CHOOSER), 0.0, theme::sheet());
        c.fill(Rect::new(SIDE + EDGE, h - CHOOSER, w - SIDE - EDGE * 2.0, 1.0), 0.0, theme::line());
        let (label, back) = (ask.button().to_string(), if ask.replaces.is_some() { theme::danger() } else { theme::accent() });
        let (mode, asks) = (ask.mode, ask.replaces.is_some());
        let kinds = (ask.types.get(ask.kind).map(|t| t.label.clone()), ask.types.len());
        let misfits = if matches!(mode, Mode::Open | Mode::Many) && ask.type_for_all().is_some() { self.misfits } else { 0 };
        let left = self.push_button(c, (w - EDGE - 2.0, y), &label, Hot::Done, Some(back));
        let mut right = self.push_button(c, (left - 8.0, y), "Cancel", Hot::Cancel, None) - 14.0;
        if let (Some(kind), count @ 1..) = kinds {
            let wide = (self.text.width(&kind, SMALL) + 26.0).min(170.0);
            let area = Rect::new(right - wide, y - 17.0, wide, 34.0);
            if count > 1 {
                if self.over == Some(Hot::Type) {
                    c.fill(area, 10.0, theme::hover());
                }
                self.text.draw(c, "\u{E70D}", Style::icon(8.0), (area.right() - 11.0, y), Align::Centre, theme::muted());
                self.hot.push((area, Hot::Type));
            }
            self.text.draw_fit(c, &kind, SMALL, (area.x + 6.0, y - 0.5), wide - 26.0, theme::muted());
            right = area.x - 10.0;
        }
        let area = Rect::new(SIDE + EDGE + 2.0, y - 17.0, (right - SIDE - EDGE - 2.0).max(60.0), 34.0);
        let note = self.problem.clone().or(asks.then(|| "already exists".into()));
        let note = note.map(|note| self.text.fit(&note, SMALL, area.w * 0.6));
        let taken = note.as_ref().map_or(0.0, |note| self.text.width(note, SMALL) + 12.0);
        let inner = Rect::new(area.x + 14.0, area.y, area.w - 28.0 - taken, area.h);
        if mode == Mode::Save {
            let typing = matches!(self.field, Some(Field::Save));
            c.fill(area, 10.0, theme::side());
            c.stroke(area, 10.0, if typing { 1.5 } else { 1.0 }, if asks { theme::danger() } else if typing { theme::accent() } else { theme::line() });
            self.hot.push((area, Hot::Name));
        }
        if let Some(note) = note {
            self.text.draw(c, &note, SMALL, (area.right() - 14.0, y - 0.5), Align::Right, theme::danger());
        }
        match (&self.ask, &self.field) {
            (Some(ask), Some(Field::Save)) => ask.name.draw(c, &mut self.text, PLAIN, inner, theme::ink()),
            _ if misfits > 0 && self.chosen.is_empty() => {
                let (said, offer) = (if misfits == 1 { "1 file of another type".to_string() } else { format!("{misfits} files of other types") }, "Show all");
                let wide = self.text.width(offer, SMALL);
                let x = area.x + 6.0 + self.text.draw_fit(c, &said, SMALL, (area.x + 6.0, y - 0.5), (inner.w - wide - 10.0).max(0.0), theme::muted()) + 10.0;
                let button = Rect::new(x - 8.0, y - 14.0, wide + 16.0, 28.0);
                if self.over == Some(Hot::Misfits) {
                    c.fill(button, 8.0, theme::hover());
                }
                self.text.draw(c, offer, SMALL, (x, y - 0.5), Align::Left, theme::accent());
                self.hot.push((button, Hot::Misfits));
            }
            (Some(ask), _) if mode == Mode::Save => _ = self.text.draw_fit(c, ask.name.text(), PLAIN, (inner.x, y - 0.5), inner.w, theme::ink()),
            _ => {
                let chosen: Vec<&Entry> = self.entries.iter().filter(|e| self.chosen.contains(&e.path)).collect();
                let line = match chosen[..] {
                    [] if mode == Mode::Folder => name_of(&self.here),
                    [] => String::new(),
                    [one] => one.name.clone(),
                    _ => format!("{} files", chosen.len()),
                };
                let question = self.ask.as_ref().and_then(Ask::question).map(str::to_string);
                let below = if question.is_some() { 9.0 } else { -0.5 };
                if let Some(question) = question {
                    self.text.draw_fit(c, &question, SMALL, (area.x + 6.0, y - 10.0), inner.w + 8.0, theme::muted());
                }
                self.text.draw_fit(c, &line, PLAIN, (area.x + 6.0, y + below), inner.w + 8.0, theme::ink());
            }
        }
    }

    fn scrollbar(&self, c: &mut Canvas) {
        let (area, furthest) = (self.grid.area, self.furthest());
        if furthest > 0.0 {
            let long = (area.h * area.h / (area.h + furthest)).max(30.0);
            let y = area.y + (area.h - long) * (self.scroll.x() / furthest).clamp(0.0, 1.0);
            c.fill(Rect::new(area.right() + 5.0, y, 4.0, long), 2.0, theme::shade(46));
        }
    }

    fn label(&mut self, name: &str) -> [String; 2] {
        if let Some(lines) = self.labels.get(name) {
            return lines.clone();
        }
        let lines = in_two_lines(&mut self.text, name, LABEL, TILE.0 - 20.0);
        self.labels.insert(name.to_string(), lines.clone());
        lines
    }

    fn naming_area(&self, i: usize) -> Rect {
        let r = self.body_of(i);
        if self.taste.grid {
            Rect::new(r.x, r.y + 76.0, r.w, 24.0)
        } else {
            Rect::new(r.x + 36.0, r.y + 4.0, (r.w - 330.0).max(120.0), r.h - 8.0)
        }
    }

    fn draw_naming(&mut self, c: &mut Canvas, i: usize) -> bool {
        let area = self.naming_area(i);
        match &self.field {
            Some(Field::Name(path, input)) if *path == self.entries[i].path => {
                c.fill(area, 6.0, theme::sheet());
                c.stroke(area, 6.0, 1.5, theme::accent());
                input.draw(c, &mut self.text, LABEL, Rect::new(area.x + 6.0, area.y, area.w - 12.0, area.h), theme::ink());
                true
            }
            _ => false,
        }
    }

    fn back_of(&self, c: &mut Canvas, i: usize, r: Rect, radius: f32) {
        let entry = &self.entries[i];
        if self.chosen.contains(&entry.path) {
            c.fill(r, radius, theme::tint(0.17));
        } else if self.over == Some(Hot::Item(i)) && self.press.is_none() {
            c.fill(r, radius, theme::hover().fade(0.7));
        }
        if entry.folder && self.is_drop_target(&entry.path) {
            c.stroke(r, radius, 2.0, theme::accent());
        }
    }

    fn opacity(&self, entry: &Entry) -> f32 {
        if entry.hidden() || self.cut.contains(&entry.path) { 0.5 } else { 1.0 }
    }

    /// Where the icon of a file belongs, but for the scrolling.
    fn home(&self, i: usize) -> Spot {
        let r = self.body_of(i);
        let y = self.scroll.x();
        if self.taste.grid {
            Spot { x: r.centre().0, y: r.y + 40.0 + y, side: PICTURE }
        } else {
            Spot { x: r.x + 18.0, y: r.centre().1 + y, side: 20.0 }
        }
    }

    /// Where to draw the icon of a file now, how much of the icon is there, and how much of its name.
    /// Between the layouts only icons move: names wait at their places and appear once those have passed.
    fn placed(&mut self, i: usize) -> (Spot, f32, f32) {
        let home = self.home(i);
        let (mut spot, there) = self.shuffle.place(&self.entries[i].path, home);
        spot.y -= self.scroll.x();
        let (t, shown) = (self.arrive.x, self.arrive.x.clamp(0.0, 1.0));
        let around = |spot: &mut Spot, (x, y): (f32, f32), size: f32| {
            (spot.x, spot.y, spot.side) = (x + (spot.x - x) * size, y + (spot.y - y) * size, spot.side * size);
        };
        match self.arrival {
            Arrival::Relaid => return (spot, there, there * (shown * 2.5 - 1.5).max(0.0)),
            _ if !self.taste.grid => {
                let way = match self.arrival {
                    Arrival::Into(..) => 1.0,
                    Arrival::OutOf => -1.0,
                    _ => 0.0,
                };
                spot.x += way * 36.0 * (1.0 - t);
                spot.y += (1.0 - way.abs()) * 12.0 * (1.0 - t);
            }
            Arrival::Into(x, y) => around(&mut spot, (x, y), 0.5 + 0.5 * t),
            Arrival::OutOf => {
                let chosen = if self.cursor < self.entries.len() { self.home(self.cursor) } else { home };
                around(&mut spot, (chosen.x, chosen.y - self.scroll.x()), 1.4 - 0.4 * t);
            }
            Arrival::Fade => spot.y += 12.0 * (1.0 - t),
        }
        (spot, there * shown, there * shown)
    }

    /// Where the rest of a file is drawn while its icon is at `icon`.
    fn seat(&self, i: usize, icon: (f32, f32)) -> (f32, f32) {
        let home = self.home(i);
        if self.arrival == Arrival::Relaid && self.arrive.x < 1.0 { (home.x, home.y - self.scroll.x()) } else { icon }
    }

    /// Icons of opened files grow and dissolve, as if the file came out of them. Those of files that are gone shrink.
    fn leavings(&mut self, c: &mut Canvas) {
        let down = self.scroll.x();
        for leaving in &self.leaving {
            let t = leaving.age / LEAVES;
            let quick = 1.0 - (1.0 - t).powi(3);
            let side = if leaving.grows { leaving.from.side.max(PICTURE / 2.0) * (1.0 + 1.5 * quick) } else { leaving.from.side * (1.0 - quick) };
            let area = Rect::around(leaving.from.x, leaving.from.y - down, side, side);
            let size = if self.icons.get(&leaving.entry, 72, true).is_some() { (72, true) } else { (20, false) };
            if let Some(picture) = self.icons.get(&leaving.entry, size.0, size.1) {
                c.sprite(picture, area, (1.0 - t) * if leaving.grows { 0.8 } else { 1.0 });
            }
        }
    }

    fn tiles(&mut self, c: &mut Canvas) {
        let area = self.grid.area;
        let band = self.band;
        c.clipped(Rect::new(area.x - 4.0, area.y, area.w + 8.0, area.h), |c| {
            for i in self.visible() {
                let entry = self.entries[i].clone();
                let (spot, there, named) = self.placed(i);
                let (x, y) = (spot.x, spot.y);
                let seat = self.seat(i, (x, y));
                let r = Rect::around(seat.0, seat.1 + (TILE.1 - 6.0) / 2.0 - 40.0, TILE.0 - 10.0, TILE.1 - 6.0);
                self.back_of(c, i, r, 12.0);
                let side = spot.side * (1.0 + 0.12 * self.magnet.pull(x, y, 110.0, 0.0).strength);
                let solid = self.opacity(&entry);
                if let Some(picture) = self.icons.get(&entry, 72, true) {
                    c.sprite(picture, Rect::around(x, y, side, side), solid * there);
                }
                let opacity = solid * named;
                if self.draw_naming(c, i) {
                    continue;
                }
                let ([first, second], ink) = match &entry.within {
                    // A search result says where it is instead of using a second line for its name.
                    Some(within) => {
                        let room = r.w - 8.0;
                        ([self.text.fit(entry.label(), LABEL, room), self.text.fit(within, LABEL, room)], theme::muted())
                    }
                    None => (self.label(entry.label()), theme::ink()),
                };
                self.text.draw(c, &first, LABEL, (seat.0, seat.1 + 46.0), Align::Centre, theme::ink().fade(opacity));
                self.text.draw(c, &second, LABEL, (seat.0, seat.1 + 62.0), Align::Centre, ink.fade(opacity));
            }
            draw_band(c, band);
        });
    }

    fn rows(&mut self, c: &mut Canvas) {
        let area = self.grid.area;
        let (date_x, size_x) = (area.right() - 260.0, area.right() - 16.0);
        let y = area.y - COLUMNS / 2.0 - 2.0;
        for (by, name, x, align) in [
            (By::Name, "Name", area.x + 38.0, Align::Left),
            (By::Modified, if self.in_bin() { "Deleted" } else { "Changed" }, date_x, Align::Left),
            (By::Size, "Size", size_x, Align::Right),
        ] {
            let on = self.taste.by == by;
            let (style, ink) = if on { (Style::ui(12.0, 600), theme::ink()) } else { (SMALL, theme::muted()) };
            let wide = self.text.draw(c, name, style, (x, y), align, ink);
            let left = if align == Align::Right { x - wide } else { x };
            if on {
                let arrow = if self.taste.down { "\u{E70D}" } else { "\u{E70E}" };
                let at = if align == Align::Right { left - 11.0 } else { left + wide + 11.0 };
                self.text.draw(c, arrow, Style::icon(8.0), (at, y), Align::Centre, theme::muted());
            }
            self.hot.push((Rect::new(left - 18.0, y - 15.0, wide + 36.0, 30.0), Hot::By(by)));
        }
        c.fill(Rect::new(area.x, area.y - 3.0, area.w, 1.0), 0.0, theme::line());
        let band = self.band;
        c.clipped(area, |c| {
            for i in self.visible() {
                let entry = self.entries[i].clone();
                let (spot, there, named) = self.placed(i);
                let (home, seat) = (self.body_of(i), self.seat(i, (spot.x, spot.y)));
                let (r, y) = (Rect { x: seat.0 - 18.0, y: seat.1 - home.h / 2.0, ..home }, seat.1);
                self.back_of(c, i, r, 8.0);
                let solid = self.opacity(&entry);
                let large = spot.side > 26.0 && self.icons.get(&entry, 72, true).is_some();
                if let Some(picture) = self.icons.get(&entry, if large { 72 } else { 20 }, large) {
                    c.sprite(picture, Rect::around(spot.x, spot.y, spot.side, spot.side), solid * there);
                }
                let opacity = solid * named;
                if !self.draw_naming(c, i) {
                    let room = date_x - r.x - 56.0;
                    let wide = self.text.draw_fit(c, entry.label(), PLAIN, (r.x + 38.0, y - 0.5), room, theme::ink().fade(opacity));
                    if let Some(within) = &entry.within {
                        self.text.draw_fit(c, within, SMALL, (r.x + 50.0 + wide, y - 0.5), room - wide - 12.0, theme::faint().fade(opacity));
                    }
                }
                let muted = theme::muted().fade(opacity);
                self.text.draw(c, &kit::date(entry.modified), SMALL, (date_x, y - 0.5), Align::Left, muted);
                let size = if entry.folder { "\u{2013}".into() } else { kit::amount(entry.size) };
                self.text.draw(c, &size, SMALL, (size_x, y - 0.5), Align::Right, muted);
            }
            draw_band(c, band);
        });
    }
}

/// A name on up to two lines; long ones keep their ending readable.
pub fn in_two_lines(text: &mut Text, name: &str, style: Style, wide: f32) -> [String; 2] {
    if text.width(name, style) <= wide {
        return [name.to_string(), String::new()];
    }
    let most = text.prefix(name, "", style, wide);
    let nice = name[..most].rfind([' ', '-', '_', '.']).map(|at| at + 1).filter(|at| *at * 2 > most);
    let (first, rest) = name.split_at(nice.unwrap_or(most));
    let rest = rest.trim_start();
    let second = if text.width(rest, style) <= wide {
        rest.to_string()
    } else {
        let tail = rest.char_indices().rev().nth(6).map_or(0, |(at, _)| at);
        let end = format!("\u{2026}{}", &rest[tail..]);
        format!("{}{end}", &rest[..text.prefix(rest, &end, style, wide)])
    };
    [first.trim_end().to_string(), second]
}

pub fn draw_band(c: &mut Canvas, band: Option<Rect>) {
    if let Some(band) = band.filter(|b| b.w > 2.0 && b.h > 2.0) {
        c.fill(band, 4.0, theme::tint(0.12));
        c.stroke(band, 4.0, 1.0, theme::accent().fade(0.7));
    }
}

/// `--shot FOLDER grid|list|narrow|save|open|find:TEXT FILE`: draws the window without showing it.
pub fn shot(folder: &Path, layout: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: HWND::default() };
    let taste = Taste { grid: layout != "list", ..Taste::parse("") };
    let mut files = Files::new(taste, SharedDrops::default(), folder.into(), None);
    if let "save" | "open" | "folder" = layout {
        let kind = u8::from(layout != "open");
        let types = format!("type\tPNG picture\t*.png\ntype\tEverything\t*.*\nkind\t{kind}\nending\tpng");
        files = files.asked(Ask::parse(&format!("mode\t{layout}\nname\tHoliday picture.png\noverwrite\tyes\n{types}")));
    }
    files.event(win, Event::User(START, 0, 0));
    if let Some(text) = layout.strip_prefix("find:") {
        files.find.insert(text);
        files.field = Some(Field::Find);
        files.find_changed(win);
        std::thread::sleep(Duration::from_millis(1500));
        files.event(win, Event::User(FOUND, 0, 0));
    }
    let (w, h) = if layout == "narrow" { (620, 420) } else { (1060, 660) };
    let mut canvas = Canvas::new(w, h);
    let start = Instant::now();
    files.draw(&mut canvas, 0.0, false);
    files.choose_only(1);
    let hovered = files.body_of(2).centre();
    files.event(win, Event::Move(hovered.0, hovered.1));
    while files.draw(&mut canvas, 1.0 / 60.0, false) || files.icons.is_waiting() && start.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(5));
        files.icons.collect();
    }
    let _ = canvas.save(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOWHERE: Win = Win { hwnd: HWND(std::ptr::null_mut()) };

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str, files: usize) -> Self {
            let path = std::env::temp_dir().join(format!("kfiles-{name}-{}", std::process::id()));
            std::fs::create_dir_all(path.join("Inner folder")).unwrap();
            (0..files).for_each(|i| std::fs::write(path.join(format!("file {i}.txt")), "text").unwrap());
            Self(path)
        }

        fn open(&self) -> Files {
            let mut files = Files::new(Taste::parse(""), SharedDrops::default(), self.0.clone(), None);
            files.event(NOWHERE, Event::User(START, 0, 0));
            files
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn settle(files: &mut Files, w: i32, h: i32) {
        let mut canvas = Canvas::new(w, h);
        while files.draw(&mut canvas, 0.05, false) {}
    }

    #[test]
    fn taste_survives_a_restart() {
        let taste = Taste { grid: false, hidden: true, by: By::Size, down: true, size: (900, 700) };
        assert_eq!(Taste::parse(&taste.write()), taste);
        assert!(Taste::parse("").grid && Taste::parse("nonsense").size.0 >= 620);
    }

    #[test]
    fn explorer_hears_of_the_window_once_it_has_appeared() {
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let folder = Folder::new("listed", 1);
        let mut files = folder.open();
        assert!(files.listing.is_none());
        kit::window::init();
        let win = Win::overlay("kfiles listed", Default::default(), Box::new(folder.open())).unwrap();
        files.event(win, Event::Timer(ARRIVED));
        assert!(files.listing.is_some());
        win.close();
    }

    #[test]
    fn slashes_are_turned_the_way_windows_needs_them() {
        for (typed, wanted) in [("C:/Windows/Fonts/", "C:\\Windows\\Fonts"), ("C:\\", "C:\\"), ("//server/share/a", "\\\\server\\share\\a")] {
            assert_eq!(tidy(Path::new(typed)).as_os_str(), wanted);
        }
    }

    #[test]
    fn every_file_can_be_reached_at_any_size() {
        let folder = Folder::new("sizes", 60);
        for grid in [true, false] {
            for (w, h) in [(620, 420), (1060, 660), (2400, 1300)] {
                let mut files = folder.open();
                files.taste.grid = grid;
                settle(&mut files, w, h);
                assert_eq!(files.entries.len(), 61);
                for i in 0..files.entries.len() {
                    files.reveal(i);
                    settle(&mut files, w, h);
                    let (x, y) = files.body_of(i).centre();
                    assert_eq!(files.at(x, y), Some(Hot::Item(i)), "file {i} at {w}x{h}, grid {grid}");
                }
            }
        }
    }

    #[test]
    fn clicks_and_boxes_choose_files() {
        let folder = Folder::new("choose", 12);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let (x, y) = files.body_of(3).centre();
        files.event(NOWHERE, Event::Down(Button::Left, x, y));
        files.event(NOWHERE, Event::Up(Button::Left, x, y));
        assert_eq!(files.picks(), [files.entries[3].path.clone()]);
        let end = files.body_of(8).centre();
        let from = (files.grid.area.x + 1.0, files.grid.area.y + 1.0);
        files.event(NOWHERE, Event::Down(Button::Left, from.0, from.1));
        files.event(NOWHERE, Event::Move(end.0, end.1));
        files.event(NOWHERE, Event::Up(Button::Left, end.0, end.1));
        assert!(files.chosen.len() > 3 && files.chosen.contains(&files.entries[8].path) && files.band.is_none());
    }

    #[test]
    fn folders_open_and_history_goes_both_ways() {
        let folder = Folder::new("history", 2);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let (x, y) = files.body_of(0).centre();
        files.event(NOWHERE, Event::Double(x, y));
        assert_eq!(files.here, folder.0.join("Inner folder"));
        files.step_back(NOWHERE, false);
        assert_eq!(files.here, folder.0);
        assert_eq!(files.picks(), [folder.0.join("Inner folder")], "the folder that was left stays chosen");
        files.step_back(NOWHERE, true);
        assert_eq!(files.here, folder.0.join("Inner folder"));
        files.go_up(NOWHERE);
        assert_eq!((files.here.clone(), files.future.len()), (folder.0.clone(), 0));
    }

    /// Draws at 180 pictures a second until nothing moves, and returns how many that took.
    fn watch(files: &mut Files, mut look: impl FnMut(&Files)) -> usize {
        let mut canvas = Canvas::new(1060, 660);
        let mut frames = 1;
        while files.draw(&mut canvas, 1.0 / 180.0, false) {
            look(files);
            frames += 1;
            assert!(frames < 400, "never comes to rest");
        }
        frames
    }

    #[test]
    fn opened_files_grow_out_of_their_icon() {
        let folder = Folder::new("launch", 4);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        files.leaving.push(Leaving { entry: files.entries[2].clone(), from: files.home(2), age: 0.0, grows: true });
        let frames = watch(&mut files, |_| ());
        assert!((50..90).contains(&frames) && files.leaving.is_empty(), "took {frames} pictures");
    }

    #[test]
    fn files_glide_together_when_one_is_gone() {
        let folder = Folder::new("glide", 9);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let before = files.home(4);
        files.load(NOWHERE);
        assert_eq!(watch(&mut files, |_| ()), 1, "nothing changed, so nothing moves");
        std::fs::remove_file(&files.entries[2].path).unwrap();
        files.load(NOWHERE);
        let key = files.entries[3].path.clone();
        assert_eq!((files.leaving.len(), files.shuffle.before(&key).map(|(spot, _)| spot)), (1, Some(before)));
        assert!(watch(&mut files, |_| ()) > 20 && files.leaving.is_empty());
    }

    #[test]
    fn a_renamed_file_keeps_its_place() {
        let folder = Folder::new("renamed", 5);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let (old, new) = (files.entries[2].path.clone(), folder.0.join("file 1b.txt"));
        std::fs::rename(&old, &new).unwrap();
        files.renamed = Some((old, new.clone()));
        files.load(NOWHERE);
        assert!(files.leaving.is_empty() && files.renamed.is_none() && files.shuffle.before(&new).is_some());
    }

    #[test]
    fn folders_open_out_of_their_icon_and_close_around_it() {
        let folder = Folder::new("zoom", 90);
        (0..90).for_each(|i| std::fs::create_dir(folder.0.join(format!("Inner folder/{i}"))).unwrap());
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let (icon, at) = (files.home(0), files.body_of(0).centre());
        files.event(NOWHERE, Event::Double(at.0, at.1));
        assert_eq!(files.arrival, Arrival::Into(icon.x, icon.y));
        assert!(watch(&mut files, |_| ()) > 20 && files.last.is_none());
        files.reveal(80);
        settle(&mut files, 1060, 660);
        let at = files.body_of(80).centre();
        files.event(NOWHERE, Event::Double(at.0, at.1));
        settle(&mut files, 1060, 660);
        files.step_back(NOWHERE, false);
        assert_eq!((files.arrival, files.cursor), (Arrival::OutOf, 80));
        assert!(files.scroll.x() > 100.0 && files.scroll.x() == files.scroll.goal(), "starts where the folder is");
        watch(&mut files, |_| ());
        files.click(NOWHERE, Hot::Layout);
        assert!(watch(&mut files, |_| ()) > 20 && files.scroll.x() == 0.0);
    }

    fn choosing(folder: &Folder, request: &str) -> Files {
        let mut files = Files::new(Taste::parse(""), SharedDrops::default(), folder.0.clone(), None).asked(Ask::parse(request));
        files.event(NOWHERE, Event::User(START, 0, 0));
        settle(&mut files, 940, 600);
        files
    }

    fn click_on(files: &mut Files, hot: Hot) {
        let (x, y) = files.hot.iter().rev().find(|(_, h)| *h == hot).unwrap_or_else(|| panic!("no {hot:?}")).0.centre();
        files.event(NOWHERE, Event::Down(Button::Left, x, y));
        files.event(NOWHERE, Event::Up(Button::Left, x, y));
    }

    #[test]
    fn files_of_other_types_are_one_click_away() {
        let folder = Folder::new("misfits", 3);
        std::fs::write(folder.0.join("pack.zip"), "").unwrap();
        let names = |files: &Files| files.entries.iter().filter(|e| !e.folder).map(|e| e.name.clone()).collect::<Vec<_>>();
        let mut files = choosing(&folder, "mode\topen\ntype\tPrograms\t*.exe;*.bin\ntype\tAll files\t*.*");
        assert_eq!((names(&files).len(), files.misfits), (0, 4));
        click_on(&mut files, Hot::Misfits);
        assert_eq!((names(&files).len(), files.misfits), (4, 0));
        settle(&mut files, 940, 600);
        assert!(!files.hot.iter().any(|(_, hot)| *hot == Hot::Misfits));
        let files = choosing(&folder, "mode\topen\ntype\tZips\t*.zip");
        assert_eq!((names(&files), files.misfits), (vec!["pack.zip".to_string()], 3));
        assert!(!files.hot.iter().any(|(_, hot)| *hot == Hot::Misfits), "a program that takes nothing else is not offered anything else");
    }

    #[test]
    fn saving_needs_a_good_name_and_asks_before_replacing() {
        let folder = Folder::new("saving", 2);
        let mut files = choosing(&folder, "mode\tsave\nname\tnew.txt\nending\ttxt\noverwrite\tyes");
        assert_eq!(files.save_as(NOWHERE), Some(folder.0.join("new.txt")));
        assert!(!folder.0.join("new.txt").exists());
        "file 1".chars().for_each(|c| files.event(NOWHERE, Event::Char(c)));
        assert_eq!(files.save_as(NOWHERE), None);
        assert_eq!(files.ask.as_ref().unwrap().button(), "Replace");
        settle(&mut files, 940, 600);
        assert_eq!(files.save_as(NOWHERE), Some(folder.0.join("file 1.txt")));
        files.event(NOWHERE, Event::Char('x'));
        assert_eq!(files.ask.as_ref().unwrap().button(), "Save", "another name is another question");
        files.ask.as_mut().unwrap().call("a|b");
        assert!(files.save_as(NOWHERE).is_none() && files.problem.is_some());
        files.ask.as_mut().unwrap().call("Inner folder");
        assert!(files.save_as(NOWHERE).is_none() && files.here == folder.0.join("Inner folder"));
        files.ask.as_mut().unwrap().call("..\\file 0.txt");
        files.event(NOWHERE, Event::Key(VK_RETURN.0));
        files.event(NOWHERE, Event::Char('\r'));
        assert!(files.ask.as_ref().unwrap().replaces.is_some());
    }

    #[test]
    fn existing_files_lend_their_name_when_saving() {
        let folder = Folder::new("lending", 3);
        let mut files = choosing(&folder, "mode\tsave\nname\tnew.txt");
        assert!(!files.places.iter().any(|p| p.kind == Kind::Bin));
        let at = files.body_of(2).centre();
        files.event(NOWHERE, Event::Down(Button::Left, at.0, at.1));
        files.event(NOWHERE, Event::Up(Button::Left, at.0, at.1));
        assert_eq!(files.ask.as_ref().unwrap().name.text(), "file 1.txt");
        settle(&mut files, 940, 600);
        click_on(&mut files, Hot::Name);
        assert!(matches!(files.field, Some(Field::Save)));
    }

    #[test]
    fn only_one_file_is_chosen_unless_the_program_takes_more() {
        let folder = Folder::new("single", 5);
        for (mode, most) in [("open", 1), ("many", 6)] {
            let mut files = choosing(&folder, &format!("mode\t{mode}"));
            let area = files.grid.area;
            files.event(NOWHERE, Event::Down(Button::Left, area.x + 1.0, area.y + 1.0));
            files.event(NOWHERE, Event::Move(area.right() - 1.0, area.bottom() - 1.0));
            files.event(NOWHERE, Event::Up(Button::Left, area.right() - 1.0, area.bottom() - 1.0));
            assert!(files.chosen.len() == if most == 1 { 0 } else { most }, "{mode} took {}", files.chosen.len());
        }
    }

    /// Moves, clicks, scrolls, types and resizes at random; only leaves out what would change or open files.
    #[test]
    fn nothing_the_user_does_breaks_it() {
        let folder = Folder::new("wild", 40);
        for name in ["\u{5D0}\u{5D1}\u{5D2} right to left.txt", "\u{1F600}\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467} emoji.png", "e\u{301}\u{302}\u{303}.txt", "no ending", ".hidden", "\u{65E5}\u{672C}\u{8A9E}\u{306E}\u{540D}\u{524D}.md", "%PATH%.txt", "a&b (1).lnk"] {
            std::fs::write(folder.0.join(name), "x").unwrap();
        }
        std::fs::write(folder.0.join("x".repeat(150) + ".tar.gz"), "x").unwrap();
        let keys = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_ESCAPE, VK_BACK, VK_TAB, VK_F3, VK_F5, VK_F2];
        let letters: Vec<char> = "fi 3x.\u{E9}\u{1F600}\u{5D0}\\%&".chars().collect();
        for (seed, request) in [(1u64, None), (2, Some("mode\tsave\nname\ta.txt\ntype\tText\t*.txt\ntype\tAll\t*")), (3, Some("mode\tmany")), (4, Some("mode\tfolder")), (5, None)] {
            let mut files = match request {
                Some(request) => choosing(&folder, request),
                None => folder.open(),
            };
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut dice = |sides: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 20) as usize % sides
            };
            let mut canvas = Canvas::new(1060, 660);
            for step in 0..2500 {
                let (x, y) = (dice(canvas.w as usize + 40) as f32 - 20.0, dice(canvas.h as usize + 40) as f32 - 20.0);
                let lasting = matches!(files.at(x, y), Some(Hot::Close | Hot::Cancel | Hot::Done | Hot::NewFolder | Hot::Type | Hot::Maximise | Hot::Minimise));
                match dice(12) {
                    0 | 1 => files.event(NOWHERE, Event::Move(x, y)),
                    2 | 3 if !lasting => files.event(NOWHERE, Event::Down(Button::Left, x, y)),
                    4 | 5 if !lasting => files.event(NOWHERE, Event::Up(Button::Left, x, y)),
                    6 => files.event(NOWHERE, Event::Wheel(dice(9) as f32 - 4.0)),
                    7 => files.event(NOWHERE, Event::Key(keys[dice(keys.len())].0)),
                    8 => files.event(NOWHERE, Event::Char(letters[dice(letters.len())])),
                    9 if dice(6) == 0 => canvas = Canvas::new(200 + dice(1800) as i32, 120 + dice(1000) as i32),
                    11 if dice(20) == 0 => files.go(NOWHERE, folder.0.clone()),
                    _ => {}
                }
                if matches!(files.field, Some(Field::Name(..))) && dice(3) == 0 {
                    files.field = None;
                }
                if step % 3 == 0 {
                    files.draw(&mut canvas, 0.03, false);
                }
            }
        }
        assert!(std::fs::read_dir(&folder.0).unwrap().count() >= 49);
    }

    /// `cargo test -p kfiles crowded -- --ignored --nocapture`: a folder with many thousand things in it,
    /// and what is left behind after many changes of folder.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn crowded_folders_and_long_use() {
        use windows::Win32::System::Threading::{GetCurrentProcess, GetGuiResources, GetProcessHandleCount, GR_GDIOBJECTS};
        let crowd = PathBuf::from("C:\\Windows\\WinSxS");
        let mut files = Files::new(Taste::parse(""), SharedDrops::default(), crowd.clone(), None);
        let start = Instant::now();
        files.event(NOWHERE, Event::User(START, 0, 0));
        while files.loading.is_some() {
            std::thread::sleep(Duration::from_millis(2));
            files.event(NOWHERE, Event::User(LOADED, 0, 0));
        }
        println!("{} things after {:?}", files.entries.len(), start.elapsed());
        let mut canvas = Canvas::new(1060, 660);
        while files.draw(&mut canvas, 0.03, false) {}
        for (what, act) in [
            ("a picture", Box::new(|_: &mut Files| {}) as Box<dyn Fn(&mut Files)>),
            ("choosing all", Box::new(|f| f.chosen = f.entries.iter().map(|e| e.path.clone()).collect())),
            ("a picture with all chosen", Box::new(|_| {})),
            ("sorting", Box::new(|f| f.click(NOWHERE, Hot::By(By::Size)))),
            ("filtering", Box::new(|f| { f.find.insert("z"); f.arrange(); })),
        ] {
            let start = Instant::now();
            act(&mut files);
            files.draw(&mut canvas, 0.005, false);
            println!("{what}: {:.1} ms", start.elapsed().as_secs_f64() * 1000.0);
        }
        let left = || unsafe {
            let mut handles = 0;
            let _ = GetProcessHandleCount(GetCurrentProcess(), &mut handles);
            (handles, GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS))
        };
        let folder = Folder::new("leaks", 20);
        let mut files = folder.open();
        for round in 0..300 {
            let to = [folder.0.join("Inner folder"), folder.0.clone(), "C:\\Windows".into(), bin::PLACE.into()][round % 4].clone();
            files.go(NOWHERE, to);
            files.draw(&mut canvas, 0.3, false);
            if round == 60 || round == 299 {
                std::thread::sleep(Duration::from_millis(900));
                files.icons.collect();
                println!("after {round} folders: handles and pictures {:?}", left());
            }
        }
    }

    #[test]
    fn the_recycle_bin_is_shown_like_a_folder() {
        let mut files = Files::new(Taste::parse(""), SharedDrops::default(), bin::PLACE.into(), None);
        files.event(NOWHERE, Event::User(START, 0, 0));
        let start = Instant::now();
        while files.loading.is_some() && start.elapsed().as_secs() < 10 {
            std::thread::sleep(Duration::from_millis(20));
            files.event(NOWHERE, Event::User(LOADED, 0, 0));
        }
        settle(&mut files, 1060, 660);
        println!("{} things in the bin, read in {:?}", files.entries.len(), start.elapsed());
        assert!(files.problem.is_none() && files.entries.iter().all(|e| !e.name.contains('\\')));
        files.go_up(NOWHERE);
        files.new_folder(NOWHERE);
        files.start_rename();
        assert!(files.in_bin() && files.field.is_none() && files.expected.is_none());
        files.go(NOWHERE, std::env::temp_dir());
        files.step_back(NOWHERE, false);
        assert!(files.in_bin());
    }

    #[test]
    fn typing_jumps_and_searching_filters() {
        let folder = Folder::new("typing", 5);
        let mut files = folder.open();
        "file 3".chars().for_each(|c| files.event(NOWHERE, Event::Char(c)));
        assert_eq!(files.picks(), [folder.0.join("file 3.txt")]);
        files.field = Some(Field::Find);
        "4".chars().for_each(|c| files.event(NOWHERE, Event::Char(c)));
        assert_eq!(files.entries.len(), 1);
        files.event(NOWHERE, Event::Key(VK_ESCAPE.0));
        assert_eq!(files.entries.len(), 6);
    }

    #[test]
    fn files_named_by_other_programs_are_chosen() {
        let folder = Folder::new("wished", 80);
        let mut files = folder.open();
        settle(&mut files, 1060, 660);
        let wish = folder.0.join("file 79.txt");
        files.wishes.borrow_mut().push(wish.clone());
        files.event(NOWHERE, Event::User(WISHED, 0, 0));
        settle(&mut files, 1060, 660);
        assert_eq!(files.picks(), [wish]);
        assert!(files.visible().contains(&files.cursor));
    }

    #[test]
    fn new_folders_are_named_straight_away() {
        let folder = Folder::new("naming", 1);
        let mut files = folder.open();
        files.new_folder(NOWHERE);
        assert!(matches!(&files.field, Some(Field::Name(path, _)) if path.ends_with("New folder")));
        assert!(folder.0.join("New folder").is_dir());
    }

    #[test]
    fn long_names_keep_their_ending() {
        let mut files = Files::new(Taste::parse(""), SharedDrops::default(), PathBuf::new(), None);
        assert_eq!(files.label("short.txt"), ["short.txt".to_string(), String::new()]);
        let [first, second] = files.label("a very long name that never fits on two lines of a tile (final) v2.blend");
        assert!(first.starts_with("a very") && second.ends_with("2.blend") && second.contains('\u{2026}'), "{first} / {second}");
        assert!(files.text.width(&first, LABEL) < TILE.0 && files.text.width(&second, LABEL) < TILE.0);
    }

    #[test]
    fn the_path_and_the_search_never_lie_over_each_other() {
        for w in [620.0, 700.0, 808.0, 900.0, 1400.0] {
            for is_searching in [false, true] {
                let (path, search) = head_areas(w, is_searching);
                assert!(path.right() <= search.x && search.right() <= w - 176.0 && (path.w > 90.0 || is_searching), "{w}: {path:?} {search:?}");
            }
        }
    }

    #[test]
    fn the_beginning_of_a_path_opens_its_field() {
        let folder = Folder::new("typing a path", 3);
        for (typed, path) in [(r"c:\a", Some(r"C:\a")), (r"\\b", Some(r"\\b")), ("fi", None), (":", None)] {
            let mut files = folder.open();
            typed.chars().for_each(|c| files.event(NOWHERE, Event::Char(c)));
            let field = files.field.as_ref().and_then(|field| if let Field::Path(input) = field { Some(input.text()) } else { None });
            assert_eq!(field, path, "{typed}");
        }
    }

    #[test]
    fn typed_paths_understand_variables() {
        std::env::set_var("KFILES_TEST", "C:\\x");
        assert_eq!(expand("%KFILES_TEST%\\y"), "C:\\x\\y");
        assert_eq!(expand("100% sure"), "100% sure");
    }

    /// `cargo test -p kfiles cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn frame_cost() {
        let folder = Folder::new("cost", 3000);
        for (grid, (w, h)) in [(true, (1060, 660)), (false, (1060, 660)), (true, (2560, 1400)), (false, (2560, 1400))] {
            let start = Instant::now();
            let mut files = folder.open();
            println!("opening 3000 files: {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
            files.taste.grid = grid;
            settle(&mut files, w, h);
            files.scroll.go(1e6);
            let mut canvas = Canvas::new(w, h);
            let start = Instant::now();
            (0..200).for_each(|_| _ = files.draw(&mut canvas, 0.005, false));
            println!("grid {grid} at {w}x{h}: {:.2} ms a frame", start.elapsed().as_secs_f64() * 5.0);
        }
    }
}
