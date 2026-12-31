//! The window around the paper: the tools above it, what is counted below it, and the paper itself in between.

use crate::file::{self, Draft, Kind, Paper};
use crate::model::{Block, Cell, Document, Form, Line, Look, Picture, Piece, Row, Sheet, Side, INCH};
use crate::page::{self, Change, Now, Page, Set};
use crate::tools::{self, Hot};
use crate::{clip, picture, print, spell};
use kit::dialog::Dialog;
use kit::motion::Scroll;
use kit::paper::{self, name_of, why};
use kit::popup::{self, Item, Mark};
use kit::{theme, Align, Button, Canvas, Event, Hit, Input, Rect, Style, Text, Win};
use kpick::files::Wish;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::POINT;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The first event: Windows' editor can only be made in a window that is there.
pub const START: u32 = WM_APP + 1;
/// A name on a window that says which file it shows.
pub const SHOWS: PCWSTR = w!("ksuite document");
/// The moment to count the words, and to keep what is not saved.
const COUNT: usize = 1;
const KEEP: usize = 2;

pub const HEADER: f32 = 48.0;
pub const TOOLS: f32 = 44.0;
const FINDER: f32 = 44.0;
const FOOTER: f32 = 30.0;
const EDGE: f32 = 18.0;
/// Beside the paper there is always room for the bar that says where one is.
const LANE: f32 = 16.0;
/// Letters that lean out, and the caret at the end of a full row.
const LEAN: f32 = 4.0;
const TITLE: Style = Style::ui(14.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const BUTTON: Style = Style::ui(12.5, 600);
const ZOOMS: [f32; 8] = [0.5, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0];

/// What is remembered from one time to the next.
pub struct Taste {
    pub size: (i32, i32),
    zoom: f32,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("write.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Self {
        let mut numbers = text.split_whitespace().map(|word| word.parse::<f32>().ok().filter(|number| number.is_finite()));
        let mut next = |usual: f32| numbers.next().flatten().unwrap_or(usual);
        Self { size: (next(980.0).max(660.0) as i32, next(760.0).max(420.0) as i32), zoom: next(1.0).clamp(ZOOMS[0], ZOOMS[7]) }
    }

    fn save(&self) {
        let _ = std::fs::write(Self::file(), format!("{} {} {}", self.size.0, self.size.1, self.zoom));
    }
}

struct Finder {
    what: Input,
    with: Option<Input>,
    /// The keyboard writes into the second field.
    second: bool,
    exact: bool,
    /// The keyboard writes here and not on the paper.
    has_keys: bool,
    has_missed: bool,
}

/// What comes onto the paper once it is there.
enum First {
    Nothing,
    Paper(Paper),
    /// Of a draft, which counts as not saved.
    Draft(Vec<u8>),
}

pub struct Write {
    page: Option<Page>,
    first: First,
    sheet: Sheet,
    lost: Vec<&'static str>,
    path: Option<PathBuf>,
    /// When the file was last written, as far as this window knows.
    stamp: Option<SystemTime>,
    draft: Draft,
    taste: Taste,
    pub now: Now,
    pub can: (bool, bool),
    is_dirty: bool,
    /// How many words and sheets there are.
    counted: Option<(usize, Option<usize>)>,
    finder: Option<Finder>,
    /// What went wrong or was done, and when that was said.
    said: Option<(String, Instant)>,
    only_prints: bool,
    scroll: Scroll,
    /// How much larger the letters are than on paper.
    zoom: f32,
    desk: Rect,
    paper: Rect,
    /// How far down the text is, as it was put there last, and everything that was put there.
    set: i32,
    laid: Option<([i32; 4], [i32; 4])>,
    grabbed: Option<f32>,
    families: Vec<String>,
    pub text: Text,
    pub hot: Vec<(Rect, Hot)>,
    pub over: Option<Hot>,
    maximised: bool,
}

/// Starts this program once more.
pub fn another(arguments: &[&OsStr]) {
    if let Some(program) = kit::sibling("kwrite.exe") {
        let _ = std::process::Command::new(program).args(arguments).spawn();
    }
}

fn plural(count: usize, one: &str) -> String {
    let digits = count.to_string();
    let grouped: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|part| std::str::from_utf8(part).unwrap_or_default()).collect();
    format!("{} {one}{}", grouped.join(","), if count == 1 { "" } else { "s" })
}

/// Words with commas and an "and".
fn listed(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => one.to_string(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// A name for a file from the first words of a text.
fn name_from(text: &str) -> String {
    const LONGEST: usize = 48;
    let first = text.lines().take(50).map(str::trim).find(|text| !text.is_empty()).unwrap_or_default();
    let clean: String = first.chars().take(LONGEST).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)).collect();
    let whole = if first.chars().count() > LONGEST { clean.rsplit_once(' ').map_or(clean.as_str(), |(start, _)| start) } else { &clean };
    let name = whole.trim().trim_end_matches('.');
    if name.is_empty() { "Untitled".into() } else { name.into() }
}

/// Only what a browser or a mail program opens; a document could name a program as well.
fn is_harmless(link: &str) -> bool {
    let start = link.split(':').next().unwrap_or_default().to_lowercase();
    link.contains(':') && ["http", "https", "mailto"].contains(&start.as_str())
}

/// An address as people write it, with what they leave out.
fn whole_address(link: &str) -> String {
    match link.trim() {
        link if link.contains("://") || link.starts_with("mailto:") => link.into(),
        link if link.contains('@') && !link.contains('/') => format!("mailto:{link}"),
        link => format!("https://{link}"),
    }
}

impl Write {
    pub fn new(taste: Taste) -> Self {
        Self {
            page: None,
            first: First::Nothing,
            sheet: file::usual_sheet(),
            lost: Vec::new(),
            path: None,
            stamp: None,
            draft: Draft::default(),
            zoom: taste.zoom,
            taste,
            now: Now::default(),
            can: (false, false),
            is_dirty: false,
            counted: None,
            finder: None,
            said: None,
            only_prints: false,
            scroll: Scroll::default(),
            desk: Rect::default(),
            paper: Rect::default(),
            set: 0,
            laid: None,
            grabbed: None,
            families: Vec::new(),
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            maximised: false,
        }
    }

