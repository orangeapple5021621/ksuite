//! Asks which program should open a file, all files of a kind, or an address, where Windows would ask itself.

use crate::openers::{self, Program, Programs};
use crate::shell;
use kit::address::{self, Address, Choice, Way};
use kit::window::key_down;
use kit::{theme, Align, Button, Canvas, Event, Hit, Rect, Scroll, Spring, Sprite, Style, Text, Win};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const WIDE: i32 = 440;
const TALL: i32 = 560;
const EDGE: f32 = 24.0;
const HEAD: f32 = 92.0;
const FOOT: f32 = 84.0;
const ROW: f32 = 48.0;
const PICTURE: f32 = 28.0;
const TITLE: Style = Style::ui(18.0, 650);
const PLAIN: Style = Style::ui(13.5, 450);
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(14.0, 600);
const MARKS: [(usize, &[u8], &str, &str); 13] = [
    (0, b"PK\x03\x04", "a zip archive", ".zip"),
    (0, b"%PDF", "a PDF", ".pdf"),
    (0, b"\x89PNG", "a picture", ".png"),
    (0, b"\xFF\xD8\xFF", "a picture", ".jpg"),
    (0, b"GIF8", "a picture", ".gif"),
    (0, b"ID3", "music", ".mp3"),
    (0, b"fLaC", "music", ".flac"),
    (0, b"OggS", "sound", ".ogg"),
    (0, b"Rar!", "an archive", ".rar"),
    (0, b"7z\xBC\xAF", "an archive", ".7z"),
    (0, b"\x1F\x8B", "an archive", ".gz"),
    (4, b"ftyp", "a film", ".mp4"),
    (0, b"MZ", "a program, so be careful with it", ""),
];

/// What a file really is, whatever it is called: words for it, and an ending whose programs open such files.
fn inside(start: &[u8]) -> Option<(&'static str, &'static str)> {
    if let Some((_, _, words, kind)) = MARKS.iter().find(|(at, mark, ..)| start.get(*at..).is_some_and(|rest| rest.starts_with(mark))) {
        return Some((words, kind));
    }
    // The last letter may be cut in half.
    let is_text = match std::str::from_utf8(start) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    };
    (is_text && !start.is_empty() && !start.contains(&0)).then_some(("text", ".txt"))
}

fn start_of(file: &Path) -> Vec<u8> {
    let mut start = Vec::new();
    let _ = std::fs::File::open(file).and_then(|file| file.take(4096).read_to_end(&mut start));
    start
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Row(usize),
    Tick,
    Open,
}

enum Row {
    Program(Program, String, Option<Sprite>),
    /// What can be done with an address without a program for it.
    Way(Way),
    /// To be asked for each address.
    Ask,
    /// Shows the programs that are made for something else.
    More,
    /// A program that Windows has not heard of.
    Look,
    /// Somewhere a program for it can be found.
    Get(String),
}

impl Row {
    fn of(program: Program) -> Self {
        let (name, picture) = (program.called(), program.picture(PICTURE as i32 * 2));
        Self::Program(program, name, picture)
    }

    fn words(&self) -> &str {
        match self {
            Self::Program(_, name, _) => name,
            Self::Way(way) => way.name(),
            Self::Ask => "Ask every time",
            Self::More => "More programs",
            Self::Look => "Look for a program on this PC",
            Self::Get(_) => "Find a program in Get",
        }
    }
}

/// What is to be opened.
enum What {
    File(PathBuf),
    Address(Address),
    /// All files or addresses of this kind.
    Kind,
}

