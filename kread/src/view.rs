//! The window: what the file has at its side on the left, its page or its sheets on the right, and what came with it above.

use crate::book::{self, Attached, Book, Entry, What};
use crate::help::{goal, Goal, Help};
use crate::html::HERE;
use kit::dialog::Dialog;
use kit::motion::Scroll;
use kit::paper::{self, name_of};
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Event, Hit, Input, Rect, Style, Text, Win};
use kpick::files::Wish;
use kwrite::desk::{next_zoom, Desk, LANE, ZOOMS};
use kwrite::model::Sheet;
use kwrite::page::{self, Page};
use kwrite::print;
use kwrite::view::{follow, is_harmless};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The first event: Windows' editor, which shows the pages, can only be made in a window that is there.
pub const START: u32 = WM_APP + 1;
/// Work beside the window has something.
const TOLD: u32 = WM_APP + 2;
/// A name on a window that says which file it shows.
pub const SHOWS: PCWSTR = w!("ksuite reader");
/// The moment to forget which link the mouse was over.
const LINK_AWAY: usize = 1;

const HEADER: f32 = 48.0;
const FINDER: f32 = 44.0;
const STRIP: f32 = 46.0;
const FOOTER: f32 = 30.0;
const SIDE: f32 = 290.0;
const ROW: f32 = 28.0;
const EDGE: f32 = 18.0;
const TITLE: Style = Style::ui(14.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const BUTTON: Style = Style::ui(12.5, 600);
/// Between sheets, and around them.
const GAP: f32 = 18.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Menu,
    Side,
    Back,
    Forward,
    Find,
    Print,
    Minimise,
    Maximise,
    Close,
    Zoom,
    Search,
    Entry(usize),
    Fold(usize),
    SideBar,
    Bar,
    What,
    Previous,
    Next,
    Leave,
    Attached(usize),
    Others,
    SaveAll,
    Fetch,
    Open,
}

/// What is remembered from one time to the next.
pub struct Taste {
    pub size: (i32, i32),
    zoom: f32,
    has_side: bool,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("read.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Self {
        let mut numbers = text.split_whitespace().map(|word| word.parse::<f32>().ok().filter(|number| number.is_finite()));
        let mut next = |usual: f32| numbers.next().flatten().unwrap_or(usual);
        Self { size: (next(1060.0).max(560.0) as i32, next(780.0).max(400.0) as i32), zoom: next(1.0).clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]), has_side: next(1.0) != 0.0 }
    }

    fn save(&self) {
        let _ = std::fs::write(Self::file(), format!("{} {} {} {}", self.size.0, self.size.1, self.zoom, self.has_side as u8));
    }
}

struct Finder {
    what: Input,
    has_missed: bool,
}

/// What the keyboard writes into.
#[derive(Clone, Copy, PartialEq)]
enum Keys {
    Page,
    Search,
    Finder,
}

enum Told {
    Found(Vec<Entry>),
    Fetched(HashMap<String, Vec<u8>>),
}

/// A sheet that was drawn, and how large.
struct Drawn {
    at: usize,
    zoom: f32,
    pixels: Vec<u32>,
    w: i32,
}

pub struct View {
    page: Option<Page>,
    book: Option<Book>,
    path: Option<PathBuf>,
    /// Where to go first, if the program was told.
    first: Option<String>,
    problem: String,
    sheet: Sheet,
    /// The pages that were seen, and how far down each was left.
    seen: Vec<(String, f32)>,
    at: usize,
    /// Where on the page to go once it is laid out: to a letter, or as far down as before.
    going: Option<Going>,
    fetched: HashMap<String, Vec<u8>>,
    missing: Vec<String>,
    is_fetching: bool,
    taste: Taste,
    desk: Desk,
    keys: Keys,
    // The side.
    open: HashSet<usize>,
    search: Input,
    /// What was found in all pages, instead of the contents.
    found: Option<Vec<Entry>>,
    is_searching: bool,
    /// Which search counts. Older ones stop.
    turn: Arc<AtomicUsize>,
    side: Scroll,
    side_held: Option<f32>,
    rows: usize,
    // The sheets.
    drawn: Vec<Drawn>,
    sheets: Scroll,
    whole: f32,
    /// How far they are moved to the left, if they are wider than the window.
    aside: f32,
    held: Option<f32>,
    /// Where the mouse was that moves the sheets themselves.
    grabbed: Option<(f32, f32)>,
    finder: Option<Finder>,
    said: Option<(String, Instant)>,
    link: Option<String>,
    told: Option<Receiver<(usize, Told)>>,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    pressed: Option<Hot>,
    maximised: bool,
}

#[derive(Clone, Copy)]
enum Going {
    Letter(i32),
    Down(f32),
}

/// Starts this program once more.
fn another(path: &Path, page: Option<&str>) {
    if let Some(program) = kit::sibling("kread.exe") {
        let _ = kit::begin(std::process::Command::new(program).arg(path).args(page));
    }
}

/// Files that only show something when they are opened. Others may be programs, or bring some along.
fn is_only_shown(name: &str) -> bool {
    const HARMLESS: [&str; 38] = [
        "jpg", "jpeg", "png", "gif", "bmp", "webp", "heic", "tif", "tiff", "avif", "pdf", "txt", "csv", "log", "md", "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "mp3", "m4a", "wav", "flac", "ogg", "opus", "mp4", "mkv", "mov", "webm", "avi", "eml", "msg", "ics", "vcf", "xps",
    ];
    let ending = name.rsplit_once('.').map(|(_, ending)| ending.to_lowercase()).unwrap_or_default();
    HARMLESS.contains(&ending.as_str())
}

/// A name that Windows takes for a file.
fn clean(name: &str) -> String {
    let clean: String = name.chars().map(|letter| if letter.is_control() || "<>:\"/\\|?*".contains(letter) { '_' } else { letter }).collect();
    let clean = clean.trim().trim_end_matches(['.', ' ']);
    let first = clean.split('.').next().unwrap_or_default().to_uppercase();
    let is_device = ["CON", "PRN", "AUX", "NUL"].contains(&first.as_str()) || ["COM", "LPT"].iter().any(|port| first.strip_prefix(port).is_some_and(|number| number.len() == 1 && number.as_bytes()[0].is_ascii_digit()));
    let clean = if clean.is_empty() || is_device { format!("File {clean}").trim_end().into() } else { clean.to_string() };
    // The end says what it is, so the middle goes.
    let count = clean.chars().count();
    if count > 150 { clean.chars().take(90).chain(clean.chars().skip(count - 60)).collect() } else { clean }
}