    /// Reads a file. One that does not exist yet is made when it is saved.
    pub fn open(&mut self, path: &Path) {
        match file::read(path) {
            Ok(Paper::Rich(rich, sheet)) => (self.first, self.sheet) = (First::Paper(Paper::Rich(rich, sheet)), sheet),
            Ok(Paper::Document(document)) => {
                (self.sheet, self.lost) = (document.sheet, document.lost.clone());
                self.first = First::Paper(Paper::Document(document));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return self.say(format!("Cannot open {}: {}", name_of(path), why(&error))),
        }
        self.stamp = file::changed(path);
        self.path = Some(path.into());
        self.said = None;
    }

    /// The window stays out of sight, and only the printing is seen.
    pub fn open_to_print(&mut self, path: &Path) {
        self.open(path);
        self.only_prints = true;
        if self.path.is_some() && self.stamp.is_none() {
            self.say(format!("There is no {}", name_of(path)));
        }
    }

    /// Goes on with what was never saved.
    pub fn restore(&mut self, draft: &Path) -> bool {
        let Some((draft, rich, path)) = Draft::adopt(draft) else { return false };
        self.draft = draft;
        self.stamp = path.as_deref().and_then(file::changed);
        if let Some(Ok(Paper::Document(before))) = path.as_deref().map(file::read) {
            self.lost = before.lost;
        }
        self.path = path;
        self.sheet = crate::rtf::read(&rich).sheet;
        self.first = First::Draft(rich);
        true
    }

    fn start(&mut self, win: Win) {
        match Page::new(win.hwnd) {
            Ok(page) => self.page = Some(page),
            Err(error) => {
                Dialog::new("Write cannot start", error.message()).ask(Some(win));
                return kit::window::quit();
            }
        }
        self.fill(win);
        if self.only_prints {
            if self.said.is_none() {
                self.print();
            }
            if let Some((said, _)) = self.said.take() {
                Dialog::new("Nothing was printed", said).ask(None);
            }
            return kit::window::quit();
        }
        if let Some(page) = self.page {
            page.show();
            page.focus();
        }
    }

    /// Puts what was read onto the paper.
    fn fill(&mut self, win: Win) {
        let Some(page) = self.page else { return };
        page.wrap(&self.sheet);
        let first = std::mem::replace(&mut self.first, First::Nothing);
        let is_draft = matches!(first, First::Draft(_));
        match first {
            First::Nothing => page.load(&file::plain("\n")),
            First::Paper(Paper::Document(document)) => page.load(&document),
            First::Paper(Paper::Rich(rich, _)) | First::Draft(rich) => page.load_rtf(&rich),
        }
        self.is_dirty = is_draft;
        (self.scroll, self.laid, self.set) = (Scroll::default(), None, 0);
        self.look(win);
        self.count();
        self.announce(win);
    }

    fn say(&mut self, words: String) {
        self.said = Some((words, Instant::now()));
    }

    fn name(&self) -> String {
        self.path.as_deref().map_or("Untitled".into(), name_of)
    }

    fn announce(&self, win: Win) {
        win.title(&format!("{} - Write", self.name()));
        paper::shows(win, SHOWS, self.path.as_deref());
    }

    // What happens on the paper.

    /// Learns how the chosen letters look, and goes where the editor went.
    fn look(&mut self, win: Win) {
        let Some(page) = self.page else { return };
        (self.now, self.can) = (page.now(), page.can_undo());
        self.follow(win);
    }

    fn follow(&mut self, win: Win) {
        let Some(at) = self.page.map(Page::scrolled).filter(|at| *at != self.set) else { return };
        self.set = at;
        self.scroll.go(self.above() + at as f32 / win.scale());
        self.scroll.arrive();
    }

    fn changed(&mut self, win: Win) {
        let Some(page) = self.page else { return };
        if page.is_changed() && !self.is_dirty {
            self.is_dirty = true;
            win.timer(KEEP, 5000, 1000);
        }
        // Not what has just changed the text.
        self.said = self.said.take().filter(|(_, moment)| moment.elapsed().as_secs() < 1);
        win.timer(COUNT, 500, 100);
        self.look(win);
    }

    fn count(&mut self) {
        // Longer ones are only put on sheets when they are printed.
        const MUCH: i32 = 600_000;
        let Some(page) = self.page else { return };
        let words = page.text().split_whitespace().count();
        self.counted = Some((words, (page.length() < MUCH).then(|| page.pages(&self.sheet).len())));
    }

    fn keep(&mut self) {
        let Some(page) = self.page.filter(|_| self.is_dirty) else { return };
        let _ = self.draft.keep(&with_sheet(page.rtf(), &self.sheet), self.path.as_deref());
    }

    // Files.

    /// Saves, and asks for a place first if there is none or it has to be another one.
    fn save(&mut self, win: Win, elsewhere: bool) -> bool {
        let known = self.path.clone().filter(|path| !elsewhere && Kind::of(path).is_some());
        let Some(path) = known.clone().or_else(|| self.ask_for_place(win)) else { return false };
        if known.is_some() && !self.may_save_over(win, &path) {
            return false;
        }
        self.write(win, &path)
    }

    /// Asks before something is lost for good. "Save as" is always there instead.
    fn may_save_over(&mut self, win: Win, path: &Path) -> bool {
        if file::changed(path).is_some_and(|now| Some(now) != self.stamp) {
            let ask = Dialog::new(format!("Save over {}?", name_of(path)), "Another program has changed it meanwhile.");
            if ask.buttons(&["Save over it", "Cancel"]).ask(Some(win)).button != 0 {
                return false;
            }
        }
        if self.lost.is_empty() || Kind::of(path) != Some(Kind::Word) {
            return true;
        }
        let ask = Dialog::new("Some things would be lost", format!("This file has {}, which Write cannot save.", listed(&self.lost))).note("Saved as another file, the old one keeps them.");
        match ask.buttons(&["Save as another file", "Save anyway", "Cancel"]).ask(Some(win)).button {
            0 => {
                self.save(win, true);
                false
            }
            1 => {
                self.lost.clear();
                true
            }
            _ => false,
        }
    }

    fn ask_for_place(&self, win: Win) -> Option<PathBuf> {
        let text = self.page.map(Page::text).unwrap_or_default();
        let own = self.path.as_deref();
        let kind = own.and_then(Kind::of).unwrap_or(Kind::Word);
        let name = own.map_or_else(|| name_from(&text), |path| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        let types = file::KINDS.map(|(_, name, files)| (name, files));
        let at = file::KINDS.iter().position(|(one, ..)| *one == kind).unwrap_or(0);
        let wish = Wish { mode: "save", title: "Save as", near: own, name: &format!("{name}{}", kind.ending()), types: &types, kind: at };
        let path = kit::window::modal(|| wish.ask(win.hwnd)).pop()?;
        // A name of no known kind would be opened as something else.
        Some(if Kind::of(&path).is_some() { path } else { PathBuf::from(format!("{}{}", path.display(), Kind::Word.ending())) })
    }

    fn write(&mut self, win: Win, path: &Path) -> bool {
        let Some(page) = self.page else { return false };
        let bytes = match Kind::of(path) {
            Some(Kind::Word) => crate::docx::write(&page.document(self.sheet)),
            Some(Kind::Rich) => with_sheet(page.rtf(), &self.sheet),
            _ => page.text().replace('\n', "\r\n").into_bytes(),
        };
        if let Err(error) = file::write(path, &bytes) {
            self.say(format!("Not saved: {}", why(&error)));
            return false;
        }
        self.stamp = file::changed(path);
        if self.path.as_deref() != Some(path) {
            self.path = Some(path.into());
            self.announce(win);
        }
        page.saved();
        (self.is_dirty, self.said) = (false, None);
        self.draft.drop();
        win.stop_timer(KEEP);
        true
    }

    fn choose(&mut self, win: Win) {
        let types = [("Documents", file::READABLE), ("Every file", "*.*")];
        let wish = Wish { mode: "many", title: "Open", near: self.path.as_deref(), name: "", types: &types, kind: 0 };
        let chosen = kit::window::modal(|| wish.ask(win.hwnd));
        chosen.iter().for_each(|path| self.show(win, path));
    }

    /// Opens a file here if there is nothing to lose, and in a new window otherwise.
    fn show(&mut self, win: Win, path: &Path) {
        if paper::go_to(SHOWS, path) {
            return;
        }
        if self.path.is_some() || self.is_dirty {
            return another(&[path.as_os_str()]);
        }
        self.open(path);
        self.fill(win);
    }

    fn close(&mut self, win: Win) {
        if self.is_dirty {
            let ask = Dialog::new(format!("Save {}?", self.name()), "It is gone for good otherwise.");
            let is_done = match ask.buttons(&["Save", "Don't save", "Cancel"]).ask(Some(win)).button {
                0 => self.save(win, false),
                button => button == 1,
            };
            if !is_done {
                return;
            }
        }
        self.draft.drop();
        self.taste.save();
        kit::window::quit();
    }

    fn print(&mut self) {
        let Some(page) = self.page else { return };
        if let Some(problem) = print::print(page, &self.sheet, &self.name()) {
            self.say(problem.into());
        }
    }

    // What is put into the text.

    /// Takes up a picture, a link or a table where the caret is.
    fn insert(&mut self, blocks: Vec<Block>) {
        if let Some(page) = self.page {
            page.insert(&Document { blocks, ..Document::default() });
        }
    }

    fn insert_picture(&mut self, bytes: Vec<u8>) {
        match picture::ready(bytes, None) {
            Some(picture) => self.insert(vec![alone(Piece::Picture(self.fitting(picture)))]),
            None => self.say("Windows does not know this kind of picture".into()),
        }
    }

    fn fitting(&self, picture: Picture) -> Picture {
        picture::within(picture, self.sheet.w - self.sheet.left - self.sheet.right)
    }

    fn choose_picture(&mut self, win: Win) {
        let types = [("Pictures", "*.png;*.jpg;*.jpeg;*.gif;*.bmp;*.webp;*.tif;*.tiff;*.heic;*.avif"), ("Every file", "*.*")];
        let wish = Wish { mode: "many", title: "Picture", near: None, name: "", types: &types, kind: 0 };
        for path in kit::window::modal(|| wish.ask(win.hwnd)) {
            self.take_picture(&path);
        }
    }

    fn take_picture(&mut self, path: &Path) {
        match std::fs::read(path) {
            Ok(bytes) => self.insert_picture(bytes),
            Err(error) => self.say(format!("Cannot open {}: {}", name_of(path), why(&error))),
        }
    }

    fn link(&mut self, win: Win) {
        let Some(page) = self.page else { return };
        let chosen = page.chosen();
        let words = chosen.lines().next().unwrap_or_default().trim();
        let start = if words.contains('.') && !words.contains(' ') { words } else { "" };
        let answer = Dialog::new("Link", "Where should it lead?").field(start, false).buttons(&["Add", "Cancel"]).ask(Some(win));
        if answer.button != 0 || answer.text.trim().is_empty() {
            return;
        }
        let look = Look { font: self.now.font.clone().unwrap_or(Look::default().font), size: (self.now.size.unwrap_or(11.0) * 2.0) as i32, link: Some(whole_address(&answer.text)), ..Look::default() };
        let words = if words.is_empty() { answer.text.trim() } else { words };
        self.insert(vec![alone(Piece::Text(words.into(), look))]);
    }

    fn table(&mut self, columns: usize) {
        const ROWS: usize = 3;
        let w = (self.sheet.w - self.sheet.left - self.sheet.right) / columns as i32;
        let cell = || Cell { w, has_frame: true, lines: vec![Line::default()], ..Cell::default() };
        let row = || Row { left: 0, cells: (0..columns).map(|_| cell()).collect() };
        let start = self.page.map_or(0, |page| page.selection().0);
        self.insert(vec![Block::Table((0..ROWS).map(|_| row()).collect()), Block::Line(Line::default())]);
        // Behind the two letters that begin a row.
        self.page.into_iter().for_each(|page| page.select(start + 2, start + 2));
    }

    fn paste(&mut self) {
        match clip::picture() {
            Some(bytes) => self.insert_picture(bytes),
            None => self.page.into_iter().for_each(|page| page.send(WM_PASTE)),
        }
    }

    fn date(&mut self) {
        let now = unsafe { GetLocalTime() };
        const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let month = MONTHS[(now.wMonth as usize).clamp(1, 12) - 1];
        self.page.into_iter().for_each(|page| page.write(&format!("{} {month} {}", now.wDay, now.wYear)));
    }

    // Looking for text.

    fn find(&mut self, win: Win, replace: bool) {
        let Some(page) = self.page else { return };
        let chosen = page.chosen();
        let old = self.finder.take();
        let what = if chosen.is_empty() || chosen.contains('\n') { old.as_ref().map_or(String::new(), |old| old.what.text().into()) } else { chosen };
        self.finder = Some(Finder {
            what: Input::new(&what, what.len()),
            with: replace.then(|| old.as_ref().and_then(|old| old.with.as_ref()).map_or_else(Input::default, |with| Input::new(with.text(), with.text().len()))),
            second: false,
            exact: old.is_some_and(|old| old.exact),
            has_keys: true,
            has_missed: false,
        });
        self.give_keys(win);
    }

    /// The keyboard writes on the paper, unless it writes into the bar.
    fn give_keys(&self, win: Win) {
        if self.finder.as_ref().is_some_and(|finder| finder.has_keys) {
            let _ = unsafe { SetFocus(Some(win.hwnd)) };
        } else if let Some(page) = self.page {
            page.focus();
        }
    }

    fn next(&mut self, is_back: bool, from_here: bool) {
        let (Some(finder), Some(page)) = (&mut self.finder, self.page) else { return };
        if from_here {
            let (from, _) = page.selection();
            page.select(from, from);
        }
        finder.has_missed = !finder.what.is_empty() && !page.find(finder.what.text(), is_back, finder.exact);
    }

    fn replace(&mut self, all: bool) {
        let (Some(finder), Some(page)) = (&self.finder, self.page) else { return };
        let (what, with) = (finder.what.text().to_string(), finder.with.as_ref().map_or("", |with| with.text()).to_string());
        if what.is_empty() {
            return;
        }
        if all {
            let count = page.replace_all(&what, &with, finder.exact);
            return self.say(format!("{} replaced", plural(count, "place")));
        }
        let chosen = page.chosen();
        if chosen == what || !finder.exact && chosen.to_lowercase() == what.to_lowercase() {
            page.write(&with);
        }
        self.next(false, false);
    }

    fn leave_finder(&mut self, win: Win) {
        self.finder = None;
        self.give_keys(win);
    }

    // Keys and menus.

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let down = kit::window::key_down;
        let (shift, ctrl) = (down(VK_SHIFT), down(VK_CONTROL) && !down(VK_MENU));
        let now = self.now.clone();
        match key {
            VK_N if ctrl => another(&["--new".as_ref()]),
            VK_O if ctrl => self.choose(win),
            VK_S if ctrl => _ = self.save(win, shift),
            VK_P if ctrl => self.print(),
            VK_W if ctrl => self.close(win),
            VK_F if ctrl => self.find(win, false),
            VK_H if ctrl => self.find(win, true),
            VK_K if ctrl => self.link(win),
            VK_B if ctrl => self.change(Change::Bold(!now.bold)),
            VK_I if ctrl => self.change(Change::Italic(!now.italic)),
            VK_U if ctrl => self.change(Change::Under(!now.under)),
            VK_OEM_PLUS | VK_ADD if ctrl => self.zoom_by(1),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => self.zoom_by(-1),
            VK_0 | VK_NUMPAD0 if ctrl => self.taste.zoom = 1.0,
            VK_F3 if self.finder.is_some() => self.next(shift, false),
            VK_F3 => self.find(win, false),
            VK_ESCAPE if self.finder.is_some() => self.leave_finder(win),
            _ if self.finder.as_ref().is_some_and(|finder| finder.has_keys) => self.finder_key(key, shift, ctrl),
            VK_V if ctrl => self.paste(),
            _ => {}
        }
    }

    fn finder_key(&mut self, key: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        let Some(finder) = &mut self.finder else { return };
        match key {
            VK_RETURN if finder.second => self.replace(ctrl),
            VK_RETURN | VK_DOWN | VK_UP => self.next(shift || key == VK_UP, false),
            VK_TAB => finder.second = !finder.second && finder.with.is_some(),
            _ => {
                let field = finder.with.as_mut().filter(|_| finder.second).unwrap_or(&mut finder.what);
                let before = field.text().to_string();
                field.key(key.0);
                if field.text() != before && !finder.second {
                    self.next(false, true);
                }
            }
        }
    }

    fn letter(&mut self, letter: char) {
        let Some(finder) = self.finder.as_mut().filter(|finder| finder.has_keys && !letter.is_control()) else { return };
        match finder.with.as_mut().filter(|_| finder.second) {
            Some(with) => with.char(letter),
            None => {
                finder.what.char(letter);
                self.next(false, true);
            }
        }
    }

    fn change(&mut self, change: Change) {
        if let Some(page) = self.page {
            page.change(change);
            self.now = page.now();
        }
    }

    fn set(&mut self, set: Set) {
        if let Some(page) = self.page {
            page.set(set);
            self.now = page.now();
        }
    }

    fn zoom_by(&mut self, steps: i32) {
        let at = self.taste.zoom;
        let next = if steps > 0 { ZOOMS.iter().find(|zoom| **zoom > at + 0.01) } else { ZOOMS.iter().rev().find(|zoom| **zoom < at - 0.01) };
        self.taste.zoom = next.copied().unwrap_or(at);
    }

    fn main_menu(&mut self, win: Win) {
        const NEW: u32 = 1;
        const OPEN: u32 = 2;
        const SAVE: u32 = 3;
        const SAVE_AS: u32 = 4;
        const PRINT: u32 = 5;
        const FIND: u32 = 6;
        const REPLACE: u32 = 7;
        const PICTURE: u32 = 8;
        const LINK: u32 = 9;
        const DATE: u32 = 10;
        const NEW_PAGE: u32 = 11;
        const UPRIGHT: u32 = 12;
        const LYING: u32 = 13;
        const TABLE: u32 = 20;
        const PAPER: u32 = 40;
        const BORDER: u32 = 50;
        let short = (self.sheet.w.min(self.sheet.h), self.sheet.w.max(self.sheet.h));
        let is_lying = self.sheet.w > self.sheet.h;
        let papers = (PAPER..).zip(PAPERS).map(|(id, (name, w, h))| Item::new(id, name).mark(Mark::Dot, (short.0 - w).abs() < 30 && (short.1 - h).abs() < 30));
        let borders = (BORDER..).zip(BORDERS).map(|(id, (name, side, _))| Item::new(id, name).mark(Mark::Dot, (self.sheet.left - side).abs() < 30));
        let ways = [Item::line(), Item::new(UPRIGHT, "Upright").mark(Mark::Dot, !is_lying), Item::new(LYING, "On its side").mark(Mark::Dot, is_lying), Item::line()];
        let tables = (2..=6).map(|columns| Item::new(TABLE + columns, format!("{columns} columns"))).collect();
        let items = vec![
            Item::new(NEW, "New").glyph("\u{E710}").keys("Ctrl+N"),
            Item::new(OPEN, "Open").glyph("\u{E8E5}").keys("Ctrl+O"),
            Item::line(),
            Item::new(SAVE, "Save").glyph("\u{E74E}").keys("Ctrl+S"),
            Item::new(SAVE_AS, "Save as").glyph("\u{E792}").keys("Ctrl+Shift+S"),
            Item::new(PRINT, "Print").glyph("\u{E749}").keys("Ctrl+P"),
            Item::line(),
            Item::new(FIND, "Find").glyph("\u{E721}").keys("Ctrl+F"),
            Item::new(REPLACE, "Replace").glyph("\u{E8AB}").keys("Ctrl+H"),
            Item::line(),
            Item::new(PICTURE, "Picture").glyph("\u{E8B9}"),
            Item::new(LINK, "Link").glyph("\u{E71B}").keys("Ctrl+K"),
            Item::new(0, "Table").glyph("\u{E80A}").with(tables),
            Item::new(DATE, "Today's date").glyph("\u{E787}"),
            Item::new(NEW_PAGE, "New page").glyph("\u{E7C3}"),
            Item::line(),
            Item::new(0, "Paper").glyph("\u{E8A5}").with(papers.chain(ways).chain(borders).collect()),
        ];
        match popup::show(win, win.screen(14.0, HEADER - 4.0), items).unwrap_or(0) {
            NEW => another(&["--new".as_ref()]),
            OPEN => self.choose(win),
            SAVE => _ = self.save(win, false),
            SAVE_AS => _ = self.save(win, true),
            PRINT => self.print(),
            FIND => return self.find(win, false),
            REPLACE => return self.find(win, true),
            PICTURE => self.choose_picture(win),
            LINK => self.link(win),
            DATE => self.date(),
            NEW_PAGE => self.insert(vec![alone(Piece::Text("\u{C}".into(), Look::default()))]),
            UPRIGHT if is_lying => self.lay_out(Sheet { w: self.sheet.h, h: self.sheet.w, ..self.sheet }),
            LYING if !is_lying => self.lay_out(Sheet { w: self.sheet.h, h: self.sheet.w, ..self.sheet }),
            id @ TABLE..PAPER => self.table((id - TABLE) as usize),
            id @ PAPER..BORDER => {
                let (_, w, h) = PAPERS[(id - PAPER) as usize];
                let (w, h) = if is_lying { (h, w) } else { (w, h) };
                self.lay_out(Sheet { w, h, ..self.sheet });
            }
            id @ BORDER.. => {
                let (_, side, end) = BORDERS[(id - BORDER) as usize];
                self.lay_out(Sheet { left: side, right: side, top: end, bottom: end, ..self.sheet });
            }
            _ => {}
        }
        self.give_keys(win);
    }

    /// Gives the paper another form.
    fn lay_out(&mut self, sheet: Sheet) {
        self.sheet = sheet;
        self.is_dirty = true;
        self.laid = None;
        self.page.into_iter().for_each(|page| page.wrap(&sheet));
        self.count();
    }

    /// The menu in the text, at a place on the screen, or at the caret if the keyboard asked for it.
    fn text_menu(&mut self, win: Win, at: isize) {
        const UNDO: u32 = 1;
        const CUT: u32 = 2;
        const COPY: u32 = 3;
        const PASTE: u32 = 4;
        const PLAINLY: u32 = 5;
        const ALL: u32 = 6;
        const LINK: u32 = 7;
        const MEANT: u32 = 20;
        let Some(page) = self.page else { return };
        let (at, word) = match at {
            -1 => (page.caret(), None),
            at => {
                let at = POINT { x: at as i16 as i32, y: (at >> 16) as i16 as i32 };
                (at, page.point_at(at.x, at.y))
            }
        };
        let meant = word.filter(|word| page.chosen() == *word).map(|word| spell::meant(&word)).unwrap_or_default();
        let (from, to) = page.selection();
        let nothing = from == to;
        let words = (MEANT..).zip(&meant).map(|(id, word)| Item::new(id, word.clone()));
        let has_text = kit::input::paste().is_some();
        let rest = [
            Item::line(),
            Item::new(UNDO, "Undo").glyph("\u{E7A7}").keys("Ctrl+Z").off(!self.can.0),
            Item::line(),
            Item::new(CUT, "Cut").glyph("\u{E8C6}").keys("Ctrl+X").off(nothing),
            Item::new(COPY, "Copy").glyph("\u{E8C8}").keys("Ctrl+C").off(nothing),
            Item::new(PASTE, "Paste").glyph("\u{E77F}").keys("Ctrl+V"),
            Item::new(PLAINLY, "Paste only the text").off(!has_text),
            Item::line(),
            Item::new(LINK, "Link").glyph("\u{E71B}").keys("Ctrl+K"),
            Item::new(ALL, "Choose everything").glyph("\u{E8B3}").keys("Ctrl+A"),
        ];
        match popup::show(win, at, words.chain(rest).collect()).unwrap_or(0) {
            UNDO => page.undo(false),
            CUT => page.send(WM_CUT),
            COPY => page.send(WM_COPY),
            PASTE => self.paste(),
            PLAINLY => page.write(&kit::input::paste().unwrap_or_default()),
            ALL => page.select(0, -1),
            LINK => self.link(win),
            id @ MEANT.. => page.write(&meant[(id - MEANT) as usize]),
            _ => {}
        }
        self.give_keys(win);
    }

    fn list(&mut self, win: Win, hot: Hot, items: Vec<Item>) -> Option<usize> {
        let area = self.hot.iter().find(|(_, other)| *other == hot).map(|(area, _)| *area).unwrap_or_default();
        popup::show(win, win.screen(area.x, area.bottom() + 4.0), items).map(|id| id as usize - 1)
    }

    fn choose_font(&mut self, win: Win) {
        if self.families.is_empty() {
            self.families = kit::text::families();
        }
        let own = self.now.font.clone().unwrap_or_default();
        let items = (1..).zip(&self.families).map(|(id, name)| Item::new(id, name.clone()).mark(Mark::Dot, *name == own)).collect();
        if let Some(at) = self.list(win, Hot::Font, items) {
            let name = self.families[at].clone();
            self.change(Change::Font(&name));
        }
    }

    fn choose_size(&mut self, win: Win) {
        const SIZES: [u32; 16] = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 60, 72];
        let own = self.now.size.unwrap_or(0.0);
        let sizes = (1..).zip(SIZES).map(|(id, size)| Item::new(id, size.to_string()).mark(Mark::Dot, size as f32 == own));
        let other = [Item::line(), Item::new(SIZES.len() as u32 + 1, "Another size")];
        let Some(at) = self.list(win, Hot::Size, sizes.chain(other).collect()) else { return };
        if let Some(size) = SIZES.get(at) {
            return self.change(Change::Size(*size as f32));
        }
        let answer = Dialog::new("Size", "How large should the letters be, in points?").field(&tools::number(own), false).buttons(&["OK", "Cancel"]).ask(Some(win));
        if let Some(size) = answer.text.trim().replace(',', ".").parse::<f32>().ok().filter(|size| answer.button == 0 && *size >= 1.0) {
            self.change(Change::Size(size));
        }
    }

