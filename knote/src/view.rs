//! The window: its header and footer, and what the keyboard and the mouse do to the text.

use crate::document::{find_in, Document, End, Kind, Pos};
use crate::file::{self, Code, Draft, CODES};
use crate::native;
use crate::page::{Page, Shown};
use crate::stick::{self, Stick, COLOURS};
use kit::menu::{self, Entry};
use kit::popup::{self, Item, Mark};
use kit::{rgb, theme, Align, Button, Canvas, Event, Hit, Input, Rect, Spring, Sprite, Style, Text, Win};
use std::ffi::OsStr;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};
use windows::core::*;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 1;
/// The moment to keep what is not saved.
const KEEP: usize = 1;

const HEADER: f32 = 52.0;
const FOOTER: f32 = 32.0;
const EDGE: f32 = 34.0;
/// The strip, the lower end and the sides of a sticky note.
const STRIP: f32 = 34.0;
const FOOT: f32 = 12.0;
const SIDE: f32 = 16.0;
const TITLE: Style = Style::ui(14.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const BUTTON: Style = Style::ui(12.5, 600);
const BIGGEST: u64 = 512 << 20;
/// A name on a window that says which file it shows.
const SHOWS: PCWSTR = w!("ksuite note");

/// What is remembered from one time to the next.
pub struct Taste {
    pub size: (i32, i32),
    wrap: bool,
    letters: f32,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("note.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let words: Vec<&str> = text.split_whitespace().collect();
        let number = |at: usize, usual: f32| words.get(at).and_then(|word| word.parse().ok()).unwrap_or(usual);
        Self {
            size: (number(0, 780.0).max(360.0) as i32, number(1, 580.0).max(260.0) as i32),
            letters: number(2, 15.0).clamp(9.0, 40.0),
            wrap: words.get(3) != Some(&"long"),
        }
    }

    fn save(&self) {
        let lines = if self.wrap { "broken" } else { "long" };
        let _ = std::fs::write(Self::file(), format!("{} {} {} {lines}", self.size.0, self.size.1, self.letters));
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Menu,
    /// Another sticky note, and what can be done with this one.
    Add,
    Paint,
    Minimise,
    Maximise,
    Close,
    Form,
    Bar,
    What,
    With,
    Exact,
    Previous,
    Next,
    Leave,
    One,
    All,
    Save,
    Discard,
    Stay,
}

#[derive(Clone, Copy, PartialEq)]
enum Question {
    Close,
    /// Another program has written the file since it was opened.
    Overwrite,
}

#[derive(Clone, Copy, PartialEq)]
enum By {
    Letter,
    Word,
    Line,
}

/// The bar for finding, replacing and going to a line.
struct Finder {
    what: Input,
    with: Option<Input>,
    /// The keyboard writes into the second field.
    second: bool,
    line: bool,
    exact: bool,
    found: Vec<Pos>,
    /// What `found` belongs to.
    of: Option<(String, bool, u32)>,
    open: Spring,
}

pub struct Note {
    document: Document,
    page: Page,
    taste: Taste,
    /// It is a sticky note, which saves itself.
    stick: Option<Stick>,
    fixed: bool,
    path: Option<PathBuf>,
    code: Code,
    /// When the file was last written, as far as this window knows.
    stamp: Option<SystemTime>,
    draft: Draft,
    caret: Pos,
    anchor: Pos,
    /// Where the caret wants to be when it goes up and down.
    want: Option<f32>,
    selecting: Option<(By, Pos, Pos)>,
    mouse: (f32, f32),
    double: Option<Instant>,
    grabbed: Option<f32>,
    finder: Option<Finder>,
    question: Option<(Question, Spring)>,
    problem: Option<String>,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    active: bool,
    maximised: bool,
    /// The caret as it was drawn last, and what it still has to glide.
    drawn: Option<(Pos, f32, f32)>,
    glide: (Spring, Spring),
    words: Option<(u32, usize)>,
}

/// Notes are easier to read in normal letters; everything else is lined up with spaces.
fn is_prose(path: Option<&Path>) -> bool {
    let ending = path.map(|path| path.extension().unwrap_or_default().to_ascii_lowercase());
    ending.is_none_or(|ending| ["txt", "md", ""].iter().any(|prose| ending == *prose))
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

fn mark_of(path: &Path) -> usize {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    hasher.finish() as usize | 1
}

/// Brings a window to the front that shows this file already.
pub fn go_to_open(path: &Path) -> bool {
    let (mark, mut last) = (mark_of(path), None);
    while let Ok(window) = unsafe { FindWindowExW(None, last, w!("ksuite"), None) } {
        if unsafe { GetPropW(window, SHOWS) }.0 as usize == mark {
            kit::window::switch_to(window);
            return true;
        }
        last = Some(window);
    }
    false
}

/// Starts this program once more.
pub fn another(arguments: &[&OsStr]) {
    if let Some(notepad) = kit::sibling("knote.exe") {
        let _ = std::process::Command::new(notepad).args(arguments).spawn();
    }
}

fn plural(count: usize, one: &str) -> String {
    let digits = count.to_string();
    let grouped: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|part| std::str::from_utf8(part).unwrap_or_default()).collect();
    format!("{} {one}{}", grouped.join(","), if count == 1 { "" } else { "s" })
}

fn why(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Windows does not allow it".into(),
        std::io::ErrorKind::NotFound => "that place does not exist".into(),
        std::io::ErrorKind::StorageFull => "the disk is full".into(),
        _ => error.to_string(),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The end of the word that starts at or after `at`, or with `back` its start.
fn word_end(text: &str, at: usize, back: bool) -> usize {
    let kind = |c: char| if c.is_whitespace() { 0 } else { 1 + is_word(c) as u8 };
    if back {
        let before = text[..at].trim_end();
        let Some(last) = before.chars().next_back() else { return 0 };
        return before.trim_end_matches(|c| kind(c) == kind(last)).len();
    }
    let rest = &text[at..];
    let Some(first) = rest.chars().next() else { return at };
    let after = rest.trim_start_matches(|c| kind(c) == kind(first) && kind(c) != 0);
    text.len() - after.trim_start().len()
}

/// The word around a place, or the space between two.
fn word_around(text: &str, at: usize) -> (usize, usize) {
    let kind = |c: char| if c.is_whitespace() { 0 } else { 1 + is_word(c) as u8 };
    let Some(here) = text[at..].chars().next().or(text[..at].chars().next_back()) else { return (at, at) };
    let same = |c: char| kind(c) == kind(here);
    (text[..at].trim_end_matches(same).len(), text.len() - text[at..].trim_start_matches(same).len())
}

impl Note {
    pub fn new(taste: Taste) -> Self {
        let mut note = Self {
            document: Document::new(""),
            page: Page::new(PLAIN, taste.letters, taste.wrap),
            taste,
            stick: None,
            fixed: false,
            path: None,
            code: Code::Utf8,
            stamp: None,
            draft: Draft::new(),
            caret: Pos::default(),
            anchor: Pos::default(),
            want: None,
            selecting: None,
            mouse: (0.0, 0.0),
            double: None,
            grabbed: None,
            finder: None,
            question: None,
            problem: None,
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            active: true,
            maximised: false,
            drawn: None,
            glide: Default::default(),
            words: None,
        };
        note.page.style = note.style();
        note
    }

    /// The window of a sticky note.
    pub fn stuck(stick: Stick) -> Self {
        // It is not told by Notepad how its lines break or how large its letters are.
        let mut note = Self::new(Taste { wrap: true, ..Taste::parse("") });
        note.document = Document::new(&stick.text());
        note.caret = note.document.last();
        note.anchor = note.caret;
        note.stick = Some(stick);
        note
    }

    /// Where the text begins and ends, and how far it is from the sides.
    fn frame_of_text(&self) -> (f32, f32, f32) {
        if self.stick.is_some() { (STRIP + 8.0, FOOT, SIDE) } else { (HEADER, FOOTER, EDGE) }
    }

    /// Down to here it is moved with the mouse.
    fn head(&self) -> f32 {
        if self.stick.is_some() { STRIP } else { HEADER }
    }

    fn style(&self) -> Style {
        if self.fixed { Style::lines(kit::text::fixed_font(), self.taste.letters) } else { Style::lines("Segoe UI Variable Text", self.taste.letters) }
    }

    /// Shows a file. One that does not exist yet is made when it is saved.
    pub fn open(&mut self, path: &Path) {
        match std::fs::metadata(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return self.problem = Some(format!("Cannot open {}: {}", name_of(path), why(&error))),
            Ok(about) if about.is_dir() => return self.problem = Some(format!("{} is a folder", name_of(path))),
            Ok(about) if about.len() > BIGGEST => return self.problem = Some(format!("{} is too big for Notepad", name_of(path))),
            Ok(_) => match std::fs::read(path) {
                Ok(bytes) => {
                    let (text, code) = file::decode(&bytes);
                    (self.document, self.code) = (Document::new(&text), code);
                }
                Err(error) => return self.problem = Some(format!("Cannot open {}: {}", name_of(path), why(&error))),
            },
        }
        self.stamp = file::changed(path);
        self.path = Some(path.into());
        self.fixed = !is_prose(Some(path));
        (self.caret, self.anchor, self.problem) = (Pos::default(), Pos::default(), None);
    }

    /// Goes on with text that was never saved.
    pub fn restore(&mut self, draft: &Path) -> bool {
        let Some((draft, kept)) = Draft::adopt(draft) else { return false };
        self.draft = draft;
        self.document = Document::new(&kept.text);
        self.document.unsaved();
        self.stamp = kept.path.as_deref().and_then(file::changed);
        self.fixed = !is_prose(kept.path.as_deref());
        (self.path, self.code) = (kept.path, kept.code);
        self.caret = self.document.last();
        self.anchor = self.caret;
        true
    }

    /// Text that would be lost.
    fn is_dirty(&self) -> bool {
        !self.document.is_saved() && !(self.path.is_none() && self.document.is_empty())
    }

    fn name(&self) -> String {
        self.path.as_deref().map_or("Untitled".into(), name_of)
    }

    fn announce(&self, win: Win) {
        if self.stick.is_some() {
            return;
        }
        win.title(&format!("{} - Notepad", self.name()));
        let mark = self.path.as_deref().map_or(0, mark_of);
        let _ = unsafe { SetPropW(win.hwnd, SHOWS, Some(HANDLE(mark as *mut _))) };
    }

    fn selection(&self) -> (Pos, Pos) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }

    fn chosen(&self) -> String {
        let (from, to) = self.selection();
        self.document.slice(from, to)
    }

    fn go(&mut self, to: Pos, extend: bool) {
        self.caret = to;
        if !extend {
            self.anchor = to;
        }
        self.want = None;
        self.document.pause();
        self.page.reveal(&self.document, self.caret);
    }

    fn put(&mut self, win: Win, text: &str, kind: Kind) {
        let (from, to) = self.selection();
        if from == to && text.is_empty() {
            return;
        }
        let kind = if from != to && kind == Kind::Typing { Kind::Other } else { kind };
        let end = self.document.replace(from, to, text, kind, (self.caret, self.anchor));
        self.changed(win, (end, end));
    }

    fn changed(&mut self, win: Win, (caret, anchor): (Pos, Pos)) {
        (self.caret, self.anchor, self.want) = (self.document.valid(caret), self.document.valid(anchor), None);
        // What was chosen with the mouse so far may be gone.
        (self.problem, self.selecting) = (None, None);
        self.page.reveal(&self.document, self.caret);
        win.timer(KEEP, if self.stick.is_some() { 400 } else { 1500 } + (self.document.lines.len() / 100) as u32, 500);
    }

    fn undo(&mut self, win: Win, again: bool) {
        let step = if again { self.document.redo() } else { self.document.undo() };
        if let Some(selection) = step {
            self.changed(win, selection);
        }
    }

    fn keep(&mut self) {
        if let Some(stick) = &self.stick {
            if !self.document.is_saved() {
                match stick.keep_text(&self.document.text()) {
                    Ok(()) => self.document.saved(),
                    Err(error) => self.problem = Some(format!("Not saved: {}", why(&error))),
                }
            }
        } else if !self.is_dirty() {
            self.draft.drop();
        } else if self.draft.keep(&self.document, self.path.as_deref(), self.code).is_err() {
            self.problem = Some("The disk is full: this text is not safe until it is saved".into());
        }
    }

    /// The next letter, word or line end from the caret.
    fn beside(&mut self, from: Pos, forward: bool, word: bool) -> Pos {
        let text = &self.document.lines[from.line].text;
        if forward && from.at == text.len() {
            return if from.line + 1 < self.document.lines.len() { Pos::new(from.line + 1, 0) } else { from };
        }
        if !forward && from.at == 0 {
            return from.line.checked_sub(1).map_or(from, |line| Pos::new(line, self.document.lines[line].text.len()));
        }
        if word {
            return Pos::new(from.line, word_end(text, from.at, !forward));
        }
        // Only whole letters, however many parts they have.
        let before = Pos::new(from.line, from.at - !forward as usize);
        let row = self.page.row_of(&self.document, before);
        let span = self.page.span(&self.document, from.line, row);
        let cuts = self.page.cuts(&self.document, from.line, span);
        let next = if forward {
            cuts.iter().map(|cut| span.0 + cut.0).find(|at| *at > from.at)
        } else {
            cuts.iter().rev().map(|cut| span.0 + cut.0).find(|at| *at < from.at)
        };
        Pos::new(from.line, next.unwrap_or(if forward { span.1 } else { span.0 }))
    }

    fn rows_away(&mut self, rows: usize, down: bool, extend: bool) {
        let (mut line, mut row) = (self.caret.line, self.page.row_of(&self.document, self.caret));
        let span = self.page.span(&self.document, line, row);
        let want = match self.want {
            Some(want) => want,
            None => self.page.x(&self.document, line, span, self.caret.at),
        };
        let mut went = false;
        for _ in 0..rows {
            let Some(next) = self.page.next_row(&self.document, line, row, down) else { break };
            ((line, row), went) = (next, true);
        }
        let to = if went {
            let span = self.page.span(&self.document, line, row);
            self.page.nearest(&self.document, line, span, want)
        } else if down {
            self.document.last()
        } else {
            Pos::default()
        };
        self.go(to, extend);
        self.want = Some(want);
    }

    fn row_end(&mut self, end: bool) -> Pos {
        let line = self.caret.line;
        let row = self.page.row_of(&self.document, self.caret);
        let span = self.page.span(&self.document, line, row);
        let at = if end { self.page.nearest(&self.document, line, span, 1e6).at } else { span.0 };
        let there = Pos::new(line, at);
        // A second time goes to the end of the whole line.
        match there == self.caret {
            true if end => Pos::new(line, self.document.lines[line].text.len()),
            true => Pos::new(line, 0),
            false => there,
        }
    }

    fn erase(&mut self, win: Win, forward: bool, word: bool) {
        if self.caret == self.anchor {
            self.anchor = self.beside(self.caret, forward, word);
            if self.anchor == self.caret {
                return;
            }
            let (from, to) = self.selection();
            let end = self.document.replace(from, to, "", Kind::Erasing, (self.caret, self.caret));
            return self.changed(win, (end, end));
        }
        self.put(win, "", Kind::Other);
    }

    /// Moves the chosen lines in or out by one tab.
    fn indent(&mut self, win: Win, out: bool) {
        let (from, to) = self.selection();
        let last = if to.at == 0 && to.line > from.line { to.line - 1 } else { to.line };
        let start = Pos::new(from.line, 0);
        let end = Pos::new(last, self.document.lines[last].text.len());
        let mut text = String::new();
        for line in &self.document.lines[from.line..=last] {
            let spaces = line.text.len() - line.text.trim_start_matches(' ').len();
            match (out, line.text.strip_prefix('\t')) {
                (true, Some(rest)) => text += rest,
                (true, None) => text += &line.text[spaces.min(4)..],
                (false, _) if line.text.is_empty() => {}
                (false, _) => text = text + "\t" + &line.text,
            }
            text += if line.id == self.document.lines[last].id { "" } else { line.end.text() };
        }
        if text == self.document.slice(start, end) {
            return;
        }
        let end = self.document.replace(start, end, &text, Kind::Other, (self.caret, self.anchor));
        self.changed(win, (end, start));
    }

    fn copy(&mut self, win: Win, cut: bool) {
        if self.caret == self.anchor {
            return;
        }
        // Other programs expect Windows' line endings.
        let text = self.chosen().replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n");
        kit::input::copy(&text);
        if cut {
            self.put(win, "", Kind::Other);
        }
    }

    fn paste(&mut self, win: Win) {
        if let Some(text) = kit::input::paste() {
            let text = self.document.native(&text);
            self.put(win, &text, Kind::Other);
        }
    }

    fn all(&mut self) {
        (self.anchor, self.caret, self.want) = (Pos::default(), self.document.last(), None);
        self.document.pause();
    }

    /// Returns false if it was not saved after all.
    fn save(&mut self, win: Win, elsewhere: bool) -> bool {
        let path = match self.path.clone().filter(|_| !elsewhere) {
            Some(path) => path,
            None => match native::choose_place(win, self.path.as_deref(), &self.suggestion()) {
                Some(path) => path,
                None => return false,
            },
        };
        let known = self.path.as_ref() == Some(&path);
        if known && file::changed(&path).is_some_and(|now| Some(now) != self.stamp) && self.question.is_none() {
            self.question = Some((Question::Overwrite, Spring { x: 0.0, v: 0.0, to: 1.0 }));
            return false;
        }
        self.write(win, &path)
    }

    /// A name from the first words of the text.
    fn suggestion(&self) -> String {
        if let Some(path) = &self.path {
            return name_of(path);
        }
        let first = self.document.lines.iter().take(50).map(|line| line.text.trim()).find(|text| !text.is_empty()).unwrap_or_default();
        let clean: String = first.chars().take(48).filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c)).collect();
        let whole = if first.chars().count() > 48 { clean.rsplit_once(' ').map_or(clean.as_str(), |(start, _)| start) } else { &clean };
        let name = whole.trim().trim_end_matches('.');
        format!("{}.txt", if name.is_empty() { "Untitled" } else { name })
    }

    fn write(&mut self, win: Win, path: &Path) -> bool {
        use std::io::Write;
        let text = self.document.text();
        let bytes = file::encode(&text, self.code).unwrap_or_else(|| {
            self.problem = Some("Saved as UTF-8, because ANSI does not have all of these letters".into());
            self.code = Code::Utf8;
            text.into_bytes()
        });
        // Opened and not made anew, which hidden files do not allow.
        let written = std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(path).and_then(|mut file| {
            file.write_all(&bytes)?;
            file.set_len(bytes.len() as u64)
        });
        if let Err(error) = written {
            self.problem = Some(format!("Not saved: {}", why(&error)));
            return false;
        }
        self.stamp = file::changed(path);
        if self.path.as_deref() != Some(path) {
            self.path = Some(path.into());
            self.fixed = !is_prose(Some(path));
            self.announce(win);
        }
        self.document.saved();
        self.draft.drop();
        true
    }

    /// Follows a file that another program has written meanwhile.
    fn look_again(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let now = file::changed(&path);
        if now.is_none() || now == self.stamp {
            return;
        }
        if self.is_dirty() {
            self.problem = Some("Another program has changed this file".into());
            return;
        }
        let Ok(bytes) = std::fs::read(&path) else { return };
        let (text, code) = file::decode(&bytes);
        self.stamp = now;
        if text != self.document.text() {
            (self.document, self.code) = (Document::new(&text), code);
            (self.caret, self.anchor) = (self.document.valid(self.caret), self.document.valid(self.anchor));
        }
    }

    fn close(&mut self, win: Win) {
        if self.stick.is_some() {
            return self.put_away(win);
        }
        if self.is_dirty() {
            self.question = Some((Question::Close, Spring { x: 0.0, v: 0.0, to: 1.0 }));
            return;
        }
        self.draft.drop();
        self.taste.save();
        kit::window::quit();
    }

    /// Takes a sticky note off the desktop. One without a word is gone.
    fn put_away(&mut self, win: Win) {
        self.keep();
        self.keep_place(win);
        let Some(stick) = &mut self.stick else { return };
        if self.document.is_empty() {
            stick.remove(false);
        } else {
            stick.is_open = false;
            stick.keep_look();
        }
        stick::leave(win);
    }

    fn keep_place(&mut self, win: Win) {
        let Some(stick) = &mut self.stick else { return };
        let place = stick::place_of(win).or(stick.place);
        if place != stick.place {
            stick.place = place;
            stick.keep_look();
        }
    }

    /// Another sticky note of the same colour.
    fn beside_it(&self) {
        Stick::new(self.stick.as_ref().map_or(0, |stick| stick.colour)).open();
    }

    fn stick_menu(&mut self, win: Win) {
        const TOP: u32 = 20;
        const ALL: u32 = 21;
        const DELETE: u32 = 22;
        let Some(stick) = &self.stick else { return };
        let colours = COLOURS.iter().zip(1..).map(|((name, _, strip), id)| Item { picture: Some(dot(*strip)), ..Item::new(id, *name).mark(Mark::Dot, id as usize == stick.colour + 1) });
        let rest = [Item::line(), Item::new(TOP, "Always in front").glyph("\u{E718}").mark(Mark::Tick, stick.is_on_top), Item::new(ALL, "All notes").glyph("\u{E8FD}"), Item::line(), Item::new(DELETE, "Delete").glyph("\u{E74D}").keys("Ctrl+D")];
        let (w, _) = win.size();
        let picked = popup::show(win, win.screen(w - 60.0, STRIP), colours.chain(rest).collect());
        let Some(stick) = &mut self.stick else { return };
        match picked {
            Some(ALL) => return stick::open_list(),
            Some(DELETE) => return self.throw_away(win),
            Some(TOP) => {
                stick.is_on_top = !stick.is_on_top;
                stick::stay_on_top(win, stick.is_on_top);
            }
            Some(colour) => stick.colour = colour as usize - 1,
            None => return,
        }
        stick.keep_look();
    }

    fn throw_away(&mut self, win: Win) {
        self.keep();
        if self.document.is_empty() || crate::list::is_sure(win) {
            self.stick.iter().for_each(|stick| stick.remove(!self.document.is_empty()));
            stick::leave(win);
        }
    }

    fn answer(&mut self, win: Win, hot: Hot) {
        let Some((question, _)) = self.question else { return };
        match (question, hot) {
            (Question::Close, Hot::Save) => {
                if self.save(win, false) {
                    self.close(win);
                }
                self.question = None;
            }
            (Question::Close, Hot::Discard) => {
                self.draft.drop();
                self.taste.save();
                kit::window::quit();
            }
            (Question::Overwrite, Hot::Save) => {
                self.question = None;
                if let Some(path) = self.path.clone() {
                    self.write(win, &path);
                }
            }
            _ => self.question = None,
        }
    }

    fn find(&mut self, replace: bool, line: bool) {
        let chosen = self.chosen();
        let chosen = if line || chosen.is_empty() || chosen.contains(['\r', '\n']) { String::new() } else { chosen };
        let old = self.finder.take().filter(|old| !old.line && !line);
        let what = if chosen.is_empty() { old.as_ref().map_or(String::new(), |old| old.what.text().into()) } else { chosen };
        self.finder = Some(Finder {
            what: Input::new(&what, what.len()),
            with: replace.then(Input::default),
            second: false,
            line,
            exact: old.as_ref().is_some_and(|old| old.exact),
            found: Vec::new(),
            of: None,
            open: old.map_or(Spring { x: 0.0, v: 0.0, to: 1.0 }, |old| old.open),
        });
        self.search();
    }

    fn search(&mut self) {
        let Some(finder) = self.finder.as_mut().filter(|finder| !finder.line) else { return };
        let of = Some((finder.what.text().to_string(), finder.exact, self.document.version()));
        if finder.of != of {
            finder.found = self.document.find(finder.what.text(), finder.exact);
            finder.of = of;
        }
    }

    fn end_of(&self, at: Pos) -> Pos {
        let Some(finder) = &self.finder else { return at };
        let found = find_in(&self.document.lines[at.line].text[at.at..], finder.what.text(), finder.exact);
        Pos::new(at.line, at.at + found.map_or(0, |found| found.1))
    }

    /// Chooses the next place that was found; with `here`, the one the caret is on counts too.
    fn next(&mut self, back: bool, here: bool) {
        self.search();
        let Some(finder) = &self.finder else { return };
        if finder.line {
            let line = finder.what.text().trim().parse::<usize>().unwrap_or(1).clamp(1, self.document.lines.len());
            return self.go(Pos::new(line - 1, 0), false);
        }
        let (from, to) = self.selection();
        let found = &finder.found;
        let next = if back {
            found.iter().rev().find(|at| **at < from).or(found.last())
        } else {
            found.iter().find(|at| if here { **at >= from } else { **at >= to && (from != to || **at > from) }).or(found.first())
        };
        let Some(&at) = next else { return };
        self.anchor = at;
        self.caret = self.end_of(at);
        self.want = None;
        self.page.reveal(&self.document, self.caret);
        self.page.reveal(&self.document, self.anchor);
    }

    fn replace_one(&mut self, win: Win) {
        self.search();
        let (from, to) = self.selection();
        let Some(finder) = &self.finder else { return };
        let Some(with) = finder.with.as_ref().map(|with| with.text().to_string()) else { return };
        if from != to && finder.found.binary_search(&from).is_ok() && self.end_of(from) == to {
            self.document.pause();
            let end = self.document.replace(from, to, &with, Kind::Other, (self.caret, self.anchor));
            self.changed(win, (end, end));
        }
        self.next(false, true);
    }

    fn replace_all(&mut self, win: Win) {
        self.search();
        let Some(finder) = &self.finder else { return };
        let Some(with) = finder.with.as_ref().map(|with| with.text().to_string()) else { return };
        let (found, what, exact) = (finder.found.clone(), finder.what.text().to_string(), finder.exact);
        if found.is_empty() {
            return;
        }
        let long: Vec<usize> = found.iter().map(|at| find_in(&self.document.lines[at.line].text[at.at..], &what, exact).map_or(0, |f| f.1)).collect();
        let long = |at: Pos| found.binary_search(&at).map_or(0, |i| long[i]);
        self.document.replace_all(&found, long, &with, (self.caret, self.anchor));
        let caret = self.caret;
        self.changed(win, (caret, caret));
        self.problem = Some(format!("Replaced {}", plural(found.len(), "time")));
    }

    fn zoom(&mut self, by: f32) {
        self.taste.letters = if by == 0.0 { 15.0 } else { (self.taste.letters + by).clamp(9.0, 40.0) };
    }

    fn main_menu(&mut self, win: Win) {
        let entries: [Entry; 17] = [
            ("New window\tCtrl+N", false),
            ("Open…\tCtrl+O", false),
            ("Save\tCtrl+S", false),
            ("Save as…\tCtrl+Shift+S", false),
            ("", false),
            ("Find\tCtrl+F", false),
            ("Replace\tCtrl+H", false),
            ("Go to line\tCtrl+G", false),
            ("Time and date\tF5", false),
            ("", false),
            ("Break long lines\tAlt+Z", self.taste.wrap),
            ("Letters of equal width", self.fixed),
            ("Bigger\tCtrl +", false),
            ("Smaller\tCtrl -", false),
            ("", false),
            ("Print…\tCtrl+P", false),
            ("Close\tCtrl+W", false),
        ];
        match menu::menu(win, win.screen(14.0, HEADER - 4.0), &entries) {
            Some(0) => another(&["--new".as_ref()]),
            Some(1) => self.choose(win),
            Some(2) => _ = self.save(win, false),
            Some(3) => _ = self.save(win, true),
            Some(5) => self.find(false, false),
            Some(6) => self.find(true, false),
            Some(7) => self.find(false, true),
            Some(8) => self.date(win),
            Some(10) => self.taste.wrap = !self.taste.wrap,
            Some(11) => self.fixed = !self.fixed,
            Some(12) => self.zoom(1.0),
            Some(13) => self.zoom(-1.0),
            Some(15) => self.print(),
            Some(16) => self.close(win),
            _ => {}
        }
    }

    fn text_menu(&mut self, win: Win, x: f32, y: f32) {
        let entries: [Entry; 8] = [
            ("Undo\tCtrl+Z", false),
            ("Redo\tCtrl+Y", false),
            ("", false),
            ("Cut\tCtrl+X", false),
            ("Copy\tCtrl+C", false),
            ("Paste\tCtrl+V", false),
            ("", false),
            ("Choose all\tCtrl+A", false),
        ];
        match menu::menu(win, win.screen(x, y), &entries) {
            Some(0) => self.undo(win, false),
            Some(1) => self.undo(win, true),
            Some(3) => self.copy(win, true),
            Some(4) => self.copy(win, false),
            Some(5) => self.paste(win),
            Some(7) => self.all(),
            _ => {}
        }
    }

    /// How the file is written: its letters and its line endings.
    fn form_menu(&mut self, win: Win) {
        const ENDS: [(End, &str); 3] = [(End::CrLf, "Windows line ends"), (End::Lf, "Unix line ends"), (End::Cr, "Old Mac line ends")];
        let codes = CODES.iter().map(|(code, name)| (*name, *code == self.code));
        let ends = ENDS.iter().map(|(end, name)| (*name, *end == self.document.end));
        let entries: Vec<Entry> = codes.chain([("", false)]).chain(ends).collect();
        let (w, h) = win.size();
        let Some(picked) = menu::menu(win, win.screen(w - 200.0, h - FOOTER - 180.0), &entries) else { return };
        if let Some((code, _)) = CODES.get(picked) {
            if *code != self.code {
                self.code = *code;
                self.document.unsaved();
            }
        } else if let Some((end, _)) = picked.checked_sub(CODES.len() + 1).and_then(|at| ENDS.get(at)) {
            if *end != self.document.end {
                self.document.end_with(*end);
            }
        }
        self.keep();
    }

    fn choose(&mut self, win: Win) {
        native::choose_files(win, self.path.as_deref()).iter().for_each(|path| self.show(win, path));
    }

    /// Opens a file here if there is nothing to lose, and in a new window otherwise.
    fn show(&mut self, win: Win, path: &Path) {
        if go_to_open(path) {
            return;
        }
        if self.stick.is_some() || self.path.is_some() || !self.document.is_empty() {
            return another(&[path.as_os_str()]);
        }
        self.open(path);
        self.announce(win);
    }

    fn date(&mut self, win: Win) {
        let now = unsafe { GetLocalTime() };
        self.put(win, &format!("{:02}:{:02} {:04}-{:02}-{:02}", now.wHour, now.wMinute, now.wYear, now.wMonth, now.wDay), Kind::Other);
    }

    fn print(&mut self) {
        let font = if self.fixed { kit::text::fixed_font() } else { "Segoe UI" };
        if let Some(problem) = crate::print::print(&self.document, &self.name(), font) {
            self.problem = Some(problem.into());
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        let down = kit::window::key_down;
        // AltGr counts as both and writes letters.
        self.press(win, VIRTUAL_KEY(key), down(VK_SHIFT), down(VK_CONTROL) && !down(VK_MENU), down(VK_MENU) && !down(VK_CONTROL));
    }

    fn press(&mut self, win: Win, key: VIRTUAL_KEY, shift: bool, ctrl: bool, alt: bool) {
        if self.question.is_some() {
            match key {
                VK_RETURN => self.answer(win, Hot::Save),
                VK_ESCAPE => self.answer(win, Hot::Stay),
                _ => {}
            }
            return;
        }
        if self.stick.is_some() {
            match key {
                VK_N if ctrl => return self.beside_it(),
                VK_D if ctrl => return self.throw_away(win),
                VK_S if ctrl => return self.keep(),
                VK_O | VK_P | VK_G if ctrl => return,
                _ => {}
            }
        }
        match key {
            VK_N if ctrl => return another(&["--new".as_ref()]),
            VK_O if ctrl => return self.choose(win),
            VK_S if ctrl => {
                self.save(win, shift);
                return;
            }
            VK_W if ctrl => return self.close(win),
            VK_P if ctrl => return self.print(),
            VK_F if ctrl => return self.find(false, false),
            VK_H if ctrl => return self.find(true, false),
            VK_G if ctrl => return self.find(false, true),
            VK_F3 if self.finder.as_ref().is_some_and(|finder| !finder.line) => return self.next(shift, false),
            VK_F3 => return self.find(false, false),
            VK_Z if alt => return self.taste.wrap = !self.taste.wrap,
            VK_OEM_PLUS | VK_ADD if ctrl => return self.zoom(1.0),
            VK_OEM_MINUS | VK_SUBTRACT if ctrl => return self.zoom(-1.0),
            VK_0 | VK_NUMPAD0 if ctrl => return self.zoom(0.0),
            _ => {}
        }
        if self.finder.is_some() {
            return self.finder_key(win, key, shift, ctrl);
        }
        let (from, to) = self.selection();
        let rows = (self.page.area.h / self.page.row) as usize;
        match key {
            VK_LEFT if from != to && !shift && !ctrl => self.go(from, false),
            VK_RIGHT if from != to && !shift && !ctrl => self.go(to, false),
            VK_LEFT | VK_RIGHT if !alt => {
                let to = self.beside(self.caret, key == VK_RIGHT, ctrl);
                self.go(to, shift);
            }
            VK_UP | VK_DOWN if ctrl => self.page.scroll(&self.document, if key == VK_DOWN { self.page.row } else { -self.page.row }),
            VK_UP | VK_DOWN => self.rows_away(1, key == VK_DOWN, shift),
            VK_PRIOR | VK_NEXT => {
                self.page.scroll(&self.document, self.page.row * (rows.max(2) - 1) as f32 * if key == VK_NEXT { 1.0 } else { -1.0 });
                self.rows_away(rows.max(2) - 1, key == VK_NEXT, shift);
            }
            VK_HOME if ctrl => self.go(Pos::default(), shift),
            VK_END if ctrl => self.go(self.document.last(), shift),
            VK_HOME | VK_END => {
                let to = self.row_end(key == VK_END);
                self.go(to, shift);
            }
            VK_BACK | VK_DELETE if shift && key == VK_DELETE => self.copy(win, true),
            VK_BACK | VK_DELETE => self.erase(win, key == VK_DELETE, ctrl),
            VK_RETURN => self.put(win, self.document.end.text(), Kind::Typing),
            VK_TAB if ctrl => {}
            VK_TAB if from.line != to.line || shift => self.indent(win, shift),
            VK_TAB => self.put(win, "\t", Kind::Typing),
            VK_INSERT if ctrl => self.copy(win, false),
            VK_INSERT if shift => self.paste(win),
            VK_A if ctrl => self.all(),
            VK_C if ctrl => self.copy(win, false),
            VK_X if ctrl => self.copy(win, true),
            VK_V if ctrl => self.paste(win),
            VK_Z if ctrl => self.undo(win, shift),
            VK_Y if ctrl => self.undo(win, true),
            VK_F5 => self.date(win),
            VK_ESCAPE => self.anchor = self.caret,
            _ => {}
        }
    }

    fn finder_key(&mut self, win: Win, key: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        let Some(finder) = &mut self.finder else { return };
        match key {
            VK_ESCAPE => self.finder = None,
            VK_RETURN if finder.line => {
                self.next(false, false);
                self.finder = None;
            }
            VK_RETURN if finder.second => if ctrl { self.replace_all(win) } else { self.replace_one(win) },
            VK_RETURN | VK_DOWN | VK_UP => self.next(shift || key == VK_UP, false),
            VK_TAB => finder.second = !finder.second && finder.with.is_some(),
            VK_Z if ctrl => self.undo(win, shift),
            VK_Y if ctrl => self.undo(win, true),
            _ => {
                let field = match (&mut finder.with, finder.second) {
                    (Some(with), true) => with,
                    _ => &mut finder.what,
                };
                let before = field.text().to_string();
                field.key(key.0);
                if field.text() != before && !finder.second && !finder.line {
                    self.next(false, true);
                }
            }
        }
    }

    fn letter(&mut self, win: Win, c: char) {
        if self.question.is_some() || c.is_control() {
            return;
        }
        match &mut self.finder {
            Some(finder) => {
                match (&mut finder.with, finder.second) {
                    (Some(with), true) => return with.char(c),
                    _ if finder.line && !c.is_ascii_digit() => return,
                    _ => finder.what.char(c),
                }
                if !finder.line {
                    self.next(false, true);
                }
            }
            None => self.put(win, c.encode_utf8(&mut [0; 4]), Kind::Typing),
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    /// The place in the text under the pointer, or the nearest one.
    fn under(&mut self, x: f32, y: f32) -> Pos {
        let Some(Shown { line, from, to, .. }) = self.page.row_at(&self.document, y) else { return self.caret };
        let x = x - self.page.area.x + self.page.side.x;
        self.page.nearest(&self.document, line, (from, to), x)
    }

    fn around(&self, at: Pos, by: By) -> (Pos, Pos) {
        let text = &self.document.lines[at.line].text;
        match by {
            By::Letter => (at, at),
            By::Word => {
                let (from, to) = word_around(text, at.at);
                (Pos::new(at.line, from), Pos::new(at.line, to))
            }
            By::Line if at.line + 1 < self.document.lines.len() => (Pos::new(at.line, 0), Pos::new(at.line + 1, 0)),
            By::Line => (Pos::new(at.line, 0), Pos::new(at.line, text.len())),
        }
    }

    fn select(&mut self, win: Win, x: f32, y: f32, by: By) {
        let at = self.under(x, y);
        let (from, to) = if by == By::Letter && kit::window::key_down(VK_SHIFT) { (self.anchor, self.anchor) } else { self.around(at, by) };
        self.selecting = Some((by, from, to));
        win.capture(true);
        self.stretch(x, y);
        self.document.pause();
    }

    /// Selects from where the mouse went down to where it is now.
    fn stretch(&mut self, x: f32, y: f32) {
        let Some((by, from, to)) = self.selecting else { return };
        let at = self.under(x, y);
        let here = self.around(at, by);
        (self.anchor, self.caret) = if here.0 < from { (to, here.0) } else { (from, here.1.max(to)) };
        self.want = None;
    }

    fn down(&mut self, win: Win, x: f32, y: f32, double: bool) {
        if self.question.is_some() || matches!(self.at(x, y), Some(hot) if hot != Hot::Bar) {
            return;
        }
        if self.at(x, y) == Some(Hot::Bar) {
            let bar = self.bar().unwrap_or_default();
            self.grabbed = Some(if bar.has(x, y) { y - bar.y } else { bar.h / 2.0 });
            win.capture(true);
            return self.drag(y);
        }
        if y < self.head() || y > self.page.area.bottom() {
            return;
        }
        if let Some(finder) = &mut self.finder {
            finder.second = false;
        }
        let triple = self.double.take().is_some_and(|at| at.elapsed().as_millis() < unsafe { GetDoubleClickTime() } as u128);
        let by = if double { By::Word } else if triple { By::Line } else { By::Letter };
        self.double = double.then(Instant::now);
        self.select(win, x, y, by);
    }

    fn up(&mut self, win: Win, x: f32, y: f32) {
        win.capture(false);
        if self.selecting.take().is_some() | self.grabbed.take().is_some() {
            return;
        }
        let Some(hot) = self.at(x, y) else { return };
        match hot {
            Hot::Menu => self.main_menu(win),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.close(win),
            Hot::Add => self.beside_it(),
            Hot::Paint => self.stick_menu(win),
            Hot::Form => self.form_menu(win),
            Hot::Save | Hot::Discard | Hot::Stay => self.answer(win, hot),
            Hot::Previous | Hot::Next => self.next(hot == Hot::Previous, false),
            Hot::Leave => self.finder = None,
            Hot::One => self.replace_one(win),
            Hot::All => self.replace_all(win),
            Hot::Exact => {
                if let Some(finder) = &mut self.finder {
                    finder.exact = !finder.exact;
                }
                self.search();
            }
            Hot::What | Hot::With => {
                let left = self.hot.iter().find(|(_, other)| *other == hot).map_or(0.0, |(area, _)| area.x + 12.0);
                if let Some(finder) = &mut self.finder {
                    finder.second = hot == Hot::With;
                    let field = if finder.second { finder.with.as_mut() } else { Some(&mut finder.what) };
                    field.into_iter().for_each(|field| field.click(&mut self.text, PLAIN, left, x));
                }
            }
            Hot::Bar => {}
        }
    }

    fn bar(&mut self) -> Option<Rect> {
        let (far, part) = self.page.progress(&self.document)?;
        let area = self.page.area;
        let long = (area.h * part).max(34.0);
        Some(Rect::new(area.right() + self.frame_of_text().2 - 11.0, area.y + (area.h - long) * far, 5.0, long))
    }

    fn drag(&mut self, y: f32) {
        let (Some(grip), Some(bar)) = (self.grabbed, self.bar()) else { return };
        let area = self.page.area;
        self.page.go_to(&self.document, ((y - grip - area.y) / (area.h - bar.h).max(1.0)).clamp(0.0, 1.0));
    }
}

impl kit::View for Note {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => self.announce(win),
            Event::User(WM_ENDSESSION, ..) => {
                self.keep_place(win);
                return self.keep();
            }
            Event::User(WM_COPYDATA, ..) => {
                while let Some(word) = win.handed() {
                    stick::obey(&word);
                }
                return;
            }
            Event::User(..) => return,
            Event::Timer(KEEP) => {
                win.stop_timer(KEEP);
                self.keep();
            }
            Event::Active(on) => {
                self.active = on;
                if on {
                    self.look_again();
                } else {
                    self.keep();
                    self.keep_place(win);
                }
            }
            Event::Move(x, y) => {
                self.mouse = (x, y);
                if self.grabbed.is_some() {
                    self.drag(y);
                } else if self.selecting.is_some() {
                    self.stretch(x, y);
                } else {
                    let over = self.at(x, y);
                    if over == self.over {
                        return;
                    }
                    self.over = over;
                }
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) => self.down(win, x, y, false),
            Event::Double(x, y) => self.down(win, x, y, true),
            Event::Up(Button::Left, x, y) => self.up(win, x, y),
            Event::Up(Button::Right, x, y) if y > self.head() && self.question.is_none() => {
                let at = self.under(x, y);
                let (from, to) = self.selection();
                if at < from || at > to {
                    self.go(at, false);
                }
                self.text_menu(win, x, y);
            }
            Event::Wheel(turns) if self.question.is_none() => {
                let down = kit::window::key_down;
                if down(VK_CONTROL) {
                    self.zoom(turns.signum());
                } else if down(VK_SHIFT) {
                    self.page.aside(-turns * 90.0);
                } else {
                    self.page.scroll(&self.document, -turns * self.page.row * 3.0);
                }
            }
            Event::Key(key) => self.key(win, key),
            Event::Char(c) => self.letter(win, c),
            Event::Dropped(handle) => menu::dropped(handle).iter().for_each(|path| self.show(win, path)),
            Event::Resized => {
                if !win.maximised() && !win.minimised() {
                    self.taste.size = win.outer_size();
                }
            }
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => {
                self.close(win);
                if self.stick.is_some() {
                    return;
                }
            }
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        match &self.stick {
            Some(stick) => theme::wearing(stick.look(theme::is_dark()), || self.draw(c, dt)),
            None => self.draw(c, dt),
        }
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < self.head() && self.question.is_none() => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn over_text(&self) -> bool {
        let (x, y) = self.mouse;
        let field = matches!(self.over, Some(Hot::What | Hot::With));
        field || self.over.is_none() && self.question.is_none() && y > self.head() && y < self.page.area.bottom() && x < self.page.area.right() + self.frame_of_text().2 - 14.0
    }

    fn least(&self) -> (i32, i32) {
        if self.stick.is_some() { (180, 120) } else { (360, 260) }
    }
}

impl Note {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let (head, foot, side) = self.frame_of_text();
        let area = Rect::new(side, head, w - side * 2.0, h - head - foot);
        let style = self.style();
        self.page.arrange(&self.document, area, style, self.taste.letters, self.taste.wrap);
        self.search();
        let mut moving = false;
        if self.selecting.is_some() {
            let (x, y) = self.mouse;
            let out = (y - area.bottom()).max(0.0) - (area.y - y).max(0.0);
            if out != 0.0 {
                self.page.scroll(&self.document, (out * 12.0).clamp(-3000.0, 3000.0) * dt);
                self.stretch(x, y);
                moving = true;
            }
        }
        moving |= self.page.step(&self.document, dt);
        c.clear(theme::sheet());
        self.hot.clear();
        moving |= self.body(c, dt);
        if let Some(bar) = self.bar() {
            let held = self.grabbed.is_some() || self.over == Some(Hot::Bar);
            c.fill(bar, 2.5, theme::shade(if held { 90 } else { 40 }));
            self.hot.push((Rect::new(bar.x - 6.0, area.y, 17.0, area.h), Hot::Bar));
        }
        if self.stick.is_some() {
            self.strip(c, w);
        } else {
            self.header(c, w);
            self.footer(c, w, h);
        }
        moving |= self.bar_for_finding(c, w, dt);
        moving | self.ask(c, w, h, dt)
    }

    fn body(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (area, row, side) = (self.page.area, self.page.row, self.page.side.x.round());
        let (from, to) = self.selection();
        let shown = std::mem::take(&mut self.page.shown);
        let found: &[Pos] = self.finder.as_ref().map_or(&[], |finder| &finder.found);
        let mut caret = None;
        // A little wider than the text, so letters that lean out are whole.
        let paper = Rect::new(area.x - 6.0, area.y, area.w + 12.0, area.h);
        c.clipped(paper, |c| {
            for &Shown { line, from: start, to: end, y } in &shown {
                let text = &self.document.lines[line].text;
                let (span, goes_on) = ((start, end), end < text.len());
                let left = area.x - side;
                let mut mark = |a: usize, b: usize, more: f32, colour| {
                    let x = self.page.x(&self.document, line, span, a);
                    let wide = self.page.x(&self.document, line, span, b) - x + more;
                    c.fill(Rect::new((left + x).round(), y, wide.round(), row), 3.0, colour);
                };
                let first = found.partition_point(|at| (at.line, at.at) < (line, start.saturating_sub(200)));
                for at in found[first..].iter().take_while(|at| at.line == line && at.at < end) {
                    let to = self.finder.as_ref().and_then(|finder| find_in(&text[at.at..], finder.what.text(), finder.exact));
                    let to = at.at + to.map_or(0, |found| found.1);
                    if to > start {
                        mark(at.at.max(start), to.min(end), 0.0, theme::shade(26));
                    }
                }
                let a = if from.line < line { 0 } else { from.at };
                let (b, more) = if to.line > line { (text.len(), !goes_on) } else { (to.at, false) };
                if from != to && from.line <= line && to.line >= line && a <= end && b >= start && (a < b || more) {
                    let (a, b) = (a.max(start), b.min(end));
                    if a < b || more {
                        mark(a, b, if more { 7.0 } else { 0.0 }, theme::tint(0.24));
                    }
                }
                if self.caret.line == line && self.caret.at >= start && (self.caret.at < end || self.caret.at == end && !goes_on) {
                    let x = self.page.x(&self.document, line, span, self.caret.at);
                    caret = Some((area.x + x, y));
                }
                self.page.text.draw(c, &text[start..end], self.page.style, (left, y + row / 2.0), Align::Left, theme::ink());
            }
        });
        self.page.shown = shown;
        if self.document.is_empty() {
            self.page.text.draw(c, "Start writing", self.page.style, (area.x + 2.0, area.y + row / 2.0), Align::Left, theme::faint());
        }
        // It glides a short way, and is just there after a long one.
        if let (Some((x, y)), Some((pos, old_x, old_y))) = (caret, self.drawn) {
            if pos != self.caret && (old_y - y).abs() < row * 2.5 && self.selecting.is_none() {
                self.glide.0.x += old_x - x;
                self.glide.1.x += old_y - y;
            }
        }
        self.drawn = caret.map(|(x, y)| (self.caret, x, y));
        let moving = self.glide.0.step(dt, 0.1, 1.0) | self.glide.1.step(dt, 0.1, 1.0);
        if let Some((x, y)) = caret.filter(|_| self.active && self.finder.is_none() && self.question.is_none()) {
            let tall = (self.taste.letters * 1.35).round();
            let at = Rect::new(x - side + self.glide.0.x - 0.5, y + self.glide.1.x + (row - tall) / 2.0, 2.0, tall);
            c.clipped(paper, |c| c.fill(at, 1.0, theme::accent()));
        }
        moving
    }

    fn icon_button(&mut self, c: &mut Canvas, x: f32, y: f32, glyph: &str, size: f32, hot: Hot) {
        let area = Rect::around(x, y, 30.0, 30.0);
        if self.over == Some(hot) {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::ink());
        self.hot.push((area, hot));
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0 - 2.0;
        self.icon_button(c, 28.0, y, "\u{E700}", 14.0, Hot::Menu);
        self.icon_button(c, w - 96.0, y, "\u{E921}", 10.5, Hot::Minimise);
        self.icon_button(c, w - 62.0, y, if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise);
        self.icon_button(c, w - 28.0, y, "\u{E8BB}", 10.5, Hot::Close);
        let name = self.text.fit(&self.name(), TITLE, w - 260.0);
        let wide = self.text.draw(c, &name, TITLE, (w / 2.0, y - 0.5), Align::Centre, theme::ink());
        if self.is_dirty() {
            c.fill(Rect::around(w / 2.0 + wide / 2.0 + 11.0, y, 6.0, 6.0), 3.0, theme::accent());
        }
    }

    /// The top of a sticky note.
    fn strip(&mut self, c: &mut Canvas, w: f32) {
        c.fill(Rect::new(0.0, 0.0, w, STRIP), 0.0, theme::side());
        let y = STRIP / 2.0;
        self.icon_button(c, 20.0, y, "\u{E710}", 13.0, Hot::Add);
        self.icon_button(c, w - 52.0, y, "\u{E712}", 13.0, Hot::Paint);
        self.icon_button(c, w - 20.0, y, "\u{E8BB}", 9.5, Hot::Close);
        if let Some(problem) = &self.problem {
            self.text.draw_fit(c, problem, SMALL, (42.0, y), w - 116.0, theme::danger());
        }
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let y = h - FOOTER / 2.0 - 2.0;
        let ends = match self.document.end {
            End::Lf => "Unix",
            End::Cr => "Old Mac",
            _ => "Windows",
        };
        let form = if self.code == Code::Utf8 && self.document.end == End::CrLf { "UTF-8".into() } else { format!("{}, {ends}", self.code.name()) };
        let wide = self.text.width(&form, SMALL) + 16.0;
        let area = Rect::new(w - EDGE - wide + 8.0, y - 11.0, wide, 22.0);
        if self.over == Some(Hot::Form) {
            c.fill(area, 7.0, theme::hover());
        }
        self.text.draw(c, &form, SMALL, (area.centre().0, y - 0.5), Align::Centre, theme::muted());
        self.hot.push((area, Hot::Form));

        let line = &self.document.lines[self.caret.line].text[..self.caret.at];
        let column = if line.len() > 100_000 { line.len() } else { line.chars().count() };
        let place = format!("Line {}, {}", self.caret.line + 1, column + 1);
        let wide = self.text.width(&place, SMALL);
        self.text.draw(c, &place, SMALL, (area.x - 12.0, y - 0.5), Align::Right, theme::muted());
        let room = area.x - wide - 40.0 - EDGE;
        match self.problem.clone() {
            Some(problem) => self.text.draw_fit(c, &problem, SMALL, (EDGE, y - 0.5), room, theme::accent()),
            None => {
                let note = self.count();
                self.text.draw_fit(c, &note, SMALL, (EDGE, y - 0.5), room, theme::muted())
            }
        };
    }

    /// How much text there is, or how much of it is chosen.
    fn count(&mut self) -> String {
        const MUCH: usize = 20_000;
        let (from, to) = self.selection();
        if from != to && to.line - from.line < MUCH {
            let letters = self.document.slice(from, to).chars().filter(|c| !matches!(c, '\r' | '\n')).count();
            return format!("{} chosen", plural(letters, "letter"));
        }
        let version = self.document.version();
        if self.document.lines.len() > MUCH {
            return plural(self.document.lines.len(), "line");
        }
        let words = match self.words {
            Some((of, words)) if of == version => words,
            _ => self.document.lines.iter().map(|line| line.text.split_whitespace().count()).sum(),
        };
        self.words = Some((version, words));
        plural(words, "word")
    }

    fn bar_for_finding(&mut self, c: &mut Canvas, w: f32, dt: f32) -> bool {
        let Some(mut finder) = self.finder.take() else { return false };
        finder.open.to = 1.0;
        let moving = finder.open.step(dt, 0.26, 0.86);
        let wide = (w - 24.0).min(if finder.line { 230.0 } else { 392.0 });
        let high = if finder.with.is_some() { 88.0 } else { 48.0 };
        let card = Rect::new(w - wide - 14.0, self.head() - 2.0 - (1.0 - finder.open.x) * 18.0, wide, high);
        c.shadow(card, 14.0, 18.0, theme::shadow(34));
        c.fill(card, 14.0, theme::raised());
        c.stroke(card, 14.0, 1.0, theme::line());
        // Clicks between the buttons stay in the bar.
        self.hot.push((card, if finder.second { Hot::With } else { Hot::What }));

        let y = card.y + 24.0;
        let buttons = if finder.line { 0.0 } else { 136.0 };
        let field = Rect::new(card.x + 8.0, y - 16.0, wide - 16.0 - 34.0 - buttons, 32.0);
        let count = finder.found.len();
        let (from, to) = self.selection();
        let note = match finder.found.binary_search(&from) {
            _ if finder.line => format!("of {}", self.document.lines.len()),
            _ if finder.what.is_empty() => String::new(),
            _ if count == 0 => "None".into(),
            Ok(at) if from != to => format!("{} of {count}", at + 1),
            _ => count.to_string(),
        };
        self.field(c, field, &finder.what, if finder.line { "Line" } else { "Find" }, &note, !finder.second, Hot::What);
        let mut x = card.right() - 24.0;
        self.icon_button(c, x, y, "\u{E8BB}", 9.5, Hot::Leave);
        if !finder.line {
            for (glyph, hot) in [("\u{E70D}", Hot::Next), ("\u{E70E}", Hot::Previous)] {
                x -= 34.0;
                self.icon_button(c, x, y, glyph, 11.0, hot);
            }
            x -= 34.0;
            let area = Rect::around(x, y, 30.0, 30.0);
            if finder.exact || self.over == Some(Hot::Exact) {
                c.fill(area, 9.0, if finder.exact { theme::tint(0.18) } else { theme::hover() });
            }
            let ink = if finder.exact { theme::accent() } else { theme::muted() };
            self.text.draw(c, "Aa", BUTTON, (x, y - 0.5), Align::Centre, ink);
            self.hot.push((area, Hot::Exact));
        }
        if let Some(with) = &finder.with {
            let y = y + 40.0;
            self.field(c, Rect { y: y - 16.0, ..field }, with, "Replace with", "", finder.second, Hot::With);
            let mut x = field.right() + 6.0;
            for (label, hot) in [("Replace", Hot::One), ("All", Hot::All)] {
                let area = Rect::new(x, y - 15.0, self.text.width(label, BUTTON) + 22.0, 30.0);
                c.fill(area, 9.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
                self.text.draw(c, label, BUTTON, (area.centre().0, y - 0.5), Align::Centre, theme::ink());
                self.hot.push((area, hot));
                x = area.right() + 6.0;
            }
        }
        self.finder = Some(finder);
        moving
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

    fn ask(&mut self, c: &mut Canvas, w: f32, h: f32, dt: f32) -> bool {
        let Some((question, open)) = &mut self.question else { return false };
        let moving = open.step(dt, 0.3, 0.8);
        let (question, open) = (*question, open.x);
        c.fill(Rect::new(0.0, 0.0, w, h), 0.0, theme::sheet().fade(0.6 * open.clamp(0.0, 1.0)));
        let card = Rect::around(w / 2.0, h / 2.0 - 10.0 + (1.0 - open) * 22.0, 340.0, 138.0);
        c.shadow(card, 18.0, 30.0, theme::shadow(46));
        c.fill(card, 18.0, theme::raised());
        c.stroke(card, 18.0, 1.0, theme::line());
        let name = self.text.fit(&self.name(), TITLE, 180.0);
        let (title, more, buttons): (_, _, &[_]) = match question {
            Question::Close => (format!("Save {name}?"), "It is gone for good otherwise.", &[("Save", Hot::Save), ("Don't save", Hot::Discard), ("Cancel", Hot::Stay)]),
            Question::Overwrite => (format!("Save over {name}?"), "Another program has changed it meanwhile.", &[("Save over it", Hot::Save), ("Cancel", Hot::Stay)]),
        };
        self.hot.clear();
        self.text.draw(c, &title, TITLE, (card.centre().0, card.y + 32.0), Align::Centre, theme::ink());
        self.text.draw(c, more, PLAIN, (card.centre().0, card.y + 55.0), Align::Centre, theme::muted());
        let wide = (card.w - 32.0 - 8.0 * (buttons.len() - 1) as f32) / buttons.len() as f32;
        for (i, (label, hot)) in buttons.iter().rev().enumerate() {
            let area = Rect::new(card.x + 16.0 + i as f32 * (wide + 8.0), card.bottom() - 50.0, wide, 34.0);
            let (first, over) = (*hot == Hot::Save, self.over == Some(*hot));
            let back = if first { theme::accent().fade(if over { 0.88 } else { 1.0 }) } else if over { theme::press() } else { theme::hover() };
            c.fill(area, 10.0, back);
            self.text.draw(c, label, BUTTON, (area.centre().0, area.centre().1 - 0.5), Align::Centre, if first { theme::WHITE } else { theme::ink() });
            self.hot.push((area, *hot));
        }
        moving
    }
}

/// A round spot of a colour, for a menu.
fn dot(colour: u32) -> Sprite {
    const SIZE: i32 = 64;
    let mut canvas = Canvas::exact(SIZE, SIZE);
    canvas.fill(Rect::new(6.0, 6.0, 52.0, 52.0), 26.0, rgb(colour));
    canvas.stroke(Rect::new(6.0, 6.0, 52.0, 52.0), 26.0, 3.0, theme::shade(40));
    Sprite::new(SIZE as usize, canvas.pixels().to_vec())
}

/// `kstick --shot COLOUR|list OUT`
pub fn shot_of_stick(kind: &str, out: &str) {
    kit::settings::Settings::load();
    if kind == "list" {
        let _ = crate::list::picture(340, 560).save(out);
        return;
    }
    let colour = COLOURS.iter().position(|(name, ..)| *name == kind).unwrap_or(0);
    let mut note = Note::stuck(Stick { id: "none".into(), ..Stick::new(colour) });
    note.document = Document::new("Shopping\r\n\r\nMilk, two lemons and the bread with the seeds that they only have on Thursdays\r\nCoffee");
    note.go(Pos::new(3, 6), false);
    let mut canvas = Canvas::new(290, 290);
    let look = note.stick.as_ref().map(|stick| stick.look(theme::is_dark()));
    let mut draw = || note.draw(&mut canvas, 0.1);
    for _ in 0..3 {
        look.map(|look| theme::wearing(look, &mut draw));
    }
    let _ = canvas.save(out);
}

/// `--shot FILE LAYOUT OUT`: draws the window into a picture.
pub fn shot(path: &Path, layout: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: HWND::default() };
    let mut note = Note::new(Taste::parse(""));
    if path.exists() {
        note.open(path);
    }
    let mut canvas = Canvas::new(780, 580);
    note.draw(&mut canvas, 0.0);
    match layout {
        "find" | "replace" => {
            note.find(layout == "replace", false);
            "the".chars().for_each(|c| note.letter(win, c));
        }
        "select" => {
            note.go(Pos::new(2, 5), false);
            note.go(note.document.valid(Pos::new(6, 9)), true);
        }
        "ask" => {
            note.letter(win, 'x');
            note.close(win);
        }
        "end" => note.go(note.document.last(), false),
        _ => {}
    }
    while note.draw(&mut canvas, 1.0 / 60.0) {}
    let _ = canvas.save(out);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::View;

    const NOWHERE: Win = Win { hwnd: HWND(std::ptr::null_mut()) };

    fn note(text: &str) -> Note {
        let mut note = Note::new(Taste::parse(""));
        note.document = Document::new(text);
        note.draw(&mut Canvas::new(780, 580), 0.0);
        note
    }

    fn press(note: &mut Note, keys: &[(VIRTUAL_KEY, &str)]) {
        for (key, with) in keys {
            note.press(NOWHERE, *key, with.contains('s'), with.contains('c'), false);
        }
    }

    fn write(note: &mut Note, text: &str) {
        text.chars().for_each(|c| if c == '\n' { note.press(NOWHERE, VK_RETURN, false, false, false) } else { note.letter(NOWHERE, c) });
    }

    #[test]
    fn typing_moving_and_erasing() {
        let mut note = note("");
        write(&mut note, "Hello wörld\nsecond line");
        assert_eq!(note.document.text(), "Hello wörld\r\nsecond line");
        press(&mut note, &[(VK_UP, ""), (VK_END, ""), (VK_BACK, "c"), (VK_HOME, ""), (VK_DELETE, "")]);
        assert_eq!(note.document.text(), "ello \r\nsecond line");
        press(&mut note, &[(VK_RIGHT, "cs")]);
        assert_eq!(note.chosen(), "ello ");
        press(&mut note, &[(VK_RIGHT, ""), (VK_RIGHT, ""), (VK_RIGHT, "s"), (VK_LEFT, "s"), (VK_BACK, "")]);
        assert_eq!(note.document.text(), "ello second line");
        press(&mut note, &[(VK_Z, "c"), (VK_A, "c"), (VK_BACK, "")]);
        assert!(note.document.is_empty() && !note.is_dirty());
        press(&mut note, &[(VK_Z, "c")]);
        assert_eq!(note.document.text(), "ello \r\nsecond line");
        assert_eq!(note.chosen(), note.document.text());
    }

    #[test]
    fn letters_of_many_parts_are_one_step() {
        let family = "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}e\u{301}b";
        let mut note = note(family);
        press(&mut note, &[(VK_END, ""), (VK_LEFT, ""), (VK_LEFT, ""), (VK_LEFT, "")]);
        assert_eq!(note.caret, Pos::new(0, 1));
        press(&mut note, &[(VK_DELETE, "")]);
        assert_eq!(note.document.text(), "ae\u{301}b");
    }

    #[test]
    fn words_and_the_spaces_between_them() {
        let text = "one two_2,  three";
        let mut at = 0;
        let mut stops = Vec::new();
        while at < text.len() {
            at = word_end(text, at, false);
            stops.push(at);
        }
        assert_eq!(stops, [4, 9, 12, 17]);
        assert_eq!([17, 12, 9, 4, 2].map(|at| word_end(text, at, true)), [12, 9, 4, 0, 0]);
        assert_eq!([word_around(text, 5), word_around(text, 11), word_around(text, 17)], [(4, 9), (10, 12), (12, 17)]);
        assert_eq!(word_around("", 0), (0, 0));
    }

    #[test]
    fn tab_moves_the_chosen_lines() {
        let mut note = note("a\n\nb\nc");
        note.go(Pos::new(2, 1), true);
        press(&mut note, &[(VK_TAB, "")]);
        assert_eq!(note.document.text(), "\ta\n\n\tb\nc");
        press(&mut note, &[(VK_TAB, "s"), (VK_TAB, "s")]);
        assert_eq!(note.document.text(), "a\n\nb\nc");
        press(&mut note, &[(VK_LEFT, ""), (VK_TAB, "")]);
        assert_eq!(note.document.text(), "\ta\n\nb\nc");
    }

    #[test]
    fn replacing_one_by_one_and_all_at_once() {
        let mut note = note("cat Cat dog cat");
        note.find(true, false);
        write(&mut note, "cat");
        assert_eq!((note.chosen(), note.finder.as_ref().unwrap().found.len()), ("cat".into(), 3));
        press(&mut note, &[(VK_TAB, "")]);
        write(&mut note, "bird");
        press(&mut note, &[(VK_RETURN, "")]);
        assert_eq!(note.document.text(), "bird Cat dog cat");
        assert_eq!(note.chosen(), "Cat");
        press(&mut note, &[(VK_RETURN, "c")]);
        assert_eq!(note.document.text(), "bird bird dog bird");
        press(&mut note, &[(VK_Z, "c"), (VK_ESCAPE, "")]);
        assert_eq!(note.document.text(), "bird Cat dog cat");
        assert!(note.finder.is_none());
    }

    #[test]
    fn a_name_comes_from_the_first_words() {
        for (text, name) in [
            ("", "Untitled.txt"),
            ("\n  Shopping: milk / eggs?\nmore", "Shopping milk  eggs.txt"),
            ("...", "Untitled.txt"),
            ("A very long first line that goes on and on until nobody would want it as a name", "A very long first line that goes on and on.txt"),
        ] {
            assert_eq!(note(text).suggestion(), name);
        }
    }

    #[test]
    fn a_file_is_saved_as_it_was_but_for_the_change() {
        let path = std::env::temp_dir().join(format!("knote {}.ini", std::process::id()));
        std::fs::write(&path, b"[a]\nname=Gr\xFC\xDFe\r\n").unwrap();
        let mut note = note("");
        note.open(&path);
        assert!(note.fixed && !note.is_dirty() && note.code == Code::Ansi);
        press(&mut note, &[(VK_END, "c")]);
        write(&mut note, "x=1");
        assert!(note.save(NOWHERE, false) && !note.is_dirty());
        assert_eq!(std::fs::read(&path).unwrap(), b"[a]\nname=Gr\xFC\xDFe\r\nx=1");
        write(&mut note, " 日本");
        assert!(note.save(NOWHERE, false) && note.code == Code::Utf8);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "[a]\nname=Grüße\r\nx=1 日本");

        std::fs::write(&path, "other").unwrap();
        note.stamp = None;
        note.look_again();
        assert_eq!(note.document.text(), "other");
        write(&mut note, "mine");
        note.stamp = None;
        assert!(!note.save(NOWHERE, false) && note.question.is_some());
        press(&mut note, &[(VK_RETURN, "")]);
        assert!(note.question.is_none() && std::fs::read_to_string(&path).unwrap() == note.document.text());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_click_puts_the_caret_and_a_drag_selects() {
        let mut note = note("first line of text\nsecond line of text");
        let row = note.page.row;
        note.select(NOWHERE, EDGE - 20.0, HEADER + row * 1.5, By::Letter);
        assert_eq!(note.caret, Pos::new(1, 0));
        note.stretch(5000.0, 5000.0);
        assert_eq!(note.chosen(), "second line of text");
        note.selecting = None;
        note.select(NOWHERE, EDGE + 40.0, HEADER + 5.0, By::Word);
        assert_eq!(note.chosen(), "line");
        note.stretch(EDGE, HEADER + 5.0);
        assert_eq!(note.chosen(), "first line");
        note.selecting = None;
        note.select(NOWHERE, EDGE + 40.0, HEADER + 5.0, By::Line);
        assert_eq!(note.chosen(), "first line of text\n");
    }

    #[test]
    fn nothing_the_user_does_breaks_it() {
        let keys = [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_HOME, VK_END, VK_PRIOR, VK_NEXT, VK_BACK, VK_DELETE, VK_RETURN, VK_TAB, VK_ESCAPE, VK_F3, VK_F5, VK_F, VK_H, VK_G, VK_A, VK_Z, VK_Y];
        let letters: Vec<char> = "the end \t,.é\u{301}\u{1F600}\u{200D}\u{5D0}日1".chars().collect();
        for seed in 1..=4u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut dice = |sides: usize| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 20) as usize % sides
            };
            let text: String = (0..120).map(|i| format!("{}{}", "the words\tand é日本 ".repeat(i % 23), ["\r\n", "\n", "\r"][i % 3])).collect();
            let mut note = note(&(text + &"x".repeat(40_000)));
            let mut canvas = Canvas::new(780, 580);
            for step in 0..4000 {
                let (x, y) = (dice(canvas.w as usize + 40) as f32 - 20.0, dice(canvas.h as usize + 40) as f32 - 20.0);
                let leaves = matches!(note.at(x, y), Some(Hot::Menu | Hot::Form | Hot::Close | Hot::Minimise | Hot::Maximise));
                let (shift, ctrl) = (dice(3) == 0, dice(4) == 0);
                match dice(12) {
                    0 | 1 => note.event(NOWHERE, Event::Move(x, y)),
                    2 | 3 if !leaves => note.event(NOWHERE, Event::Down(Button::Left, x, y)),
                    4 if !leaves => note.event(NOWHERE, Event::Double(x, y)),
                    5 | 6 if !leaves || note.selecting.is_some() || note.grabbed.is_some() => note.event(NOWHERE, Event::Up(Button::Left, x, y)),
                    7 => note.event(NOWHERE, Event::Wheel(dice(9) as f32 - 4.0)),
                    8 | 9 => {
                        let key = keys[dice(keys.len())];
                        note.press(NOWHERE, key, shift, ctrl || matches!(key, VK_F | VK_H | VK_G | VK_A | VK_Z | VK_Y), false);
                    }
                    10 => note.letter(NOWHERE, letters[dice(letters.len())]),
                    11 if dice(10) == 0 => canvas = Canvas::new(200 + dice(1600) as i32, 120 + dice(1000) as i32),
                    11 if dice(10) == 0 => note.taste.wrap = !note.taste.wrap,
                    11 if dice(10) == 0 => note.zoom(dice(7) as f32 - 3.0),
                    11 if dice(10) == 0 => note.document.end_with([End::Lf, End::CrLf][dice(2)]),
                    _ => {}
                }
                assert!(note.document.valid(note.caret) == note.caret && note.document.valid(note.anchor) == note.anchor);
                if step % 2 == 0 {
                    note.draw(&mut canvas, 0.03);
                }
            }
        }
    }

    /// `cargo test -p knote cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn cost() {
        let line = "2026-12-28 04:49:08 INFO some words of a log that goes on for a while, and then some more\r\n";
        let text = line.repeat(600_000);
        let start = Instant::now();
        let mut note = note(&text);
        println!("{} MB opened after {:?}", text.len() >> 20, start.elapsed());
        let mut canvas = Canvas::new(1200, 900);
        let mut time = |what: &str, note: &mut Note, act: &mut dyn FnMut(&mut Note)| {
            let start = Instant::now();
            for _ in 0..20 {
                act(note);
                note.draw(&mut canvas, 0.005);
            }
            println!("{what}: {:.2} ms", start.elapsed().as_secs_f64() * 50.0);
        };
        time("a frame", &mut note, &mut |_| {});
        time("a turn of the wheel", &mut note, &mut |note| note.page.scroll(&note.document, 60.0));
        time("a letter at the top", &mut note, &mut |note| note.letter(NOWHERE, 'x'));
        time("a new line at the top", &mut note, &mut |note| note.press(NOWHERE, VK_RETURN, false, false, false));
        note.go(note.document.last(), false);
        time("a letter at the end", &mut note, &mut |note| note.letter(NOWHERE, 'x'));
        note.go(Pos::new(300_000, 5), false);
        time("up and down", &mut note, &mut |note| note.press(NOWHERE, VK_DOWN, false, false, false));
        let start = Instant::now();
        println!("{} found after {:?}", note.document.find("some more", false).len(), start.elapsed());
    }
}