struct Chooser {
    what: What,
    title: String,
    kind: String,
    about: String,
    rows: Vec<Row>,
    unable: Vec<Program>,
    at: usize,
    always: bool,
    /// Whether that can be kept for all files of this kind.
    can_keep: bool,
    /// What all of this kind are called.
    those: String,
    scroll: Scroll,
    most: f32,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl Chooser {
    fn for_file(file: PathBuf) -> Self {
        let kind = file.extension().map(|kind| format!(".{}", kind.to_string_lossy().to_lowercase())).unwrap_or_default();
        let (mut programs, mut about) = (openers::all(&kind), file.file_name().unwrap_or_default().to_string_lossy().into_owned());
        if let Some((words, like)) = inside(&start_of(&file)).filter(|_| programs.able.is_empty()) {
            about += &format!("  \u{B7}  Inside it is {words}.");
            if !like.is_empty() {
                programs = openers::all(like);
            }
        }
        let can_keep = !kind.is_empty() && !kit::app::is_chosen(&kind);
        Self { what: What::File(file), can_keep, ..Self::new("Open with".into(), about, kind, programs) }
    }

    fn for_kind(kind: String) -> Self {
        let (programs, is_file) = (openers::all(&kind), kind.starts_with('.'));
        let mut new = Self { always: true, ..Self::new(String::new(), "From now on".into(), kind, programs) };
        new.title = format!("Open {} with", new.those);
        if !is_file {
            new.add_ways();
            new.rows.push(Row::Ask);
        }
        new
    }

    fn for_address(address: Address) -> Self {
        let (programs, target) = (openers::all(&address.kind), address.target());
        let title = match address.kind.as_str() {
            _ if target.is_empty() => String::new(),
            "mailto" | "sms" => format!("Write to {target}"),
            "tel" | "callto" => format!("Call {target}"),
            _ => String::new(),
        };
        let about = if title.is_empty() { address.whole.clone() } else { "No program has been chosen for this yet.".into() };
        let mut new = Self { can_keep: true, ..Self::new(title, about, address.kind.clone(), programs) };
        if new.title.is_empty() {
            new.title = format!("Open {} with", new.those);
        }
        new.what = What::Address(address);
        new.add_ways();
        new
    }

    /// They come after the programs for it, and before looking for another one.
    fn add_ways(&mut self) {
        let at = self.rows.iter().position(|row| !matches!(row, Row::Program(..))).unwrap_or_default();
        self.rows.splice(at..at, Way::all(&self.kind).iter().copied().map(Row::Way));
    }

    fn new(title: String, about: String, kind: String, programs: Programs) -> Self {
        let Programs { able, others, unable } = programs;
        let mut rows: Vec<Row> = able.into_iter().chain(others).map(Row::of).collect();
        rows.extend((!unable.is_empty()).then_some(Row::More));
        rows.push(Row::Look);
        rows.extend(kit::sibling("kget.exe").map(Row::Get));
        let those = if kind.starts_with('.') { format!("{kind} files") } else { address::named(&kind) };
        Self {
            what: What::Kind,
            title,
            those,
            kind,
            about,
            rows,
            unable,
            at: 0,
            always: false,
            can_keep: false,
            scroll: Scroll::default(),
            most: 0.0,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        }
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => kit::window::quit(),
            Hot::Tick => self.always ^= true,
            Hot::Open => self.open(win),
            Hot::Row(at) => {
                self.at = at;
                match &self.rows[at] {
                    Row::Program(..) | Row::Way(_) | Row::Ask => {}
                    Row::More => {
                        let more = std::mem::take(&mut self.unable);
                        self.rows.splice(at..=at, more.into_iter().map(Row::of));
                    }
                    Row::Look => {
                        if let Some(program) = look(win) {
                            self.rows.insert(0, Row::of(Program::File(program)));
                            self.at = 0;
                            self.scroll.go(0.0);
                        }
                    }
                    Row::Get(get) => {
                        let _ = std::process::Command::new(get).spawn();
                        kit::window::quit();
                    }
                }
            }
        }
    }

    fn open(&mut self, win: Win) {
        let (program, name) = match self.rows.get(self.at) {
            Some(Row::Program(program, name, _)) => (program, name),
            Some(Row::Way(way)) => {
                let choice = Choice::Way(*way);
                match &self.what {
                    What::Address(address) => _ = follow(address, &choice),
                    What::File(_) | What::Kind => {}
                }
                return self.keep(choice);
            }
            Some(Row::Ask) => {
                Choice::forget(&self.kind);
                return kit::window::quit();
            }
            _ => return self.press(win, Hot::Row(self.at)),
        };
        let opens = match &self.what {
            What::File(file) => program.open(win, file),
            What::Address(address) => program.choice(&self.kind).is_some_and(|choice| follow(address, &choice)),
            What::Kind => true,
        };
        if !opens {
            return shell::say("It does not start", &format!("{name} could not be started."));
        }
        if !self.kind.starts_with('.') {
            return program.choice(&self.kind).map_or_else(kit::window::quit, |choice| self.keep(choice));
        }
        let is_kept = !self.always || program.always(&self.kind);
        if !is_kept {
            self.regret();
        }
        kit::window::quit();
    }

    /// Addresses come to this window, so it is enough that the suite knows what somebody wants with them.
    fn keep(&self, choice: Choice) {
        if self.always {
            choice.keep(&self.kind);
        }
        kit::window::quit();
    }

    /// For some kinds Windows only takes the word of its own Settings, and does not say so before.
    fn regret(&self) {
        let kind = &self.kind;
        if matches!(self.what, What::File(_)) {
            return shell::say("Only this once", &format!("Windows keeps to something else for {kind} files."));
        }
        let title = "Windows guards this kind";
        match kit::sibling("kshell.exe").filter(|_| kit::pages::has_windows_settings()) {
            Some(bar) => {
                shell::say(title, &format!("Its own page opens now. Type {kind} there to change what opens these files."));
                let _ = std::process::Command::new(bar).args(["--open", "windows:defaultapps", "open"]).spawn();
            }
            None => shell::say(title, &format!("To change what opens {kind} files, bring Windows' own Settings back in Settings under Look, choose there and remove them again. Your choice stays.")),
        }
    }