    fn choose_colour(&mut self, win: Win, hot: Hot) {
        let is_ink = hot == Hot::Ink;
        let (colours, own) = if is_ink { (&tools::INKS[..], self.now.ink) } else { (&tools::MARKERS[..], self.now.back) };
        let none = Item::new(1, if is_ink { "Automatic" } else { "None" }).mark(Mark::Dot, own.is_none());
        let items = (2..).zip(colours).map(|(id, (name, colour))| Item { picture: Some(tools::spot(*colour)), ..Item::new(id, *name).mark(Mark::Dot, own == Some(*colour)) });
        let Some(at) = self.list(win, hot, [none, Item::line()].into_iter().chain(items).collect()) else { return };
        let colour = at.checked_sub(1).map(|at| colours[at].1);
        self.change(if is_ink { Change::Ink(colour) } else { Change::Back(colour) });
    }

    fn choose_gap(&mut self, win: Win) {
        const GAPS: [f32; 6] = [1.0, 1.15, 1.5, 2.0, 2.5, 3.0];
        let own = self.now.gap.unwrap_or(0.0);
        let items = (1..).zip(GAPS).map(|(id, gap)| Item::new(id, tools::number(gap)).mark(Mark::Dot, (gap - own).abs() < 0.05)).collect();
        if let Some(at) = self.list(win, Hot::Gap, items) {
            self.set(Set::Gap(GAPS[at]));
        }
    }