/// Saves what came with a mail, and tells Windows that it came from outside.
fn save(file: &Attached, to: &Path) -> std::io::Result<()> {
    std::fs::write(to, &file.bytes)?;
    if cfg!(windows) {
        let _ = std::fs::write(format!("{}:Zone.Identifier", to.display()), "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    Ok(())
}

/// A place in a folder that nothing is at yet.
fn free(folder: &Path, name: &str) -> PathBuf {
    let (stem, ending) = name.rsplit_once('.').map_or((name, String::new()), |(stem, ending)| (stem, format!(".{ending}")));
    let mut names = std::iter::once(name.to_string()).chain((2..).map(|at| format!("{stem} ({at}){ending}")));
    names.find_map(|name| Some(folder.join(name)).filter(|path| !path.exists())).unwrap_or_else(|| folder.join(name))
}

impl View {
    pub fn new(taste: Taste) -> Self {
        Self {
            page: None,
            book: None,
            path: None,
            first: None,
            problem: String::new(),
            sheet: kwrite::file::usual_sheet(),
            seen: Vec::new(),
            at: 0,
            going: None,
            fetched: HashMap::new(),
            missing: Vec::new(),
            is_fetching: false,
            taste,
            desk: Desk::default(),
            keys: Keys::Page,
            open: HashSet::new(),
            search: Input::default(),
            found: None,
            is_searching: false,
            turn: Arc::default(),
            side: Scroll::default(),
            side_held: None,
            rows: 0,
            drawn: Vec::new(),
            sheets: Scroll::default(),
            whole: 0.0,
            aside: 0.0,
            held: None,
            grabbed: None,
            finder: None,
            said: None,
            link: None,
            told: None,
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            pressed: None,
            maximised: false,
        }
    }

    pub fn open(&mut self, path: &Path, first: Option<String>) {
        let taste = Taste { size: self.taste.size, zoom: self.taste.zoom, has_side: self.taste.has_side };
        let page = self.page;
        self.turn.fetch_add(1, Ordering::Relaxed);
        *self = Self { page, first, path: Some(path.into()), ..Self::new(taste) };
        match book::open(path) {
            Ok(book) => self.book = Some(book),
            Err(why) => self.problem = format!("{} cannot be opened: {why}", name_of(path)),
        }
    }

    fn start(&mut self, win: Win) {
        match Page::new(win.hwnd) {
            Ok(page) => self.page = Some(page),
            Err(error) => {
                Dialog::new("Reader cannot start", error.to_string()).ask(Some(win));
                return kit::window::quit();
            }
        }
        self.begin(win);
    }

    /// Shows the first page of what was opened.
    fn begin(&mut self, win: Win) {
        let first = self.first.take().and_then(|first| match (first.strip_prefix('?'), self.book.as_ref().map(|book| &book.what)) {
            (Some(number), Some(What::Help(help))) => help.numbered(number.parse().ok()?),
            (None, _) => Some(first),
            _ => None,
        });
        let first = first.or(self.book.as_ref().map(Book::home));
        if let Some(first) = first {
            self.go(win, first);
        }
        let name = self.book.as_ref().map(|book| book.title.clone()).or(self.path.as_deref().map(name_of));
        win.title(&name.map_or("Reader".into(), |name| format!("{name} - Reader")));
        paper::shows(win, SHOWS, self.path.as_deref());
        self.give_keys(win);
    }

    fn has_page(&self) -> bool {
        self.book.as_ref().is_some_and(|book| !matches!(book.what, What::Sheets(_)))
    }

    fn has_side(&self) -> bool {
        self.taste.has_side && self.book.as_ref().is_some_and(|book| !book.entries.is_empty())
    }

    fn say(&mut self, words: impl Into<String>) {
        self.said = Some((words.into(), Instant::now()));
    }

    // Pages.

    fn now(&self) -> &str {
        self.seen.get(self.at).map_or("", |(address, _)| address)
    }

    fn go(&mut self, win: Win, address: String) {
        if !self.load(win, &address, None) {
            return self.say("That page is not in this file");
        }
        if let Some((_, down)) = self.seen.get_mut(self.at) {
            *down = self.desk.down();
        }
        self.seen.truncate(self.at + 1);
        self.seen.push((address, 0.0));
        self.at = self.seen.len() - 1;
        self.reveal();
    }

    fn turn_page(&mut self, win: Win, is_back: bool) {
        let to = if is_back { self.at.checked_sub(1) } else { Some(self.at + 1) };
        let Some((address, down)) = to.and_then(|to| self.seen.get(to)).cloned() else { return };
        if let Some((_, own)) = self.seen.get_mut(self.at) {
            *own = self.desk.down();
        }
        self.at = to.unwrap_or(self.at);
        self.load(win, &address, Some(down));
        self.reveal();
    }

    /// Puts a page onto the paper. `down` is how far one had read.
    fn load(&mut self, win: Win, address: &str, down: Option<f32>) -> bool {
        let (Some(book), Some(page)) = (&self.book, self.page) else { return false };
        if matches!(book.what, What::Sheets(_)) {
            return true;
        }
        let Some(shown) = book.show(address, &self.fetched) else { return false };
        self.sheet = shown.document.sheet;
        self.missing = shown.missing;
        page.is_for_reading(false);
        page.wrap(&self.sheet);
        page.load(&shown.document);
        self.desk.renew();
        let mark = page.find(&HERE.to_string(), false, true).then(|| page.selection().0);
        if mark.is_some() {
            page.write("");
            page.select(0, 0);
            page.saved();
        }
        self.going = down.map(Going::Down).or(mark.map(Going::Letter));
        page.is_for_reading(true);
        page.show();
        self.link = None;
        win.redraw();
        true
    }

    /// Follows a link in the text.
    fn follow(&mut self, win: Win, from: i32, to: i32) {
        let Some(link) = self.page.and_then(|page| page.link(from, to)) else { return };
        let goal = if matches!(self.book.as_ref().map(|book| &book.what), Some(What::Help(_))) { goal(self.now(), &link) } else { Goal::Outside(link.clone()) };
        match goal {
            Goal::Page(page) => self.go(win, page),
            Goal::File(file, page) => {
                let own = self.path.clone().unwrap_or_default();
                if name_of(&own).eq_ignore_ascii_case(&file) {
                    return self.go(win, page);
                }
                match own.parent().map(|folder| folder.join(&file)).filter(|path| path.is_file()) {
                    Some(path) => another(&path, Some(&page)),
                    None => self.say(format!("That is in {file}, which is not beside this file")),
                }
            }
            Goal::Outside(link) if follow(&link) => {}
            _ => self.say(format!("Reader only follows links to web pages, and not to {link}")),
        }
    }

    /// Work beside the window, which tells what it has with the number of its turn.
    fn beside(&mut self, win: Win, job: impl FnOnce(&dyn Fn() -> bool) -> Told + Send + 'static) {
        let (tell, told) = channel();
        let own = self.turn.fetch_add(1, Ordering::Relaxed) + 1;
        let (turn, window) = (self.turn.clone(), win.hwnd.0 as usize);
        self.told = Some(told);
        std::thread::spawn(move || {
            let result = job(&|| turn.load(Ordering::Relaxed) == own);
            if tell.send((own, result)).is_ok() {
                Win { hwnd: HWND(window as *mut _) }.post(TOLD, 0, 0);
            }
        });
    }

    fn take_told(&mut self, win: Win) {
        let Some((turn, told)) = self.told.as_ref().and_then(|told| told.try_recv().ok()) else { return };
        if turn != self.turn.load(Ordering::Relaxed) {
            return;
        }
        match told {
            Told::Found(found) => {
                (self.is_searching, self.found) = (false, Some(found));
                self.side = Scroll::default();
            }
            Told::Fetched(pictures) => {
                self.is_fetching = false;
                let missed = self.missing.len().saturating_sub(pictures.len());
                self.fetched.extend(pictures);
                let (address, down) = (self.now().to_string(), self.desk.down());
                self.load(win, &address, Some(down));
                self.missing.clear();
                if missed > 0 {
                    self.say(format!("{missed} of the pictures could not be fetched"));
                }
            }
        }
    }

    fn fetch(&mut self, win: Win) {
        const LARGEST: usize = 20 << 20;
        self.is_fetching = true;
        let missing: HashSet<String> = self.missing.iter().cloned().collect();
        self.beside(win, move |goes_on| {
            let fetched = missing.into_iter().take_while(|_| goes_on()).filter_map(|address| {
                let picture = kit::fetch::whole(&address, LARGEST).ok().flatten()?;
                Some((address, picture))
            });
            Told::Fetched(fetched.collect())
        });
    }

    // The side.

    fn has_inside(entries: &[Entry], at: usize) -> bool {
        entries.get(at + 1).is_some_and(|next| next.depth > entries[at].depth)
    }

    /// Which entries are to be seen, each with how far in it stands.
    fn listed(&self) -> Vec<(usize, usize)> {
        let Some(book) = &self.book else { return Vec::new() };
        if let Some(found) = &self.found {
            return (0..found.len()).map(|at| (at, 0)).collect();
        }
        let words = self.search.text().to_lowercase();
        if !words.trim().is_empty() {
            let has = |entry: &Entry| words.split_whitespace().all(|word| entry.name.to_lowercase().contains(word));
            return book.entries.iter().enumerate().filter(|(_, entry)| entry.goes.is_some() && has(entry)).map(|(at, _)| (at, 0)).collect();
        }
        let mut listed = Vec::new();
        let mut hidden_below = usize::MAX;
        for (at, entry) in book.entries.iter().enumerate() {
            if entry.depth > hidden_below {
                continue;
            }
            hidden_below = if self.open.contains(&at) { usize::MAX } else { entry.depth };
            listed.push((at, entry.depth));
        }
        listed
    }

    fn entries(&self) -> &[Entry] {
        match (&self.found, &self.book) {
            (Some(found), _) => found,
            (_, Some(book)) => &book.entries,
            _ => &[],
        }
    }

    /// The entry that stands for the page one is on.
    fn current(&self) -> Option<usize> {
        let now = self.now();
        let bare = |address: &str| address.split('#').next().unwrap_or_default().to_lowercase();
        let entries = self.entries();
        let is = |entry: &Entry| entry.goes.as_deref() == Some(now);
        entries.iter().position(is).or_else(|| {
            let own = bare(now);
            entries.iter().position(|entry| !own.is_empty() && entry.goes.as_deref().is_some_and(|goes| bare(goes) == own))
        })
    }

    /// Opens what the page one is on stands in.
    fn reveal(&mut self) {
        if self.found.is_some() || !self.search.is_empty() {
            return;
        }
        let Some(at) = self.current() else { return };
        let entries = self.entries();
        let mut depth = entries[at].depth;
        let mut outer = Vec::new();
        for (above, entry) in entries.iter().enumerate().take(at).rev() {
            if entry.depth < depth {
                outer.push(above);
                depth = entry.depth;
            }
        }
        // What is chosen shows what is in it as well.
        outer.push(at);
        self.open.extend(outer);
        let row = self.listed().iter().position(|(own, _)| *own == at).unwrap_or(0) as f32 * ROW;
        let high = self.side_area(self.desk.area.h).h;
        if high > 0.0 && (row < self.side.goal() || row + ROW > self.side.goal() + high) {
            self.side.go((row - high / 3.0).max(0.0));
        }
    }

    fn side_area(&self, h: f32) -> Rect {
        const FIELD: f32 = 52.0;
        Rect::new(0.0, HEADER + FIELD, SIDE, (h - FIELD).max(0.0))
    }

    fn side_most(&self) -> f32 {
        (self.rows as f32 * ROW + 12.0 - self.side_area(self.side_height()).h).max(0.0)
    }

    fn side_height(&self) -> f32 {
        self.desk.area.bottom() - HEADER
    }

    /// Looks through every page. Only help files have so many that it helps.
    fn look_through(&mut self, win: Win) {
        let Some(What::Help(help)) = self.book.as_ref().map(|book| &book.what) else { return };
        let what = self.search.text().trim().to_string();
        if what.is_empty() {
            return;
        }
        let twin: Help = help.twin();
        self.is_searching = true;
        self.beside(win, move |goes_on| Told::Found(twin.search(&what, goes_on)));
    }

    fn search_changed(&mut self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
        (self.found, self.is_searching) = (None, false);
        self.side = Scroll::default();
        if self.search.is_empty() {
            self.reveal();
        }
    }

    // What came along.

    fn attached(&self) -> &[Attached] {
        self.book.as_ref().map_or(&[], |book| &book.attached)
    }

    fn open_attached(&mut self, at: usize) {
        let Some(file) = self.attached().get(at) else { return };
        let moment = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
        let folder = std::env::temp_dir().join("K Suite mail").join(moment.to_string());
        let path = folder.join(clean(&file.name));
        if let Err(error) = std::fs::create_dir_all(&folder).and_then(|()| save(file, &path)) {
            return self.say(format!("It cannot be opened: {}", paper::why(&error)));
        }
        kit::open(&path.to_string_lossy());
    }

    fn save_attached(&mut self, win: Win, at: usize) {
        let Some(file) = self.attached().get(at) else { return };
        let name = clean(&file.name);
        let wish = Wish { mode: "save", title: "Save", near: self.path.as_deref(), name: &name, types: &[("Every file", "*.*")], kind: 0 };
        let Some(path) = kit::window::modal(|| wish.ask(win.hwnd)).pop() else { return };
        match save(file, &path) {
            Ok(()) => self.say(format!("Saved {}", name_of(&path))),
            Err(error) => self.say(format!("Not saved: {}", paper::why(&error))),
        }
    }

    fn save_all(&mut self, win: Win) {
        let wish = Wish { mode: "folder", title: "Save everything here", near: self.path.as_deref(), name: "", types: &[], kind: 0 };
        let Some(folder) = kit::window::modal(|| wish.ask(win.hwnd)).pop() else { return };
        let files = self.attached();
        let saved: std::io::Result<()> = files.iter().try_for_each(|file| save(file, &free(&folder, &clean(&file.name))));
        let count = files.len();
        match saved {
            Ok(()) => self.say(format!("Saved {count} files in {}", name_of(&folder))),
            Err(error) => self.say(format!("Not everything was saved: {}", paper::why(&error))),
        }
    }

    fn attached_menu(&mut self, win: Win, at: usize, place: POINT) {
        const OPEN: u32 = 1;
        const SAVE: u32 = 2;
        let Some(file) = self.attached().get(at) else { return };
        let is_shown = is_only_shown(&file.name);
        let mut items = vec![Item::new(OPEN, "Open").glyph("\u{E8E5}").off(!is_shown), Item::new(SAVE, "Save").glyph("\u{E74E}")];
        if !is_shown {
            items.push(Item::line());
            items.push(Item::new(0, "It could be a program, so it can only be saved").off(true));
        }
        match popup::show(win, place, items) {
            Some(OPEN) => self.open_attached(at),
            Some(SAVE) => self.save_attached(win, at),
            _ => {}
        }
    }

    // Sheets.

    fn widest_sheet(&self) -> f32 {
        let Some(What::Sheets(sheets)) = self.book.as_ref().map(|book| &book.what) else { return 1.0 };
        (0..sheets.count()).map(|at| sheets.size(at).0).fold(1.0, f32::max)
    }

    /// How large the sheets are shown: as wide as there is room at 100%.
    fn sheet_zoom(&self, area: Rect) -> f32 {
        ((area.w - GAP * 2.0) / self.widest_sheet()).clamp(0.1, 1.4) * self.taste.zoom
    }

    fn draw_sheets(&mut self, c: &mut Canvas, area: Rect) {
        let (zoom, wide) = (self.sheet_zoom(area), self.sheets_wide(area));
        self.aside = self.aside.clamp(0.0, wide - area.w);
        let Some(What::Sheets(sheets)) = self.book.as_ref().map(|book| &book.what) else { return };
        let scale = c.scale;
        let mut y = area.y + GAP - self.sheets.x();
        let mut seen = Vec::new();
        for at in 0..sheets.count() {
            let (w, h) = sheets.size(at);
            let frame = Rect::new((area.x + (wide - w * zoom) / 2.0 - self.aside).round(), y.round(), w * zoom, h * zoom);
            if frame.bottom() > area.y - 200.0 && frame.y < area.bottom() + 200.0 {
                seen.push((at, frame));
            }
            y += h * zoom + GAP;
        }
        self.whole = y + self.sheets.x() - area.y;
        let real = zoom * scale;
        self.drawn.retain(|drawn| seen.iter().any(|(at, _)| *at == drawn.at));
        for (at, _) in &seen {
            let known = self.drawn.iter().position(|drawn| drawn.at == *at);
            if known.is_some_and(|known| (self.drawn[known].zoom - real).abs() < 0.001) {
                continue;
            }
            if let Ok((pixels, w, _)) = sheets.draw(*at, real) {
                known.into_iter().for_each(|known| _ = self.drawn.remove(known));
                self.drawn.push(Drawn { at: *at, zoom: real, pixels, w });
            }
        }
        c.clipped(area, |c| {
            for (at, frame) in &seen {
                c.shadow(*frame, 2.0, 10.0, theme::shadow(40));
                c.fill(*frame, 0.0, theme::WHITE);
                if let Some(drawn) = self.drawn.iter().find(|drawn| drawn.at == *at) {
                    c.pixels_over(&drawn.pixels, drawn.w, (frame.x * scale).round() as i32, (frame.y * scale).round() as i32, 1.0);
                }
            }
        });
        let most = self.sheets_most();
        if most > 0.5 {
            let long = (area.h * area.h / self.whole).max(34.0);
            let bar = Rect::new(area.right() + LANE - 10.0, area.y + 4.0 + (area.h - 8.0 - long) * (self.sheets.x() / most).clamp(0.0, 1.0), 5.0, long);
            c.fill(bar, 2.5, theme::shade(if self.held.is_some() || self.over == Some(Hot::Bar) { 90 } else { 45 }));
            self.hot.push((Rect::new(area.right(), area.y, LANE, area.h), Hot::Bar));
        }
    }

    /// How much room they need with what is beside them.
    fn sheets_wide(&self, area: Rect) -> f32 {
        area.w.max(self.widest_sheet() * self.sheet_zoom(area) + GAP * 2.0)
    }

    fn sheets_most(&self) -> f32 {
        (self.whole - self.desk.area.h).max(0.0)
    }

    /// Which sheet is in the middle of the window.
    fn sheet_now(&self) -> usize {
        let Some(What::Sheets(sheets)) = self.book.as_ref().map(|book| &book.what) else { return 0 };
        let (zoom, middle) = (self.sheet_zoom(self.desk.area), self.sheets.x() + self.desk.area.h / 2.0);
        let mut y = GAP;
        (0..sheets.count()).take_while(|at| {
            let begins = y;
            y += sheets.size(*at).1 * zoom + GAP;
            begins <= middle
        }).count().saturating_sub(1)
    }

    fn go_to_sheet(&mut self, to: usize) {
        let Some(What::Sheets(sheets)) = self.book.as_ref().map(|book| &book.what) else { return };
        let zoom = self.sheet_zoom(self.desk.area);
        let above: f32 = (0..to).map(|at| sheets.size(at).1 * zoom + GAP).sum();
        self.sheets.go(above.min(self.sheets_most()));
    }

    /// What is in the middle of the window stays there.
    fn zoom_to(&mut self, zoom: f32) {
        let (by, half, area) = (zoom / self.taste.zoom, self.desk.area.h / 2.0, self.desk.area);
        let middle = (self.aside + area.w / 2.0) / self.sheets_wide(area);
        self.taste.zoom = zoom;
        self.aside = middle * self.sheets_wide(area) - area.w / 2.0;
        self.whole *= by;
        self.sheets.go(((self.sheets.x() + half) * by - half).clamp(0.0, self.sheets_most()));
        self.sheets.arrive();
    }

    // Everything one can do.

    fn find(&mut self, is_back: bool, from_here: bool) {
        let Some(what) = self.finder.as_ref().map(|finder| finder.what.text().to_string()) else { return };
        let has_found = match (&self.book, self.page) {
            (Some(Book { what: What::Sheets(sheets), .. }), _) => {
                let (count, now, low) = (sheets.count(), self.sheet_now(), what.to_lowercase());
                let order: Vec<usize> = (if from_here { 0 } else { 1 }..=count).map(|step| if is_back { (now + count * 2 - step) % count } else { (now + step) % count }).collect();
                let found = order.into_iter().find(|at| !low.is_empty() && sheets.text(*at).to_lowercase().contains(&low));
                found.into_iter().for_each(|at| self.go_to_sheet(at));
                found.is_some()
            }
            (_, Some(page)) => {
                if from_here {
                    page.select(page.selection().0, page.selection().0);
                }
                page.find(&what, is_back, false)
            }
            _ => false,
        };
        if let Some(finder) = &mut self.finder {
            finder.has_missed = !has_found && !what.is_empty();
        }
    }

    fn begin_finding(&mut self, win: Win) {
        if self.book.is_none() {
            return;
        }
        let chosen = self.page.filter(|_| self.has_page()).map(Page::chosen).filter(|text| !text.is_empty() && !text.contains(['\r', '\n'])).unwrap_or_default();
        let long = chosen.len();
        self.finder = Some(Finder { what: Input::new(&chosen, long), has_missed: false });
        self.keys = Keys::Finder;
        self.give_keys(win);
    }

    fn print(&mut self) {
        let name = self.book.as_ref().map(|book| book.title.clone()).unwrap_or_default();
        let problem = match (&self.book, self.page) {
            (Some(Book { what: What::Sheets(sheets), .. }), _) => print::hand_in(&name, |folder| sheets.save(folder)),
            (Some(_), Some(page)) => print::print(page, &self.sheet, &name),
            _ => None,
        };
        problem.into_iter().for_each(|problem| self.say(problem));
    }

    fn choose(&mut self, win: Win) {
        let types = [("What Reader reads", book::READABLE), ("Every file", "*.*")];
        let wish = Wish { mode: "many", title: "Open", near: self.path.as_deref(), name: "", types: &types, kind: 0 };
        let chosen = kit::window::modal(|| wish.ask(win.hwnd));
        chosen.iter().for_each(|path| self.show(win, path));
    }

    /// Opens a file here if nothing is open yet, and in a new window otherwise.
    fn show(&mut self, win: Win, path: &Path) {
        if paper::go_to(SHOWS, path) {
            return;
        }
        if self.book.is_some() {
            return another(path, None);
        }
        self.open(path, None);
        self.begin(win);
    }

    fn zoom_menu(&mut self, win: Win) {
        let area = self.hot.iter().find(|(_, hot)| *hot == Hot::Zoom).map(|(area, _)| *area).unwrap_or_default();
        let items = (1..).zip(ZOOMS).map(|(id, zoom)| Item::new(id, format!("{:.0}%", zoom * 100.0)).mark(Mark::Dot, (zoom - self.taste.zoom).abs() < 0.01)).collect();
        if let Some(id) = popup::show(win, win.screen(area.x, area.bottom() + 4.0), items) {
            self.zoom_to(ZOOMS[id as usize - 1]);
        }
    }

    fn main_menu(&mut self, win: Win) {
        const OPEN: u32 = 1;
        const PRINT: u32 = 2;
        const FIND: u32 = 3;
        const LARGER: u32 = 4;
        const SMALLER: u32 = 5;
        const FETCH: u32 = 6;
        const HOME: u32 = 7;
        let nothing = self.book.is_none();
        let is_help = matches!(self.book.as_ref().map(|book| &book.what), Some(What::Help(_)));
        let mut items = vec![Item::new(OPEN, "Open").glyph("\u{E8E5}").keys("Ctrl+O"), Item::new(PRINT, "Print").glyph("\u{E749}").keys("Ctrl+P").off(nothing), Item::line()];
        if is_help {
            items.push(Item::new(HOME, "First page").glyph("\u{E80F}"));
        }
        if !self.missing.is_empty() {
            items.push(Item::new(FETCH, "Show pictures from the web").glyph("\u{E8B9}").off(self.is_fetching));
        }
        items.extend([
            Item::new(FIND, "Find").glyph("\u{E721}").keys("Ctrl+F").off(nothing),
            Item::line(),
            Item::new(LARGER, "Larger").glyph("\u{E8A3}").keys("Ctrl++").off(nothing),
            Item::new(SMALLER, "Smaller").glyph("\u{E71F}").keys("Ctrl+-").off(nothing),
        ]);
        match popup::show(win, win.screen(14.0, HEADER - 4.0), items).unwrap_or(0) {
            OPEN => self.choose(win),
            PRINT => self.print(),
            FIND => self.begin_finding(win),
            HOME => {
                let home = self.book.as_ref().map(Book::home).unwrap_or_default();
                self.go(win, home);
            }
            FETCH => self.fetch(win),
            LARGER => self.zoom_to(next_zoom(self.taste.zoom, true)),
            SMALLER => self.zoom_to(next_zoom(self.taste.zoom, false)),
            _ => {}
        }
    }

    fn text_menu(&mut self, win: Win, at: isize) {
        const COPY: u32 = 1;
        const ALL: u32 = 2;
        const LINK: u32 = 3;
        const PRINT: u32 = 4;
        let Some(page) = self.page else { return };
        let at = if at == -1 { page.caret() } else { POINT { x: at as i16 as i32, y: (at >> 16) as i16 as i32 } };
        let link = self.link.clone().filter(|link| is_harmless(link));
        let (from, to) = page.selection();
        let mut items = vec![Item::new(COPY, "Copy").glyph("\u{E8C8}").keys("Ctrl+C").off(from == to)];
        if link.is_some() {
            items.push(Item::new(LINK, "Copy the address of the link").glyph("\u{E71B}"));
        }
        items.extend([Item::new(ALL, "Choose everything").glyph("\u{E8B3}").keys("Ctrl+A"), Item::line(), Item::new(PRINT, "Print").glyph("\u{E749}").keys("Ctrl+P")]);
        match popup::show(win, at, items).unwrap_or(0) {
            COPY => page.send(WM_COPY),
            ALL => page.select(0, -1),
            LINK => kit::input::copy(&link.unwrap_or_default()),
            PRINT => self.print(),
            _ => {}
        }
    }

    /// Who the keyboard belongs to by now.
    fn give_keys(&self, win: Win) {
        match self.page.filter(|_| self.keys == Keys::Page && self.has_page()) {
            Some(page) => page.focus(),
            None => {
                win.focus();
                self.page.into_iter().for_each(|page| page.leave(win));
            }
        }
    }

    fn move_by(&mut self, by: f32, scale: f32) {
        if self.has_page() {
            self.desk.move_by(by, scale);
        } else {
            self.sheets.wheel(by, self.sheets_most());
        }
    }

    /// Moves the sheets with the mouse that took hold of them.
    fn pull(&mut self, x: f32, y: f32) {
        let Some((from, above)) = self.grabbed.replace((x, y)) else { return };
        self.aside += from - x;
        self.sheets.go((self.sheets.x() + above - y).clamp(0.0, self.sheets_most()));
        self.sheets.arrive();
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let ctrl = key_down(VK_CONTROL);
        if key_down(VK_MENU) {
            if key == VK_LEFT || key == VK_RIGHT {
                self.turn_page(win, key == VK_LEFT);
            }
            return;
        }
        match key {
            VK_O if ctrl => return self.choose(win),
            VK_P if ctrl => return self.print(),
            VK_F if ctrl => return self.begin_finding(win),
            VK_W if ctrl => return win.ask_to_close(),
            VK_0 | VK_NUMPAD0 if ctrl => return self.zoom_to(1.0),
            VK_OEM_PLUS | VK_ADD if ctrl => return self.zoom_to(next_zoom(self.taste.zoom, true)),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => return self.zoom_to(next_zoom(self.taste.zoom, false)),
            VK_F3 => return self.find(key_down(VK_SHIFT), false),
            _ => {}
        }
        match self.keys {
            Keys::Finder => match key {
                VK_ESCAPE => {
                    (self.finder, self.keys) = (None, Keys::Page);
                    self.give_keys(win);
                }
                VK_RETURN => self.find(key_down(VK_SHIFT), false),
                _ => {
                    if self.finder.as_mut().is_some_and(|finder| finder.what.key(key.0)) {
                        self.find(false, true);
                    }
                }
            },
            Keys::Search => match key {
                VK_ESCAPE if self.search.is_empty() => {
                    self.keys = Keys::Page;
                    self.give_keys(win);
                }
                VK_ESCAPE => {
                    self.search.clear();
                    self.search_changed();
                }
                VK_RETURN => self.look_through(win),
                _ => {
                    let before = self.search.text().to_string();
                    self.search.key(key.0);
                    if self.search.text() != before {
                        self.search_changed();
                    }
                }
            },
            Keys::Page => {
                let (step, high) = (56.0, self.desk.area.h - 40.0);
                match key {
                    VK_ESCAPE if self.finder.is_some() => self.finder = None,
                    VK_ESCAPE => win.ask_to_close(),
                    VK_BACK => self.turn_page(win, true),
                    VK_UP => self.move_by(-step, win.scale()),
                    VK_DOWN => self.move_by(step, win.scale()),
                    VK_LEFT => self.aside -= step,
                    VK_RIGHT => self.aside += step,
                    VK_PRIOR => self.move_by(-high, win.scale()),
                    VK_SPACE | VK_NEXT => self.move_by(high, win.scale()),
                    VK_HOME => self.move_by(f32::MIN / 4.0, win.scale()),
                    VK_END => self.move_by(f32::MAX / 4.0, win.scale()),
                    _ => {}
                }
            }
        }
    }

    fn letter(&mut self, letter: char) {
        if letter.is_control() {
            return;
        }
        match self.keys {
            Keys::Finder => {
                if let Some(finder) = &mut self.finder {
                    finder.what.char(letter);
                }
                self.find(false, true);
            }
            Keys::Search => {
                self.search.char(letter);
                self.search_changed();
            }
            Keys::Page => {}
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn area_of(&self, hot: Hot) -> Rect {
        self.hot.iter().find(|(_, own)| *own == hot).map(|(area, _)| *area).unwrap_or_default()
    }

    fn down(&mut self, win: Win, x: f32, y: f32) {
        self.pressed = self.at(x, y);
        match self.pressed {
            Some(Hot::Bar) if self.has_page() => {
                win.capture(true);
                self.desk.grab(x, y);
            }
            Some(Hot::Bar) => {
                win.capture(true);
                self.held = Some(y);
                self.drag(y);
            }
            Some(Hot::SideBar) => {
                win.capture(true);
                self.side_held = Some(y);
                self.drag(y);
            }
            Some(Hot::What | Hot::Search) => {
                let hot = self.pressed.unwrap_or(Hot::What);
                let left = self.area_of(hot).x + if hot == Hot::Search { 34.0 } else { 12.0 };
                let field = if hot == Hot::Search { Some(&mut self.search) } else { self.finder.as_mut().map(|finder| &mut finder.what) };
                field.into_iter().for_each(|field| field.click(&mut self.text, PLAIN, left, x));
                self.keys = if hot == Hot::Search { Keys::Search } else { Keys::Finder };
                self.give_keys(win);
            }
            None if self.book.is_some() && !self.has_page() && self.desk.area.has(x, y) => {
                win.capture(true);
                self.grabbed = Some((x, y));
            }
            _ => {}
        }
    }

    /// Moves what is held at its bar to where the mouse is.
    fn drag(&mut self, y: f32) {
        let part = |area: Rect| ((y - area.y - 20.0) / (area.h - 40.0).max(1.0)).clamp(0.0, 1.0);
        if self.held.is_some() {
            self.sheets.go(part(self.desk.area) * self.sheets_most());
            self.sheets.arrive();
        } else if self.side_held.is_some() {
            self.side.go(part(self.side_area(self.side_height())) * self.side_most());
            self.side.arrive();
        } else {
            self.desk.drag(y);
        }
    }

    fn up(&mut self, win: Win, x: f32, y: f32) {
        win.capture(false);
        let was_held = self.desk.let_go() | self.held.take().is_some() | self.grabbed.take().is_some() | self.side_held.take().is_some();
        let Some(hot) = self.pressed.take().filter(|hot| !was_held && self.at(x, y) == Some(*hot)) else { return };
        match hot {
            Hot::Menu => self.main_menu(win),
            Hot::Side => self.taste.has_side = !self.taste.has_side,
            Hot::Back | Hot::Forward => self.turn_page(win, hot == Hot::Back),
            Hot::Find => self.begin_finding(win),
            Hot::Print => self.print(),
            Hot::Minimise => return win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => return win.ask_to_close(),
            Hot::Zoom => self.zoom_menu(win),
            Hot::Entry(at) => match self.entries().get(at).and_then(|entry| entry.goes.clone()) {
                Some(address) => {
                    self.keys = Keys::Page;
                    self.go(win, address);
                }
                None => self.fold(at),
            },
            Hot::Fold(at) => self.fold(at),
            Hot::Previous | Hot::Next => self.find(hot == Hot::Previous, false),
            Hot::Leave => (self.finder, self.keys) = (None, Keys::Page),
            Hot::Attached(at) => {
                let area = self.area_of(hot);
                self.attached_menu(win, at, win.screen(area.x, area.bottom() + 4.0));
            }
            Hot::Others => {
                let area = self.area_of(hot);
                let hidden = self.hot.iter().filter(|(_, hot)| matches!(hot, Hot::Attached(_))).count();
                let items = self.attached().iter().enumerate().skip(hidden).map(|(at, file)| Item::new(at as u32 + 1, file.name.clone())).collect();
                let place = win.screen(area.x, area.bottom() + 4.0);
                if let Some(id) = popup::show(win, place, items) {
                    self.attached_menu(win, id as usize - 1, place);
                }
            }
            Hot::SaveAll => self.save_all(win),
            Hot::Fetch => self.fetch(win),
            Hot::Open => self.choose(win),
            Hot::What | Hot::Search | Hot::Bar | Hot::SideBar => return,
        }
        self.give_keys(win);
    }

    fn fold(&mut self, at: usize) {
        if !self.open.remove(&at) {
            self.open.insert(at);
        }
    }

    fn close(&mut self) {
        self.turn.fetch_add(1, Ordering::Relaxed);
        self.taste.save();
        kit::window::quit();
    }
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        let is_press = matches!(event, Event::Down(..) | Event::Double(..));
        let left = self.page.filter(|_| self.has_page()).map_or(Some(event), |page| page.hear(win, event));
        let Some(event) = left else {
            if is_press {
                self.keys = Keys::Page;
            }
            return win.redraw();
        };
        match event {
            Event::User(START, ..) => self.start(win),
            Event::User(TOLD, ..) => self.take_told(win),
            Event::User(page::SELECTED, ..) => {
                if let Some(page) = self.page {
                    self.desk.follow(page, win.scale());
                }
            }
            Event::User(page::HEIGHT, ..) => {}
            Event::User(page::KEY, key, _) => self.key(win, VIRTUAL_KEY(key as u16)),
            Event::User(page::WHEEL, turn, _) => return self.event(win, Event::Wheel(turn as isize as f32 / 120.0)),
            Event::User(page::MENU, _, at) => self.text_menu(win, at),
            Event::User(page::LINK, from, to) => self.follow(win, from as i32, to as i32),
            Event::User(page::OVER_LINK, from, to) => {
                let link = self.page.and_then(|page| page.link(from as i32, to as i32));
                win.timer(LINK_AWAY, 1500, 200);
                if link == self.link {
                    return;
                }
                self.link = link;
            }
            Event::User(..) => return,
            Event::Timer(LINK_AWAY) => {
                win.stop_timer(LINK_AWAY);
                self.link = None;
            }
            Event::Active(true) => self.give_keys(win),
            Event::Move(_, y) if self.desk.is_held() || self.held.is_some() || self.side_held.is_some() => self.drag(y),
            Event::Move(x, y) if self.grabbed.is_some() => self.pull(x, y),
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.down(win, x, y),
            Event::Up(Button::Left, x, y) => self.up(win, x, y),
            Event::Wheel(turns) => {
                let (x, y) = win.inside(kit::window::pointer());
                if key_down(VK_CONTROL) {
                    self.zoom_to(next_zoom(self.taste.zoom, turns > 0.0));
                } else if self.has_side() && x < SIDE && y > HEADER {
                    self.side.wheel(-turns * 84.0, self.side_most());
                } else if self.has_page() {
                    self.desk.wheel(turns, win.scale());
                } else if key_down(VK_SHIFT) {
                    self.aside -= turns * 96.0;
                } else {
                    self.sheets.wheel(-turns * 96.0, self.sheets_most());
                }
            }
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(letter) => self.letter(letter),
            Event::Dropped(handle) => kit::menu::dropped(handle).iter().for_each(|path| self.show(win, path)),
            Event::Resized => {
                if !win.maximised() && !win.minimised() {
                    self.taste.size = win.outer_size();
                }
            }
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => return self.close(),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        let scale = win.scale();
        let page = self.page.filter(|_| self.has_page());
        let mut is_moving = self.desk.step(dt, page, scale) | self.side.step(dt, self.side_most()) | self.sheets.step(dt, self.sheets_most());
        self.draw(c);
        if let Some(page) = page {
            self.desk.lay(page, &self.sheet, scale);
            // The page says how high it is only after it was laid out.
            if let Some(going) = self.going.take_if(|_| page.tall() > 0) {
                self.desk.step(0.0, Some(page), scale);
                match going {
                    Going::Letter(letter) => self.desk.go_to(page.height_of(letter), scale),
                    Going::Down(down) => self.desk.come_back(down),
                }
                self.desk.lay(page, &self.sheet, scale);
                is_moving = true;
            }
            page.draw(c);
        }
        is_moving || self.side.is_past(self.side_most()) || self.sheets.is_past(self.sheets_most())
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        let usual = if matches!(self.over, Some(Hot::What | Hot::Search)) { Pointer::Text } else { Pointer::Arrow };
        self.page.filter(|_| self.over.is_none() && self.has_page()).and_then(Page::pointer).unwrap_or(usual)
    }

    fn least(&self) -> (i32, i32) {
        (560, 400)
    }
}

/// How it looks.
impl View {
    fn icon_button(&mut self, c: &mut Canvas, x: f32, y: f32, glyph: &str, size: f32, hot: Hot, is_free: bool) {
        let area = Rect::around(x, y, 30.0, 30.0);
        if self.over == Some(hot) && is_free {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, if is_free { theme::ink() } else { theme::faint() });
        self.hot.push((area, hot));
    }

    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = (c.w as f32, c.h as f32);
        c.clear(theme::page());
        self.hot.clear();
        let left = if self.has_side() { SIDE } else { 0.0 };
        let has_files = !self.attached().is_empty();
        let has_strip = !self.missing.is_empty() && self.has_page();
        let top = HEADER + has_files as u8 as f32 * STRIP + has_strip as u8 as f32 * STRIP + self.finder.is_some() as u8 as f32 * FINDER;
        let area = Rect::new(left, top, w - left - LANE, (h - top - FOOTER).max(1.0));
        if self.has_page() {
            self.desk.measure(area, &self.sheet, self.taste.zoom);
            if let Some(lane) = self.desk.draw(c, self.over == Some(Hot::Bar)) {
                self.hot.push((lane, Hot::Bar));
            }
        } else {
            self.desk.area = area;
            if self.book.is_some() {
                self.draw_sheets(c, area);
            } else {
                self.draw_nothing(c, area);
            }
        }
        c.fill(Rect::new(0.0, 0.0, w, top), 0.0, theme::sheet());
        c.fill(Rect::new(left, top - 1.0, w - left, 1.0), 0.0, theme::line());
        let mut y = HEADER;
        if has_files {
            self.draw_attached(c, Rect::new(left, y, w - left, STRIP));
            y += STRIP;
        }
        if has_strip {
            self.draw_strip(c, Rect::new(left, y, w - left, STRIP));
            y += STRIP;
        }
        self.draw_finder(c, Rect::new(left, y, w - left, FINDER));
        self.header(c, w);
        self.footer(c, w, h);
        if left > 0.0 {
            self.draw_side(c, h);
        }
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        self.icon_button(c, 28.0, y, "\u{E700}", 14.0, Hot::Menu, true);
        let mut x = 66.0;
        if self.book.as_ref().is_some_and(|book| !book.entries.is_empty()) {
            self.icon_button(c, x, y, "\u{E8A0}", 14.0, Hot::Side, true);
            x += 32.0;
        }
        if self.seen.len() > 1 {
            self.icon_button(c, x, y, "\u{E72B}", 13.0, Hot::Back, self.at > 0);
            self.icon_button(c, x + 32.0, y, "\u{E72A}", 13.0, Hot::Forward, self.at + 1 < self.seen.len());
        }
        self.icon_button(c, w - 28.0, y, "\u{E8BB}", 10.5, Hot::Close, true);
        self.icon_button(c, w - 62.0, y, if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, true);
        self.icon_button(c, w - 96.0, y, "\u{E921}", 10.5, Hot::Minimise, true);
        if self.book.is_some() {
            self.icon_button(c, w - 142.0, y, "\u{E749}", 13.0, Hot::Print, true);
            self.icon_button(c, w - 174.0, y, "\u{E721}", 13.0, Hot::Find, true);
        }
        let title = self.book.as_ref().map_or("Reader", |book| &book.title).to_string();
        let name = self.text.fit(&title, TITLE, w - 400.0);
        self.text.draw(c, &name, TITLE, (w / 2.0, y - 0.5), Align::Centre, theme::ink());
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        c.fill(Rect::new(0.0, h - FOOTER, w, FOOTER), 0.0, theme::sheet());
        c.fill(Rect::new(0.0, h - FOOTER, w, 1.0), 0.0, theme::line());
        let y = h - FOOTER / 2.0;
        let mut right = w - EDGE;
        if self.book.is_some() {
            let area = Rect::new(w - EDGE - 48.0, y - 10.5, 56.0, 21.0);
            if self.over == Some(Hot::Zoom) {
                c.fill(area, 7.0, theme::hover());
            }
            self.text.draw(c, &format!("{:.0}%", self.taste.zoom * 100.0), SMALL, (area.centre().0, y - 0.5), Align::Centre, theme::muted());
            self.hot.push((area, Hot::Zoom));
            right = area.x - 12.0;
        }
        if let Some(What::Sheets(sheets)) = self.book.as_ref().map(|book| &book.what) {
            let place = format!("Page {} of {}", self.sheet_now() + 1, sheets.count());
            right -= self.text.draw(c, &place, SMALL, (right, y - 0.5), Align::Right, theme::muted()) + 14.0;
        }
        let said = self.said.as_ref().filter(|(_, moment)| moment.elapsed().as_secs() < 12).map(|(said, _)| said.clone());
        let (words, colour) = match (&self.link, said) {
            (Some(link), _) if link.contains(':') => (link.clone(), theme::muted()),
            (_, Some(said)) => (said, theme::accent()),
            _ => (String::new(), theme::muted()),
        };
        self.text.draw_fit(c, &words, SMALL, (EDGE, y - 0.5), right - EDGE, colour);
    }

    fn draw_nothing(&mut self, c: &mut Canvas, area: Rect) {
        let (x, y) = area.centre();
        let (title, words) = if self.problem.is_empty() { ("Nothing is open", "Reader shows help files, mails, contacts, dates and XPS sheets.") } else { ("This cannot be read", self.problem.as_str()) };
        let words = words.to_string();
        self.text.draw(c, title, Style::ui(18.0, 600), (x, y - 40.0), Align::Centre, theme::ink());
        for (at, row) in self.text.in_lines(&words, PLAIN, (area.w - 80.0).min(520.0), 3).iter().enumerate() {
            self.text.draw(c, row, PLAIN, (x, y - 12.0 + at as f32 * 19.0), Align::Centre, theme::muted());
        }
        let wide = self.text.width("Open a file", BUTTON) + 34.0;
        let pill = Rect::around(x, y + 62.0, wide, 34.0);
        c.fill(pill, 17.0, theme::accent());
        if self.over == Some(Hot::Open) {
            c.fill(pill, 17.0, theme::hover());
        }
        self.text.draw(c, "Open a file", BUTTON, (x, pill.centre().1 - 0.5), Align::Centre, theme::WHITE);
        self.hot.push((pill, Hot::Open));
    }

    fn pill(&mut self, c: &mut Canvas, right: f32, y: f32, label: &str, hot: Hot) -> f32 {
        let wide = self.text.width(label, BUTTON) + 24.0;
        let area = Rect::new(right - wide, y - 15.0, wide, 30.0);
        c.fill(area, 9.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
        self.text.draw(c, label, BUTTON, (area.centre().0, y - 0.5), Align::Centre, theme::ink());
        self.hot.push((area, hot));
        area.x
    }

    fn draw_attached(&mut self, c: &mut Canvas, area: Rect) {
        let y = area.centre().1 - 2.0;
        let files: Vec<(String, String)> = self.attached().iter().map(|file| (file.name.clone(), kit::amount(file.bytes.len() as u64))).collect();
        let mut room = area.right() - 14.0;
        if files.len() > 1 {
            room = self.pill(c, room, y, "Save all", Hot::SaveAll) - 10.0;
        }
        const OTHERS: f32 = 84.0;
        let mut x = area.x + 14.0;
        let last = files.len() - 1;
        for (at, (name, size)) in files.iter().enumerate() {
            let own = self.text.fit(name, PLAIN, 220.0);
            let wide = 34.0 + self.text.width(&own, PLAIN) + 8.0 + self.text.width(size, SMALL) + 12.0;
            if x + wide > room - if at < last { OTHERS } else { 0.0 } {
                self.pill(c, x + OTHERS, y, &format!("{} more", files.len() - at), Hot::Others);
                break;
            }
            let chip = Rect::new(x, y - 15.0, wide, 30.0);
            let hot = Hot::Attached(at);
            c.fill(chip, 9.0, theme::side());
            if self.over == Some(hot) {
                c.fill(chip, 9.0, theme::hover());
            }
            self.text.draw(c, "\u{E723}", Style::icon(12.0), (chip.x + 18.0, y), Align::Centre, theme::muted());
            let end = chip.x + 32.0 + self.text.draw(c, &own, PLAIN, (chip.x + 32.0, y - 0.5), Align::Left, theme::ink());
            self.text.draw(c, size, SMALL, (end + 8.0, y - 0.5), Align::Left, theme::muted());
            self.hot.push((chip, hot));
            x = chip.right() + 8.0;
        }
    }

    fn draw_strip(&mut self, c: &mut Canvas, area: Rect) {
        let y = area.centre().1 - 2.0;
        let room = if self.is_fetching {
            let wide = self.text.draw(c, "Fetching\u{2026}", SMALL, (area.right() - 18.0, y - 0.5), Align::Right, theme::muted());
            area.right() - 30.0 - wide
        } else {
            self.pill(c, area.right() - 14.0, y, "Show them", Hot::Fetch) - 12.0
        };
        let words = "Pictures from the web are left out: fetching them tells the sender that you read this.";
        self.text.draw_fit(c, words, SMALL, (area.x + EDGE, y - 0.5), room - area.x - EDGE, theme::muted());
    }

    fn draw_finder(&mut self, c: &mut Canvas, area: Rect) {
        let Some(finder) = self.finder.take() else { return };
        let y = area.centre().1 - 1.0;
        let mut x = area.right() - 28.0;
        self.icon_button(c, x, y, "\u{E8BB}", 9.5, Hot::Leave, true);
        for (glyph, hot) in [("\u{E70D}", Hot::Next), ("\u{E70E}", Hot::Previous)] {
            x -= 32.0;
            self.icon_button(c, x, y, glyph, 11.0, hot, true);
        }
        let field = Rect::new(area.x + 14.0, y - 15.0, x - 24.0 - area.x - 14.0, 30.0);
        self.field(c, field, &finder.what, "Find on this page", if finder.has_missed { "None" } else { "" }, self.keys == Keys::Finder, 12.0);
        self.hot.push((field, Hot::What));
        self.finder = Some(finder);
    }

    #[allow(clippy::too_many_arguments)]
    fn field(&mut self, c: &mut Canvas, area: Rect, input: &Input, hint: &str, note: &str, on: bool, left: f32) {
        c.fill(area, 9.0, theme::side());
        if on {
            c.stroke(area, 9.0, 1.5, theme::accent());
        }
        let wide = self.text.draw(c, note, SMALL, (area.right() - 10.0, area.centre().1 - 0.5), Align::Right, theme::muted());
        let inner = Rect::new(area.x + left, area.y, area.w - left - 16.0 - wide, area.h);
        if on {
            input.draw(c, &mut self.text, PLAIN, inner, theme::ink());
        } else {
            self.text.draw_fit(c, input.text(), PLAIN, (inner.x, inner.centre().1 - 0.5), inner.w, theme::ink());
        }
        if input.is_empty() {
            self.text.draw(c, hint, PLAIN, (inner.x + 3.0, inner.centre().1 - 0.5), Align::Left, theme::faint());
        }
    }

    fn draw_side(&mut self, c: &mut Canvas, h: f32) {
        let whole = Rect::new(0.0, HEADER, SIDE, h - HEADER - FOOTER);
        c.fill(whole, 0.0, theme::sheet());
        c.fill(Rect::new(SIDE - 1.0, HEADER, 1.0, whole.h), 0.0, theme::line());
        c.fill(Rect::new(0.0, HEADER - 1.0, SIDE, 1.0), 0.0, theme::line());
        let is_help = matches!(self.book.as_ref().map(|book| &book.what), Some(What::Help(_)));
        let field = Rect::new(12.0, HEADER + 10.0, SIDE - 24.0, 32.0);
        let input = std::mem::take(&mut self.search);
        self.field(c, field, &input, "Search", "", self.keys == Keys::Search, 34.0);
        self.search = input;
        self.text.draw(c, "\u{E721}", Style::icon(12.0), (field.x + 18.0, field.centre().1), Align::Centre, theme::muted());
        self.hot.push((field, Hot::Search));

        let area = self.side_area(whole.h);
        let listed = self.listed();
        self.rows = listed.len();
        let current = self.current();
        let has_note = is_help && !self.search.is_empty();
        let note = match (&self.found, self.is_searching) {
            (_, true) => "Looking through every page\u{2026}".to_string(),
            (Some(found), _) if found.is_empty() => "No page has that".into(),
            (Some(found), _) => format!("On {} {}", found.len(), if found.len() == 1 { "page" } else { "pages" }),
            _ => "Enter looks through every page".into(),
        };
        let begins = if has_note { 26.0 } else { 4.0 };
        let entries: Vec<(usize, usize, String, bool)> = {
            let all = self.entries();
            let first = ((self.side.x() - begins) / ROW).floor().max(0.0) as usize;
            let count = (area.h / ROW) as usize + 3;
            let is_tree = self.found.is_none() && self.search.is_empty();
            listed.iter().skip(first).take(count).map(|(at, depth)| (*at, *depth, all[*at].name.clone(), is_tree && Self::has_inside(all, *at))).collect()
        };
        let first = ((self.side.x() - begins) / ROW).floor().max(0.0);
        c.clipped(area, |c| {
            let top = area.y + begins - self.side.x();
            if has_note {
                self.text.draw(c, &note, SMALL, (20.0, top - 14.0), Align::Left, theme::muted());
            }
            for (row, (at, depth, name, has_inside)) in entries.iter().enumerate() {
                let y = top + (first + row as f32) * ROW;
                let line = Rect::new(8.0, y, SIDE - 22.0, ROW - 2.0);
                let inner = line.y.max(area.y);
                let seen = Rect::new(line.x, inner, line.w, (line.bottom().min(area.bottom()) - inner).max(0.0));
                let is_current = current == Some(*at);
                if is_current {
                    c.fill(line, 7.0, theme::tint(0.16));
                } else if self.over == Some(Hot::Entry(*at)) {
                    c.fill(line, 7.0, theme::hover());
                }
                self.hot.push((seen, Hot::Entry(*at)));
                let x = line.x + 8.0 + (*depth).min(9) as f32 * 14.0;
                if *has_inside {
                    let fold = Rect::new(x - 5.0, line.y, 20.0, line.h);
                    let glyph = if self.open.contains(at) { "\u{E70D}" } else { "\u{E76C}" };
                    self.text.draw(c, glyph, Style::icon(8.5), (x + 4.0, line.centre().1), Align::Centre, if self.over == Some(Hot::Fold(*at)) { theme::ink() } else { theme::muted() });
                    self.hot.push((Rect { y: seen.y, h: seen.h, ..fold }, Hot::Fold(*at)));
                }
                let begins = x + 16.0;
                self.text.draw_fit(c, name, PLAIN, (begins, line.centre().1 - 0.5), line.right() - begins - 6.0, if is_current { theme::accent() } else { theme::ink() });
            }
        });
        let most = self.side_most();
        if most > 0.5 {
            let long = (area.h * area.h / (most + area.h)).max(34.0);
            let bar = Rect::new(SIDE - 10.0, area.y + 4.0 + (area.h - 8.0 - long) * (self.side.x() / most).clamp(0.0, 1.0), 5.0, long);
            c.fill(bar, 2.5, theme::shade(if self.side_held.is_some() || self.over == Some(Hot::SideBar) { 90 } else { 45 }));
            self.hot.push((Rect::new(SIDE - 14.0, area.y, 14.0, area.h), Hot::SideBar));
        }
    }
}

/// The window without its paper, which only Windows can draw: `kread --shot FILE|- W H SCALE OUT`
pub fn picture(file: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new(Taste::parse(""));
    if file != "-" {
        view.open(Path::new(file), None);
        let home = view.book.as_ref().map(Book::home).unwrap_or_default();
        view.seen.push((home, 0.0));
        view.reveal();
        if let Some(shown) = view.book.as_ref().and_then(|book| book.show(view.now(), &view.fetched)) {
            view.missing = shown.missing;
        }
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    kit::scale::at(scale, || view.draw(&mut canvas));
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files_are_harmless() {
        assert_eq!(["a:b?.txt", "..", "con.txt", "  x. ", "com1", "comb.txt"].map(clean), ["a_b_.txt", "File", "File con.txt", "x", "File com1", "comb.txt"]);
        let long = clean(&format!("{}.pdf", "a".repeat(400)));
        assert!(long.len() == 150 && long.ends_with(".pdf"));
        assert!(is_only_shown("Photo.JPG") && !["a.exe", "a.pdf.scr", "a", "a.html", "a.lnk", "a.docm", "a.zip", "a.iso"].iter().any(|name| is_only_shown(name)));
    }

    fn view(depths: &[usize]) -> View {
        let mut view = View::new(Taste::parse(""));
        let entry = |(at, depth): (usize, &usize)| Entry { name: format!("Entry {at}"), depth: *depth, goes: Some(format!("/{at}.htm")) };
        view.book = Some(Book { title: String::new(), entries: depths.iter().enumerate().map(entry).collect(), attached: Vec::new(), what: What::One(Default::default()) });
        view
    }

    #[test]
    fn what_is_folded_is_not_listed() {
        let mut view = view(&[0, 1, 2, 1, 0]);
        assert_eq!(view.listed(), [(0, 0), (4, 0)]);
        view.seen.push(("/2.htm#x".into(), 0.0));
        view.reveal();
        assert_eq!(view.listed(), [(0, 0), (1, 1), (2, 2), (3, 1), (4, 0)]);
        view.fold(0);
        assert_eq!(view.listed().len(), 2);
        view.search = Input::new("entry 3", 0);
        assert_eq!(view.listed(), [(3, 0)]);
    }

    #[test]
    fn nothing_that_is_there_is_written_over() {
        let folder = std::env::temp_dir().join(format!("kread {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = Attached { name: "a.txt".into(), bytes: b"x".to_vec() };
        for expected in ["a.txt", "a (2).txt", "a (3).txt"] {
            let path = free(&folder, "a.txt");
            assert_eq!(name_of(&path), expected);
            save(&file, &path).unwrap();
        }
        #[cfg(windows)]
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", folder.join("a.txt").display())).unwrap().contains("ZoneId=3"));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