    /// Goes to a row and brings it into view.
    fn go(&mut self, to: usize) {
        self.at = to.min(self.rows.len() - 1);
        let (top, room) = (self.at as f32 * ROW, TALL as f32 - HEAD - FOOT);
        self.scroll.go(self.scroll.goal().clamp((top + ROW - room).max(0.0), top));
    }

    /// The next one that begins with this letter.
    fn find(&mut self, letter: char) {
        let begins = |row: &Row| row.words().to_lowercase().starts_with(letter.to_ascii_lowercase());
        let after = (1..=self.rows.len()).map(|step| (self.at + step) % self.rows.len()).find(|at| begins(&self.rows[*at]));
        if let Some(at) = after {
            self.go(at);
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }
}

/// Asks for the file of a program.
fn look(win: Win) -> Option<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe") }]).ok()?;
        let start: IShellItem = SHGetKnownFolderItem(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None).ok()?;
        dialog.SetDefaultFolder(&start).ok()?;
        dialog.Show(Some(win.hwnd)).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        text.ok().map(PathBuf::from)
    }
}

impl kit::View for Chooser {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) => self.held = self.at(x, y),
            Event::Double(x, y) => match self.at(x, y) {
                Some(Hot::Row(at)) if matches!(self.rows[at], Row::Program(..) | Row::Way(_) | Row::Ask) => self.open(win),
                other => self.held = other,
            },
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Wheel(by) => self.scroll.wheel(-by * 96.0, self.most),
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => self.press(win, Hot::Close),
                VK_W if key_down(VK_CONTROL) => self.press(win, Hot::Close),
                VK_RETURN => self.open(win),
                VK_SPACE if self.can_keep => self.press(win, Hot::Tick),
                VK_DOWN => self.go(self.at + 1),
                VK_UP => self.go(self.at.saturating_sub(1)),
                VK_NEXT => self.go(self.at + 7),
                VK_PRIOR => self.go(self.at.saturating_sub(7)),
                VK_HOME => self.go(0),
                VK_END => self.go(usize::MAX),
                _ => return,
            },
            Event::Char(letter) if letter.is_alphanumeric() => self.find(letter),
            Event::Close => self.press(win, Hot::Close),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if self.at(x, y).is_none() && y < HEAD { Hit::Drag } else { Hit::Client }
    }
}

impl Chooser {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let list = Rect::new(0.0, HEAD, w, h - HEAD - FOOT);
        self.most = (self.rows.len() as f32 * ROW + 8.0 - list.h).max(0.0);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, self.scroll.step(dt, self.most));
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        c.clear(theme::page());
        self.hot.clear();
        c.clipped(list, |c| self.draw_rows(c, list));
        c.fill(Rect::new(0.0, list.y - 1.0, w, 1.0), 0.0, theme::line().fade((self.scroll.x() / 12.0).clamp(0.0, 1.0)));
        c.fill(Rect::new(0.0, list.bottom(), w, 1.0), 0.0, theme::line());

        let close = Rect::around(w - 26.0, 26.0, 32.0, 32.0);
        self.hover(c, close, 9.0, Hot::Close);
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());
        self.text.draw_fit(c, &self.title, TITLE, (EDGE, 34.0), w - 2.0 * EDGE - 24.0, theme::ink());
        self.text.draw_fit(c, &self.about, SMALL, (EDGE, 60.0), w - 2.0 * EDGE, theme::muted());
        self.draw_foot(c, Rect::new(EDGE, list.bottom(), w - 2.0 * EDGE, FOOT));
        moving
    }

    fn draw_rows(&mut self, c: &mut Canvas, list: Rect) {
        for at in 0..self.rows.len() {
            let area = Rect::new(EDGE - 10.0, list.y + 4.0 + at as f32 * ROW - self.scroll.x(), list.w - 2.0 * EDGE + 20.0, ROW - 2.0);
            if area.bottom() < list.y || area.y > list.bottom() {
                continue;
            }
            if at == self.at {
                c.fill(area, 12.0, theme::tint(0.2));
            }
            self.hover(c, area, 12.0, Hot::Row(at));
            // What is hidden by the edges cannot be clicked there.
            if let Some((hot, _)) = self.hot.last_mut() {
                let (top, bottom) = (hot.y.max(list.y), hot.bottom().min(list.bottom()));
                *hot = Rect { y: top, h: bottom - top, ..*hot };
            }
            let place = Rect::around(area.x + 28.0, area.centre().1, PICTURE, PICTURE);
            let glyph = match &self.rows[at] {
                Row::Program(_, _, Some(picture)) => {
                    c.sprite(picture, place, 1.0);
                    ""
                }
                Row::Program(..) => "\u{E7AC}",
                Row::Way(Way::Gmail | Way::Outlook) => "\u{E715}",
                Row::Way(Way::Browser) => "\u{E774}",
                Row::Way(Way::Copy) => "\u{E8C8}",
                Row::Ask => "\u{E897}",
                Row::More => "\u{E70D}",
                Row::Look => "\u{E8B7}",
                Row::Get(_) => "\u{E896}",
            };
            self.text.draw(c, glyph, Style::icon(16.0), place.centre(), Align::Centre, theme::muted());
            self.text.draw_fit(c, self.rows[at].words(), PLAIN, (area.x + 56.0, area.centre().1), area.w - 72.0, theme::ink());
        }
    }

    fn draw_foot(&mut self, c: &mut Canvas, area: Rect) {
        let middle = area.centre().1;
        let button = Rect::new(area.right() - 96.0, middle - 20.0, 96.0, 40.0);
        c.fill(button, 13.0, theme::accent());
        self.hover(c, button, 13.0, Hot::Open);
        let name = match (&self.what, self.rows.get(self.at)) {
            (What::Kind, _) => "Use",
            (_, Some(Row::Way(Way::Copy))) => "Copy",
            _ => "Open",
        };
        self.text.draw(c, name, STRONG, button.centre(), Align::Centre, theme::WHITE);
        if !self.can_keep {
            return;
        }
        let room = Rect::new(area.x - 8.0, middle - 16.0, button.x - area.x - 8.0, 32.0);
        self.hover(c, room, 9.0, Hot::Tick);
        let square = Rect::around(area.x + 9.0, middle, 18.0, 18.0);
        c.fill(square, 5.0, if self.always { theme::accent() } else { theme::raised() });
        match self.always {
            true => _ = self.text.draw(c, "\u{E73E}", Style::icon(11.0), square.centre(), Align::Centre, theme::WHITE),
            false => c.stroke(square, 5.0, 1.0, theme::faint()),
        }
        self.text.draw_fit(c, &format!("Always for {}", self.those), PLAIN, (area.x + 28.0, middle), room.w - 44.0, theme::ink());
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }
}