    fn choose_zoom(&mut self, win: Win) {
        let items = (1..).zip(ZOOMS).map(|(id, zoom)| Item::new(id, format!("{:.0}%", zoom * 100.0)).mark(Mark::Dot, (zoom - self.taste.zoom).abs() < 0.01)).collect();
        if let Some(at) = self.list(win, Hot::Zoom, items) {
            self.taste.zoom = ZOOMS[at];
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn down(&mut self, win: Win, x: f32, y: f32) {
        if self.at(x, y) != Some(Hot::Bar) {
            return;
        }
        let bar = self.bar().unwrap_or_default();
        self.grabbed = Some(if bar.has(x, y) { y - bar.y } else { bar.h / 2.0 });
        win.capture(true);
        self.drag(y);
    }

    fn up(&mut self, win: Win, x: f32, y: f32) {
        win.capture(false);
        if self.grabbed.take().is_some() {
            return;
        }
        let Some(hot) = self.at(x, y) else { return };
        let now = self.now.clone();
        if !matches!(hot, Hot::What | Hot::With | Hot::Exact | Hot::Previous | Hot::Next | Hot::One | Hot::All) {
            if let Some(finder) = &mut self.finder {
                finder.has_keys = false;
            }
        }
        match hot {
            Hot::Menu => return self.main_menu(win),
            Hot::Minimise => return win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.close(win),
            Hot::Undo | Hot::Redo => self.page.into_iter().for_each(|page| page.undo(hot == Hot::Redo)),
            Hot::Font => self.choose_font(win),
            Hot::Size => self.choose_size(win),
            Hot::Bold => self.change(Change::Bold(!now.bold)),
            Hot::Italic => self.change(Change::Italic(!now.italic)),
            Hot::Under => self.change(Change::Under(!now.under)),
            Hot::Through => self.change(Change::Through(!now.through)),
            Hot::Ink | Hot::Marker => self.choose_colour(win, hot),
            Hot::Side(side) => self.set(Set::Side(side)),
            Hot::Dots => self.set(Set::Dots(!now.is_dotted)),
            Hot::Numbers => self.set(Set::Numbers(!now.is_numbered)),
            Hot::Out | Hot::In => self.set(Set::Indent(hot == Hot::In)),
            Hot::Gap => self.choose_gap(win),
            Hot::Picture => self.choose_picture(win),
            Hot::Zoom => self.choose_zoom(win),
            Hot::Previous | Hot::Next => self.next(hot == Hot::Previous, false),
            Hot::One | Hot::All => self.replace(hot == Hot::All),
            Hot::Leave => self.finder = None,
            Hot::Exact => {
                if let Some(finder) = &mut self.finder {
                    finder.exact = !finder.exact;
                }
                self.next(false, true);
            }
            Hot::What | Hot::With => {
                let left = self.hot.iter().find(|(_, other)| *other == hot).map_or(0.0, |(area, _)| area.x + 12.0);
                if let Some(finder) = &mut self.finder {
                    (finder.second, finder.has_keys) = (hot == Hot::With, true);
                    let field = finder.with.as_mut().filter(|_| finder.second).unwrap_or(&mut finder.what);
                    field.click(&mut self.text, PLAIN, left, x);
                }
            }
            Hot::Bar => {}
        }
        self.give_keys(win);
    }

    // Where the paper is.

    /// The empty paper above the text, and below it.
    fn above(&self) -> f32 {
        36.0 * self.zoom
    }

    fn most(&self, scale: f32) -> f32 {
        let tall = self.page.map_or(0, Page::tall) as f32 / scale;
        (tall + self.above() * 2.0 - self.desk.h).max(0.0)
    }

    fn wheel(&mut self, win: Win, turns: f32) {
        if kit::window::key_down(VK_CONTROL) {
            return self.zoom_by(turns.signum() as i32);
        }
        self.scroll.wheel(-turns * 96.0, self.most(win.scale()));
    }

    fn bar(&self) -> Option<Rect> {
        let whole = self.page.map_or(0, Page::tall) as f32 / kit::scale::now() + self.above() * 2.0;
        let most = whole - self.desk.h;
        if most <= 0.5 || self.desk.h <= 0.0 {
            return None;
        }
        let long = (self.desk.h * self.desk.h / whole).max(34.0);
        let far = (self.scroll.x() / most).clamp(0.0, 1.0);
        Some(Rect::new(self.desk.right() + LANE - 10.0, self.desk.y + 4.0 + (self.desk.h - 8.0 - long) * far, 5.0, long))
    }

    fn drag(&mut self, y: f32) {
        let (Some(grip), Some(bar)) = (self.grabbed, self.bar()) else { return };
        let part = (y - grip - self.desk.y - 4.0) / (self.desk.h - 8.0 - bar.h).max(1.0);
        self.scroll.go(part.clamp(0.0, 1.0) * self.most(kit::scale::now()));
        self.scroll.arrive();
    }

    /// How wide the paper is and how large its letters are, so that a whole row can always be seen.
    fn measure(&mut self, desk: Rect) {
        const PER_TWIP: f32 = 96.0 / INCH as f32;
        const LEAST: f32 = 20.0;
        self.desk = desk;
        let Sheet { w, left, right, .. } = self.sheet;
        let row = (w - left - right).max(INCH) as f32 * PER_TWIP;
        self.zoom = self.taste.zoom.min((desk.w - LEAST * 2.0) / row).max(0.1);
        let wide = (w as f32 * PER_TWIP * self.zoom).min(desk.w);
        self.paper = Rect::new((desk.x + (desk.w - wide) / 2.0).round(), desk.y, wide.round(), desk.h);
    }

    /// Puts the paper and the text on it where they belong by now.
    fn lay(&mut self, win: Win) {
        const PER_TWIP: f32 = 96.0 / INCH as f32;
        let Some(page) = self.page else { return };
        let scale = win.scale();
        let real = |long: f32| (long * scale).round() as i32;
        let paper = [real(self.paper.x), real(self.paper.y), real(self.paper.w), real(self.paper.h)];
        let Sheet { w, left, right, .. } = self.sheet;
        let row = (w - left - right).max(INCH) as f32 * PER_TWIP * self.zoom;
        // What the paper lacks in width is taken from both sides alike.
        let border = (self.paper.w - row) * if left + right > 0 { left as f32 / (left + right) as f32 } else { 0.5 };
        let (y, above, tall) = (self.scroll.x(), self.above(), page.tall() as f32 / scale);
        let top = (above - y).max(0.0);
        let is_long = tall + above * 2.0 > self.desk.h;
        let end = if is_long { (above + tall - y).min(self.desk.h) } else { self.desk.h };
        let text = [real(border - LEAN), real(top), real(row + LEAN * 2.0), real((end - top).max(20.0))];
        if self.laid.is_none_or(|(_, before)| before[2] != text[2]) {
            page.zoom(self.zoom * scale / page.own_scale());
        }
        if self.laid != Some((paper, text)) {
            page.place(paper, text);
            self.laid = Some((paper, text));
        }
        let at = real((y - above).max(0.0));
        if at != self.set {
            page.scroll(at);
            self.set = page.scrolled();
        }
    }
}

/// Paper, and how wide and high it is upright.
const PAPERS: [(&str, i32, i32); 4] = [("A4", 11906, 16838), ("Letter", 12240, 15840), ("A5", 8391, 11906), ("Legal", 12240, 20160)];
/// What stays empty at the sides, and above and below.
const BORDERS: [(&str, i32, i32); 3] = [("Narrow border", INCH / 2, INCH / 2), ("Usual border", INCH, INCH), ("Wide border", INCH * 2, INCH)];

fn alone(piece: Piece) -> Block {
    Block::Line(Line { pieces: vec![piece], form: Form::default(), bare: None })
}

/// Windows' editor leaves out how large the paper is.
fn with_sheet(rich: Vec<u8>, sheet: &Sheet) -> Vec<u8> {
    const BEFORE: &[u8] = b"\\viewkind";
    let Some(at) = rich.windows(BEFORE.len()).position(|bytes| bytes == BEFORE) else { return rich };
    let Sheet { w, h, left, right, top, bottom } = sheet;
    let lies = if w > h { "\\landscape" } else { "" };
    let told = format!("\\paperw{w}\\paperh{h}\\margl{left}\\margr{right}\\margt{top}\\margb{bottom}{lies}");
    [&rich[..at], told.as_bytes(), &rich[at..]].concat()
}

impl kit::View for Write {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => self.start(win),
            Event::User(page::CHANGED, ..) => self.changed(win),
            Event::User(page::SELECTED, ..) => self.look(win),
            Event::User(page::HEIGHT, ..) => {}
            Event::User(page::KEY, key, _) => self.key(win, VIRTUAL_KEY(key as u16)),
            Event::User(page::WHEEL, turn, _) => self.wheel(win, turn as isize as f32 / 120.0),
            Event::User(page::MENU, _, at) => self.text_menu(win, at),
            Event::User(page::LINK, from, to) => self.go(from as i32, to as i32),
            Event::User(WM_ENDSESSION, ..) => return self.keep(),
            Event::User(..) => return,
            Event::Timer(COUNT) => {
                win.stop_timer(COUNT);
                self.count();
            }
            Event::Timer(KEEP) => return self.keep(),
            Event::Active(on) => {
                if on {
                    self.give_keys(win);
                } else {
                    self.keep();
                }
            }
            Event::Move(_, y) if self.grabbed.is_some() => self.drag(y),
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
            Event::Wheel(turns) => self.wheel(win, turns),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(letter) => self.letter(letter),
            Event::Dropped(handle) => self.take(win, kit::menu::dropped(handle)),
            Event::Resized => {
                if !win.maximised() && !win.minimised() {
                    self.taste.size = win.outer_size();
                }
            }
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => self.close(win),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        let most = self.most(win.scale());
        let is_moving = self.scroll.step(dt, most);
        self.draw(c);
        self.lay(win);
        is_moving
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn over_text(&self) -> bool {
        matches!(self.over, Some(Hot::What | Hot::With))
    }

    fn least(&self) -> (i32, i32) {
        (660, 420)
    }
}

impl Write {
    /// Follows a link, if it leads to a page or a mail.
    fn go(&mut self, from: i32, to: i32) {
        let Some(link) = self.page.and_then(|page| page.link(from, to)) else { return };
        if is_harmless(&link) {
            unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(link), None, None, SW_SHOWNORMAL) };
        } else {
            self.say(format!("Write only follows links to web pages, and not to {link}"));
        }
    }

    /// Files that were dropped here: pictures come into the text, everything else is opened.
    fn take(&mut self, win: Win, files: Vec<PathBuf>) {
        for path in files {
            if clip::is_picture(&path) {
                self.take_picture(&path);
            } else {
                self.show(win, &path);
            }
        }
    }

    fn draw(&mut self, c: &mut Canvas) {
        let (w, h) = (c.w as f32, c.h as f32);
        c.clear(theme::page());
        self.hot.clear();
        let mut top = HEADER + TOOLS;
        if self.finder.is_some() {
            top += FINDER;
        }
        self.measure(Rect::new(0.0, top, w - LANE, h - top - FOOTER));
        c.shadow(Rect::new(self.paper.x, top + 6.0, self.paper.w, self.desk.h), 2.0, 10.0, theme::shadow(40));
        c.fill(self.paper, 0.0, theme::WHITE);
        if let Some(bar) = self.bar() {
            let is_held = self.grabbed.is_some() || self.over == Some(Hot::Bar);
            c.fill(bar, 2.5, theme::shade(if is_held { 90 } else { 45 }));
            self.hot.push((Rect::new(self.desk.right(), self.desk.y, LANE, self.desk.h), Hot::Bar));
        }
        let head = Rect::new(0.0, 0.0, w, top);
        c.fill(head, 0.0, theme::sheet());
        c.fill(Rect::new(0.0, top - 1.0, w, 1.0), 0.0, theme::line());
        self.header(c, w);
        self.draw_tools(c, w);
        self.draw_finder(c, w);
        self.footer(c, w, h);
    }