pub fn show(file: PathBuf) {
    bring(Chooser::for_file(file));
}

/// Does what somebody has chosen for all addresses like this one, or asks.
pub fn show_address(address: Address) {
    match Choice::of(&address.kind) {
        Some(choice) if follow(&address, &choice) => {
            // Nothing else would show that something has happened.
            if choice == Choice::Way(Way::Copy) {
                shell::say("It is copied", &address.essence());
            }
        }
        _ => bring(Chooser::for_address(address)),
    }
}

/// Returns false if it does not work out, as when a program is gone.
fn follow(address: &Address, choice: &Choice) -> bool {
    match choice {
        Choice::Way(Way::Copy) => {
            kit::input::copy(&address.essence());
            true
        }
        Choice::Way(way) => address.page(*way).is_some_and(|page| openers::hand_over(&page, None)),
        Choice::Class(class) => openers::hand_over(&address.whole, Some(class)),
        Choice::File(file) => openers::start(file.as_ref(), &address.whole),
    }
}

/// Asks what opens all files of a kind, such as ".mp4", or all addresses that begin with "mailto".
pub fn show_for_kind(kind: String) {
    bring(Chooser::for_kind(kind));
}

fn bring(chooser: Chooser) {
    let title = chooser.title.clone();
    let Ok(win) = Win::small(&title, WIDE, TALL, None, Box::new(chooser)) else { return };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
    shell::finish_opening();
}

/// How it looks, for checks.
pub fn shot(of: &str, out: &str) {
    let mut chooser = match Address::read(of) {
        Some(address) => Chooser::for_address(address),
        None if of.starts_with('.') => Chooser::for_kind(of.into()),
        None => Chooser::for_file(of.into()),
    };
    let mut c = kit::scale::at(1.0, || Canvas::new(WIDE, TALL));
    (0..20).for_each(|_| _ = chooser.draw(&mut c, 0.05));
    c.save(out).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_known_by_what_is_inside() {
        assert_eq!(inside(b"PK\x03\x04rest"), Some(("a zip archive", ".zip")));
        assert_eq!(inside(b"\0\0\0\x18ftypmp42"), Some(("a film", ".mp4")));
        assert_eq!(inside("plain wörds".as_bytes()), Some(("text", ".txt")));
        assert_eq!(inside(&"wö".as_bytes()[..2]), Some(("text", ".txt")));
        assert_eq!((inside(b""), inside(b"\x01\x00\x02\xFF"), inside(b"\xFF\xFE\xFD")), (None, None, None));
        assert!(inside(b"MZ\x90").is_some_and(|(words, like)| words.starts_with("a program") && like.is_empty()));
    }
}