    pub fn icon_button(&mut self, c: &mut Canvas, x: f32, y: f32, glyph: &str, size: f32, hot: Hot, is_free: bool) {
        let area = Rect::around(x, y, 30.0, 30.0);
        if self.over == Some(hot) && is_free {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, if is_free { theme::ink() } else { theme::faint() });
        self.hot.push((area, hot));
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        self.icon_button(c, 28.0, y, "\u{E700}", 14.0, Hot::Menu, true);
        self.icon_button(c, 66.0, y, "\u{E7A7}", 13.0, Hot::Undo, self.can.0);
        self.icon_button(c, 98.0, y, "\u{E7A6}", 13.0, Hot::Redo, self.can.1);
        self.icon_button(c, w - 96.0, y, "\u{E921}", 10.5, Hot::Minimise, true);
        self.icon_button(c, w - 62.0, y, if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, true);
        self.icon_button(c, w - 28.0, y, "\u{E8BB}", 10.5, Hot::Close, true);
        let name = self.text.fit(&self.name(), TITLE, w - 280.0);
        let wide = self.text.draw(c, &name, TITLE, (w / 2.0, y - 0.5), Align::Centre, theme::ink());
        if self.is_dirty {
            c.fill(Rect::around(w / 2.0 + wide / 2.0 + 11.0, y, 6.0, 6.0), 3.0, theme::accent());
        }
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        c.fill(Rect::new(0.0, h - FOOTER, w, FOOTER), 0.0, theme::sheet());
        c.fill(Rect::new(0.0, h - FOOTER, w, 1.0), 0.0, theme::line());
        let y = h - FOOTER / 2.0;
        let zoom = format!("{:.0}%", self.zoom * 100.0);
        let area = Rect::new(w - EDGE - 48.0, y - 10.5, 56.0, 21.0);
        if self.over == Some(Hot::Zoom) {
            c.fill(area, 7.0, theme::hover());
        }
        self.text.draw(c, &zoom, SMALL, (area.centre().0, y - 0.5), Align::Centre, theme::muted());
        self.hot.push((area, Hot::Zoom));
        let sheets = self.counted.and_then(|(_, sheets)| sheets).map(|sheets| plural(sheets, "page")).unwrap_or_default();
        let wide = self.text.draw(c, &sheets, SMALL, (area.x - 12.0, y - 0.5), Align::Right, theme::muted());
        let room = area.x - wide - 40.0 - EDGE;
        let (words, colour) = match (&self.said, self.over.and_then(tools::about)) {
            (Some((said, _)), _) => (said.clone(), theme::accent()),
            (_, Some(about)) => (about.into(), theme::muted()),
            _ => (self.counted.map(|(words, _)| plural(words, "word")).unwrap_or_default(), theme::muted()),
        };
        self.text.draw_fit(c, &words, SMALL, (EDGE, y - 0.5), room, colour);
    }

    fn draw_finder(&mut self, c: &mut Canvas, w: f32) {
        let Some(finder) = self.finder.take() else { return };
        let y = HEADER + TOOLS + FINDER / 2.0 - 1.0;
        let mut x = w - 28.0;
        self.icon_button(c, x, y, "\u{E8BB}", 9.5, Hot::Leave, true);
        let mut buttons: Vec<(&str, Hot)> = Vec::new();
        if finder.with.is_some() {
            buttons.extend([("All", Hot::All), ("Replace", Hot::One)]);
        }
        x -= 20.0;
        for (label, hot) in buttons {
            let wide = self.text.width(label, BUTTON) + 22.0;
            let area = Rect::new(x - wide, y - 15.0, wide, 30.0);
            c.fill(area, 9.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
            self.text.draw(c, label, BUTTON, (area.centre().0, y - 0.5), Align::Centre, theme::ink());
            self.hot.push((area, hot));
            x = area.x - 6.0;
        }
        x -= 14.0;
        for (glyph, hot) in [("\u{E70D}", Hot::Next), ("\u{E70E}", Hot::Previous)] {
            self.icon_button(c, x, y, glyph, 11.0, hot, true);
            x -= 32.0;
        }
        let area = Rect::around(x, y, 30.0, 30.0);
        if finder.exact || self.over == Some(Hot::Exact) {
            c.fill(area, 9.0, if finder.exact { theme::tint(0.18) } else { theme::hover() });
        }
        self.text.draw(c, "Aa", BUTTON, (x, y - 0.5), Align::Centre, if finder.exact { theme::accent() } else { theme::muted() });
        self.hot.push((area, Hot::Exact));
        let room = area.x - 8.0 - 14.0;
        let wide = if finder.with.is_some() { (room - 8.0) / 2.0 } else { room };
        let note = if finder.has_missed { "None" } else { "" };
        self.field(c, Rect::new(14.0, y - 15.0, wide, 30.0), &finder.what, "Find", note, finder.has_keys && !finder.second, Hot::What);
        if let Some(with) = &finder.with {
            self.field(c, Rect::new(22.0 + wide, y - 15.0, wide, 30.0), with, "Replace with", "", finder.has_keys && finder.second, Hot::With);
        }
        self.finder = Some(finder);
    }

    #[allow(clippy::too_many_arguments)]
    fn field(&mut self, c: &mut Canvas, area: Rect, input: &Input, hint: &str, note: &str, on: bool, hot: Hot) {
        c.fill(area, 9.0, theme::side());
        if on {
            c.stroke(area, 9.0, 1.5, theme::accent());
        }
        let wide = self.text.draw(c, note, SMALL, (area.right() - 10.0, area.centre().1 - 0.5), Align::Right, theme::muted());
        let inner = Rect::new(area.x + 12.0, area.y, area.w - 28.0 - wide, area.h);
        if on {
            input.draw(c, &mut self.text, PLAIN, inner, theme::ink());
        } else {
            self.text.draw_fit(c, input.text(), PLAIN, (inner.x, inner.centre().1 - 0.5), inner.w, theme::ink());
        }
        if input.is_empty() {
            self.text.draw(c, hint, PLAIN, (inner.x + 3.0, inner.centre().1 - 0.5), Align::Left, theme::faint());
        }
        self.hot.push((area, hot));
    }
}

/// The window without its paper, which only Windows can draw: `kwrite --shot plain|find W H SCALE OUT`
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = Write::new(Taste::parse(""));
    view.path = Some("Letter to the landlord.docx".into());
    view.now = Now { font: Some("Calibri".into()), size: Some(11.0), bold: true, side: Some(Side::Left), is_dotted: true, ink: Some(0xC0392B), back: Some(0xFFF59D), ..Now::default() };
    (view.can, view.is_dirty, view.counted) = ((true, false), true, Some((1284, Some(3))));
    if kind == "find" {
        view.finder = Some(Finder { what: Input::new("rent", 0), with: Some(Input::default()), second: false, exact: true, has_keys: true, has_missed: false });
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    kit::scale::at(scale, || view.draw(&mut canvas));
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_first_words() {
        assert_eq!(name_from("\n  Dear Sir: or Madam?\nmore"), "Dear Sir or Madam");
        assert_eq!(name_from(""), "Untitled");
        assert_eq!(name_from(&"word ".repeat(30)), "word word word word word word word word word");
    }

    #[test]
    fn only_harmless_links_are_followed() {
        assert!(["https://a.b", "HTTP://a", "mailto:a@b.c"].iter().all(|link| is_harmless(link)));
        assert!(["file:///C:/x.exe", r"C:\x.exe", r"\\server\x", "ms-settings:", "calc", "javascript:x"].iter().all(|link| !is_harmless(link)));
        assert_eq!(["a.com", "me@a.com", "http://b"].map(whole_address), ["https://a.com", "mailto:me@a.com", "http://b"]);
    }

    #[test]
    fn rich_text_says_how_large_its_paper_is() {
        let rich = with_sheet(br"{\rtf1\ansi{\fonttbl}\viewkind4\uc1 x}".to_vec(), &Sheet { w: 16838, h: 11906, ..Sheet::default() });
        let sheet = crate::rtf::read(&rich).sheet;
        assert_eq!((sheet.w, sheet.h, sheet.left), (16838, 11906, INCH));
        assert_eq!(with_sheet(b"none".to_vec(), &Sheet::default()), b"none");
    }

    #[test]
    fn a_whole_row_can_always_be_seen() {
        let mut write = Write::new(Taste::parse("900 700 2"));
        write.sheet = Sheet::default();
        write.measure(Rect::new(0.0, 100.0, 2000.0, 600.0));
        assert_eq!((write.zoom, write.paper.w.round()), (2.0, 1587.0));
        write.measure(Rect::new(0.0, 100.0, 640.0, 600.0));
        assert!(write.zoom < 1.0 && write.paper.w == 640.0);
    }

    #[test]
    fn what_is_lost_is_said_in_words() {
        assert_eq!([listed(&["a"]), listed(&["a", "b"]), listed(&["a", "b", "c"])], ["a", "a and b", "a, b and c"]);
    }
}
