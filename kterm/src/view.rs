//! The window: its tabs and shells, and what keys and the mouse do to them.

use crate::backdrop::{self, Backdrop};
use crate::desk;
use crate::glyphs::Glyphs;
use crate::keys::{self, Action, Combo, Keys};
use crate::look::{self, Behind, Book, Kind, Look, READY};
use crate::moving::{Air, BEAT};
use crate::native;
use crate::pane::{self, Pane, Scene, State};
use crate::panel::{self, Panel};
use crate::session::{self, NEWS};
use crate::shells::{self, Shell};
use crate::tree::{beside, Divider, Node};
use alacritty_terminal::grid::Scroll;
use kit::menu::{self, Entry};
use kit::window::{point_with, Pointer};
use kit::{Button, Canvas, Event, Glass, Hit, Rect, Spring, Text, View, Win};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

mod head;

/// A picture for the background was read.
const PICTURE: u32 = WM_APP + 2;

const WAKE: usize = 1;
const SAVE: usize = 2;
const PULL: usize = 3;
/// Shells can write faster than anybody can look, so the window follows at this pace.
const PACE: Duration = Duration::from_millis(12);
const NOTE: Duration = Duration::from_millis(1100);
const STEP: f32 = 0.04;

struct Tab {
    tree: Node,
    panes: Vec<Pane>,
    /// The pane that the keyboard writes into.
    focus: usize,
    /// Only that one is shown.
    alone: bool,
    /// Something was written while another tab was open.
    news: bool,
    x: Spring,
    wide: Spring,
    is_new: bool,
}

impl Tab {
    fn pane(&self) -> &Pane {
        self.panes.iter().find(|pane| pane.id == self.focus).unwrap_or(&self.panes[0])
    }

    fn pane_mut(&mut self) -> &mut Pane {
        let at = self.panes.iter().position(|pane| pane.id == self.focus).unwrap_or(0);
        &mut self.panes[at]
    }

    fn areas(&self, body: Rect) -> (Vec<(usize, Rect)>, Vec<Divider>) {
        if self.alone { (vec![(self.focus, body)], Vec::new()) } else { self.tree.areas(body) }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Tab(usize),
    Shut(usize),
    New,
    Shells,
    Settings,
    Minimise,
    Maximise,
    Close,
    Divider(usize),
    What,
    Before,
    Next,
    Leave,
    Yes,
    No,
    /// Takes clicks so that nothing below gets them.
    Card,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Closing {
    Pane(usize),
    Tab(usize),
    Others(usize),
    Window,
}

enum Question {
    Close(Closing, String),
    Paste(String),
}

enum Held {
    Tab { at: usize, from: f32, grip: f32, moves: bool },
    Divider(Divider),
    Panel,
    Pane(usize),
}

pub struct Term {
    book: Book,
    /// When the settings were written last, as far as this window knows.
    stamp: Option<SystemTime>,
    unsaved: bool,
    shells: Vec<Shell>,
    keys: Keys,
    tabs: Vec<Tab>,
    at: usize,
    ids: usize,
    fonts: Vec<Glyphs>,
    text: Text,
    backdrop: Backdrop,
    air: Air,
    panel: Panel,
    zoom: f32,
    /// The background is hidden for now.
    bare: bool,
    worn: usize,
    finding: bool,
    question: Option<(Question, Spring)>,
    note: Option<(String, Instant, Spring)>,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    pressed: Option<Hot>,
    held: Option<Held>,
    dividers: Vec<Divider>,
    mouse: (f32, f32),
    /// The pointer is hidden until it moves.
    hides: bool,
    clicks: (Instant, u32, (f32, f32)),
    active: bool,
    maximised: bool,
    full: Option<kit::window::Before>,
    drawn: Instant,
    /// When the shells were last listened to.
    heard: Instant,
    /// They said more since, and it is not the time to look yet.
    late: bool,
    dressed: Option<(Glass, bool)>,
    called: String,
    caret: Option<(i32, i32, i32)>,
    suite: (bool, u32),
    shift: Option<(usize, f32)>,
}

fn stamp() -> Option<SystemTime> {
    std::fs::metadata(Book::path()).and_then(|about| about.modified()).ok()
}

fn suite() -> (bool, u32) {
    (kit::theme::is_dark(), kit::theme::accent().premultiply(1.0))
}

fn held_keys() -> (bool, bool, bool) {
    let down = kit::window::key_down;
    (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU))
}

/// The held keys the way programs in a shell hear about them.
fn for_mouse() -> u8 {
    let (ctrl, shift, alt) = held_keys();
    shift as u8 * 4 | alt as u8 * 8 | ctrl as u8 * 16
}

/// A path the way every shell takes it.
pub fn quoted(word: &str) -> String {
    if cfg!(windows) {
        return if word.contains([' ', '&', '(', ')', '\'', ';', ',']) { format!("\"{word}\"") } else { word.into() };
    }
    let is_plain = |c: char| c.is_alphanumeric() || "/._-+,:@%=".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) { word.into() } else { format!("'{}'", word.replace('\'', r"'\''")) }
}

impl Term {
    pub fn new(book: Book) -> Self {
        let now = Instant::now();
        let (shells, keys) = (shells::all(&book), Keys::new(&book.keys));
        Self {
            stamp: stamp(),
            unsaved: false,
            shells,
            keys,
            tabs: Vec::new(),
            at: 0,
            ids: 0,
            fonts: Vec::new(),
            text: Text::new(),
            backdrop: Backdrop::default(),
            air: Air::default(),
            panel: Panel::default(),
            zoom: 0.0,
            bare: false,
            worn: 0,
            finding: false,
            question: None,
            note: None,
            hot: Vec::new(),
            over: None,
            pressed: None,
            held: None,
            dividers: Vec::new(),
            mouse: (0.0, 0.0),
            hides: false,
            clicks: (now, 0, (0.0, 0.0)),
            active: true,
            maximised: false,
            full: None,
            drawn: now,
            heard: now,
            late: false,
            dressed: None,
            called: String::new(),
            caret: None,
            suite: suite(),
            shift: None,
            book,
        }
    }

    fn tab(&self) -> &Tab {
        &self.tabs[self.at]
    }

    fn pane(&mut self) -> &mut Pane {
        self.tabs[self.at].pane_mut()
    }

    fn find_pane(&mut self, id: usize) -> Option<&mut Pane> {
        self.tabs.iter_mut().flat_map(|tab| &mut tab.panes).find(|pane| pane.id == id)
    }

    /// How large the window has to be for the rows and columns that are asked for.
    pub fn wanted(&mut self) -> (i32, i32) {
        const FRAME: i32 = 16;
        let look = self.book.look(&self.tab().pane().shell.name);
        let cell = pane::font(&mut self.fonts, &look, 0.0).cell;
        let counted = |count: usize, long: i32| ((count as i32 * long) as f32 / kit::scale::now()).ceil() as i32;
        let (columns, rows) = look.cells;
        (counted(columns, cell.w) + look.edge as i32 * 2 + FRAME, counted(rows, cell.h) + (look.header + look.edge * 0.8) as i32 + FRAME / 2)
    }

    // ---- shells, tabs and panes ----

    /// The shell with a name, or the usual one.
    pub fn shell(&self, name: Option<&str>) -> Shell {
        let wanted = name.and_then(|name| self.shells.iter().find(|shell| shell.name.eq_ignore_ascii_case(name)));
        let own = || Shell { name: "Command Prompt".into(), command: "cmd.exe".into(), folder: String::new() };
        wanted.or(self.shells.get(shells::usual(&self.book, &self.shells))).cloned().unwrap_or_else(own)
    }

    fn folder_for(&self, shell: &Shell) -> Option<String> {
        let here = self.tabs.get(self.at).map(Tab::pane).filter(|pane| pane.look.stay).and_then(|pane| pane.folder.clone());
        let usual = Some(shells::expand(self.book.value("", "folder"))).filter(|folder| !folder.is_empty() && shell.folder.is_empty());
        here.or(usual)
    }

    fn new_pane(&mut self, shell: Shell, folder: Option<String>) -> Pane {
        self.ids += 1;
        let look = Rc::new(self.book.look(&shell.name));
        Pane::new(self.ids, shell, folder, look)
    }

    pub fn open(&mut self, shell: Shell, folder: Option<String>, command: Option<String>) {
        let folder = folder.or_else(|| self.folder_for(&shell));
        let mut pane = self.new_pane(shell, folder);
        pane.command = command;
        let id = pane.id;
        let tab = Tab { tree: Node::Pane(id), panes: vec![pane], focus: id, alone: false, news: false, x: Spring::default(), wide: Spring::default(), is_new: true };
        let at = if self.tabs.is_empty() { 0 } else { self.at + 1 };
        self.tabs.insert(at, tab);
        self.go(at);
    }

    fn go(&mut self, at: usize) {
        self.at = at.min(self.tabs.len().saturating_sub(1));
        self.finding = false;
        if let Some(tab) = self.tabs.get_mut(self.at) {
            tab.news = false;
        }
    }

    fn split(&mut self, down: bool) {
        let shell = self.tab().pane().shell.clone();
        let folder = self.tab().pane().folder.clone();
        let pane = self.new_pane(shell, folder);
        let id = pane.id;
        let tab = &mut self.tabs[self.at];
        tab.tree.split(tab.focus, id, down);
        tab.panes.push(pane);
        (tab.focus, tab.alone) = (id, false);
        self.finding = false;
    }

    /// Closes a pane without asking, and with the last one its tab and the window.
    fn remove(&mut self, id: usize) {
        let Some(at) = self.tabs.iter().position(|tab| tab.panes.iter().any(|pane| pane.id == id)) else { return };
        let tab = &mut self.tabs[at];
        let ids = tab.tree.panes();
        let place = ids.iter().position(|known| *known == id).unwrap_or(0);
        match std::mem::replace(&mut tab.tree, Node::Pane(id)).without(id) {
            Some(rest) => {
                tab.tree = rest;
                tab.panes.retain(|pane| pane.id != id);
                if tab.focus == id {
                    let left = tab.tree.panes();
                    tab.focus = left[place.saturating_sub(1).min(left.len() - 1)];
                    tab.alone = false;
                    self.finding &= at != self.at;
                }
            }
            None if self.tabs.len() == 1 => self.leave(),
            None => {
                self.tabs.remove(at);
                self.go(if at < self.at { self.at - 1 } else { self.at });
            }
        }
        self.held = None;
    }

    fn leave(&mut self) {
        self.save();
        kit::window::quit();
    }

    fn meant(&self, what: Closing) -> Vec<&Pane> {
        let all = self.tabs.iter().enumerate();
        all.flat_map(|(at, tab)| tab.panes.iter().map(move |pane| (at, pane))).filter(|(at, pane)| match what {
            Closing::Pane(id) => pane.id == id,
            Closing::Tab(tab) => *at == tab,
            Closing::Others(tab) => *at != tab,
            Closing::Window => true,
        }).map(|(_, pane)| pane).collect()
    }

    /// Closes something, after a question if programs still run in it.
    fn close(&mut self, what: Closing) {
        let asks = self.meant(what).into_iter().filter(|pane| pane.look.ask_to_close && pane.state == State::Runs);
        let mut busy: Vec<String> = asks.filter_map(|pane| native::desk::busy(pane.session.as_ref()?.pty.id)).collect();
        busy.dedup();
        if busy.is_empty() {
            return self.close_now(what);
        }
        let more = busy.len().saturating_sub(2);
        let mut names = busy[..busy.len().min(2)].join(if more > 0 { ", " } else { " and " });
        if more > 0 {
            names += &format!(" and {more} more");
        }
        self.question = Some((Question::Close(what, names), Spring { x: 0.0, v: 0.0, to: 1.0 }));
    }

    fn close_now(&mut self, what: Closing) {
        if what == Closing::Window {
            return self.leave();
        }
        let ids: Vec<usize> = self.meant(what).iter().map(|pane| pane.id).collect();
        ids.into_iter().for_each(|id| self.remove(id));
    }

    // ---- settings ----

    /// Something in the settings is different now.
    fn changed(&mut self, win: Win) {
        self.panel.bring_scheme(&mut self.book);
        self.dress();
        self.unsaved = true;
        win.timer(SAVE, 400, 100);
    }

    fn dress(&mut self) {
        self.shells = shells::all(&self.book);
        self.keys = Keys::new(&self.book.keys);
        for pane in self.tabs.iter_mut().flat_map(|tab| &mut tab.panes) {
            let look = self.book.look(&pane.shell.name);
            if *pane.look != look {
                pane.restyle(Rc::new(look));
            }
        }
    }

    fn save(&mut self) {
        if std::mem::take(&mut self.unsaved) {
            self.book.save();
            self.stamp = stamp();
        }
    }

    /// Follows what another window or an editor wrote into the settings.
    fn look_again(&mut self) {
        let now = stamp();
        if self.unsaved || now == self.stamp {
            return;
        }
        self.stamp = now;
        if let Some(book) = Book::load() {
            self.book = book;
            self.dress();
        }
    }

    fn say(&mut self, words: impl Into<String>) {
        let seen = self.note.take().map_or(0.0, |(_, _, seen)| seen.x);
        self.note = Some((words.into(), Instant::now(), Spring { x: seen, v: 0.0, to: 1.0 }));
    }

    fn zoom_by(&mut self, by: f32) {
        let size = self.pane().look.kind.size * 72.0 / 96.0;
        let to = if by == 0.0 { size } else { (size + (self.zoom + by) * 0.75).clamp(5.0, 60.0) };
        self.zoom = ((to - size) / 0.75).round();
        self.say(format!("{:.1} pt", size + self.zoom * 0.75).replace(".0", ""));
    }

    fn wear_next(&mut self, win: Win) {
        self.worn = (self.worn + 1) % READY.len();
        let (name, values) = READY[self.worn];
        self.book.wear("", values.iter().copied());
        self.changed(win);
        self.say(name);
    }

    fn follow(&mut self, win: Win, wish: panel::Wish) {
        use panel::Wish::*;
        match wish {
            Nothing => {}
            Changed => self.changed(win),
            Close => self.panel.hide(),
            Scope => {
                let mut names: Vec<Entry> = vec![("Every shell", self.panel.scope.is_empty()), ("", false)];
                names.extend(self.shells.iter().map(|shell| (shell.name.as_str(), shell.name == self.panel.scope)));
                match self.menu(win, &names) {
                    Some(0) => self.panel.scope.clear(),
                    Some(at) => self.panel.scope = self.shells[at - 2].name.clone(),
                    None => {}
                }
            }
            Choice(name) => {
                let Some(look::Field { kind: Kind::Choice(options), .. }) = look::about(name) else { return };
                let now = self.book.value(&self.panel.scope, name);
                let entries: Vec<Entry> = options.iter().map(|option| (*option, option.eq_ignore_ascii_case(now))).collect();
                if let Some(at) = self.menu(win, &entries) {
                    let scope = self.panel.scope.clone();
                    self.book.set(&scope, name, options[at]);
                    self.changed(win);
                }
            }
            Picture { folder } => {
                let near = PathBuf::from(self.book.value(&self.panel.scope, "picture"));
                if let Some(path) = desk::choose_picture(win, folder, Some(&near).filter(|near| near.exists()).map(PathBuf::as_path)) {
                    self.hang(win, &path);
                }
            }
            ShellMenu(at) => self.shell_menu(win, at),
        }
    }

    /// Puts a picture behind the letters.
    fn hang(&mut self, win: Win, path: &std::path::Path) {
        let scope = self.panel.scope.clone();
        self.book.set(&scope, "behind", "picture");
        self.book.set(&scope, "picture", &path.to_string_lossy());
        self.bare = false;
        self.changed(win);
    }

    fn shell_menu(&mut self, win: Win, at: usize) {
        let Some(shell) = self.shells.get(at).cloned() else { return };
        let is_usual = shells::usual(&self.book, &self.shells) == at;
        match self.menu(win, &[("Open", false), ("Opens first", is_usual), ("Change…", false), ("Its own look…", false), ("", false), ("Hide", false)]) {
            Some(0) => self.open(shell, None, None),
            Some(1) => {
                self.book.set("", "shell", &shell.name);
                self.changed(win);
            }
            Some(2) => self.panel.change_shell(&shell),
            Some(3) => {
                self.panel.scope = shell.name;
                self.panel.go(panel::Page::Looks);
            }
            Some(5) => {
                self.book.set(&shell.name, "hidden", "yes");
                self.changed(win);
            }
            _ => {}
        }
    }

    // ---- menus ----

    fn menu(&self, win: Win, entries: &[Entry]) -> Option<usize> {
        menu::menu(win, kit::window::pointer(), entries)
    }

    fn list_shells(&mut self, win: Win) {
        let settings = format!("Settings\t{}", self.keys.of(Action::Settings));
        let mut entries: Vec<Entry> = self.shells.iter().map(|shell| (shell.name.as_str(), false)).collect();
        entries.extend([("", false), (settings.as_str(), false)]);
        match self.menu(win, &entries) {
            Some(at) if at < self.shells.len() => self.open(self.shells[at].clone(), None, None),
            Some(_) => self.panel.show(),
            None => {}
        }
    }

    fn tab_menu(&mut self, win: Win, at: usize) {
        let more = self.tabs.len() > 1;
        let mut entries: Vec<Entry> = vec![("Same again", false), ("Split to the right", false), ("Split downwards", false), ("", false), ("Close", false)];
        if more {
            entries.push(("Close the others", false));
        }
        let picked = self.menu(win, &entries);
        self.go(at);
        match picked {
            Some(0) => {
                let pane = self.tab().pane();
                let (shell, folder) = (pane.shell.clone(), pane.folder.clone());
                self.open(shell, folder, None);
            }
            Some(way @ (1 | 2)) => self.split(way == 2),
            Some(4) => self.close(Closing::Tab(at)),
            Some(5) => self.close(Closing::Others(at)),
            _ => {}
        }
    }

    fn pane_menu(&mut self, win: Win) {
        use Action::*;
        let link = self.pane().link.as_ref().map(|(_, address)| address.clone());
        let is_split = self.tab().panes.len() > 1;
        let named = |name: &str, action: Action| format!("{name}\t{}", self.keys.of(action));
        let mut all: Vec<(String, bool, Option<Action>)> = Vec::new();
        let mut add = |name: &str, action: Action, on: bool| all.push((named(name, action), on, Some(action)));
        add("Copy", Copy, false);
        add("Paste", Paste, false);
        add("Choose all", ChooseAll, false);
        add("Find", Find, false);
        add("Clear", Clear, false);
        add("Split to the right", SplitRight, false);
        add("Split downwards", SplitDown, false);
        if is_split {
            add("Only this one", Zoom, self.tab().alone);
        }
        add("Close", CloseTab, false);
        add("Settings", Settings, false);
        for at in [all.len() - 1, 5] {
            all.insert(at, (String::new(), false, None));
        }
        let first = if link.is_some() { 3 } else { 0 };
        if link.is_some() {
            all.splice(0..0, ["Open the link", "Copy the link", ""].map(|name| (name.to_string(), false, None)));
        }
        let entries: Vec<Entry> = all.iter().map(|(name, on, _)| (name.as_str(), *on)).collect();
        match (self.menu(win, &entries), link) {
            (Some(0), Some(link)) => desk::open_link(&link),
            (Some(1), Some(link)) => kit::input::copy(&link),
            (Some(at), _) if at >= first => all[at].2.into_iter().for_each(|action| self.act(win, action)),
            _ => {}
        }
    }

    // ---- keys ----

    fn act(&mut self, win: Win, action: Action) {
        use Action::*;
        let rows = |pane: &Pane| pane.session.as_ref().map_or(20, |session| session.size.1 as i32);
        match action {
            NewTab => self.open(self.shell(None), None, None),
            NewWindow => match self.pane().folder.clone().filter(|folder| std::path::Path::new(folder).is_dir()) {
                Some(folder) => desk::another(&["-d", &folder]),
                None => desk::another(&[]),
            },
            CloseTab => self.close(Closing::Pane(self.tab().focus)),
            NextTab => self.go((self.at + 1) % self.tabs.len()),
            LastTab => self.go((self.at + self.tabs.len() - 1) % self.tabs.len()),
            SplitRight => self.split(false),
            SplitDown => self.split(true),
            GoLeft => self.beside(win, (-1.0, 0.0)),
            GoRight => self.beside(win, (1.0, 0.0)),
            GoUp => self.beside(win, (0.0, -1.0)),
            GoDown => self.beside(win, (0.0, 1.0)),
            Wider | Narrower | Taller | Lower => {
                let (down, by) = (matches!(action, Taller | Lower), if matches!(action, Wider | Taller) { STEP } else { -STEP });
                let tab = &mut self.tabs[self.at];
                tab.tree.grow(tab.focus, down, by);
            }
            Zoom => {
                let tab = &mut self.tabs[self.at];
                tab.alone = !tab.alone && tab.panes.len() > 1;
            }
            Copy => {
                if let Some(text) = self.pane().selected() {
                    kit::input::copy(&text);
                    self.pane().unselect();
                    self.say("Copied");
                }
            }
            Paste => self.paste(),
            ChooseAll => self.pane().select_all(),
            Find => {
                self.pane().find();
                self.finding = true;
            }
            Clear => self.pane().clear(),
            Bigger => self.zoom_by(1.0),
            Smaller => self.zoom_by(-1.0),
            UsualSize => self.zoom_by(0.0),
            LineUp => self.pane().scroll(Scroll::Delta(1)),
            LineDown => self.pane().scroll(Scroll::Delta(-1)),
            PageUp => {
                let by = rows(self.pane());
                self.pane().scroll(Scroll::Delta(by - 1));
            }
            PageDown => {
                let by = rows(self.pane());
                self.pane().scroll(Scroll::Delta(1 - by));
            }
            ToTop => self.pane().scroll(Scroll::Top),
            ToEnd => self.pane().scroll(Scroll::Bottom),
            FullScreen => match self.full.take() {
                Some(before) => win.leave_screen(&before),
                None => self.full = Some(win.fill_screen()),
            },
            NextLook => self.wear_next(win),
            HideBackground => self.bare = !self.bare,
            Settings if self.panel.open => self.panel.hide(),
            Settings => self.panel.show(),
        }
    }

    fn beside(&mut self, win: Win, way: (f32, f32)) {
        let body = self.body(win.size());
        let tab = &mut self.tabs[self.at];
        if let Some(id) = beside(&tab.areas(body).0, tab.focus, way) {
            tab.focus = id;
            self.finding = false;
        }
    }

    fn paste(&mut self) {
        let Some(text) = kit::input::paste().filter(|text| !text.is_empty()) else { return };
        let is_wrapped = self.pane().mode().contains(alacritty_terminal::term::TermMode::BRACKETED_PASTE);
        // Each line would run at once. Shells that put a frame around pasted text wait for Enter.
        if self.pane().look.ask_to_paste && !is_wrapped && text.trim_end().contains('\n') {
            self.question = Some((Question::Paste(text), Spring { x: 0.0, v: 0.0, to: 1.0 }));
        } else {
            self.pane().paste(&text);
        }
    }

    fn answer(&mut self, yes: bool) {
        match self.question.take() {
            Some((Question::Close(what, _), _)) if yes => self.close_now(what),
            Some((Question::Paste(text), _)) if yes => self.pane().paste(&text),
            _ => {}
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let (ctrl, shift, alt) = held_keys();
        self.press(win, key, ctrl, shift, alt);
    }

    fn press(&mut self, win: Win, key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) {
        if keys::is_held(key) {
            return;
        }
        let combo = Combo { ctrl, shift, alt, key };
        if self.question.is_some() {
            match key {
                VK_RETURN => self.answer(true),
                VK_ESCAPE => self.answer(false),
                _ => {}
            }
            return;
        }
        if self.panel.listens() {
            let wish = self.panel.key(&mut self.book, combo);
            return self.follow(win, wish);
        }
        if let Some(action) = self.keys.action(combo) {
            return self.act(win, action);
        }
        if self.panel.open && key == VK_ESCAPE && self.panel.has(self.mouse.0, self.mouse.1) {
            return self.panel.hide();
        }
        if self.finding {
            return self.finder_key(key, shift, ctrl);
        }
        if !matches!(self.pane().state, State::Runs | State::Waits) {
            if key == VK_RETURN {
                self.pane().again();
            }
            return;
        }
        match key {
            VK_C if ctrl && !alt && self.pane().selected().is_some() => return self.act(win, Action::Copy),
            VK_V if ctrl && !alt && self.pane().session.as_ref().is_some_and(|session| native::desk::pastes(session.pty.id)) => return self.paste(),
            VK_INSERT if shift && !ctrl => return self.paste(),
            VK_INSERT if ctrl && !shift => return self.act(win, Action::Copy),
            _ => {}
        }
        let unit = keys::letter(key);
        if keys::is_text(key, unit, ctrl, alt) {
            return;
        }
        let told = keys::told(key, unit, (ctrl, shift, alt), self.pane().mode());
        if !told.is_empty() {
            self.pane().type_in(told, key == VK_RETURN);
        }
    }

    fn finder_key(&mut self, key: VIRTUAL_KEY, shift: bool, ctrl: bool) {
        let pane = self.tabs[self.at].pane_mut();
        match key {
            VK_ESCAPE => {
                pane.finder = None;
                self.finding = false;
            }
            VK_RETURN | VK_F3 => pane.next(!shift),
            VK_UP => pane.next(true),
            VK_DOWN => pane.next(false),
            VK_F if ctrl => {}
            _ => {
                if let Some(finder) = &mut pane.finder {
                    finder.what.key(key.0);
                    pane.search();
                }
            }
        }
    }

    fn letter(&mut self, win: Win, c: char) {
        if self.question.is_some() {
            return;
        }
        if self.panel.listens() {
            let wish = self.panel.char(&mut self.book, c);
            return self.follow(win, wish);
        }
        if c.is_control() {
            return;
        }
        if self.finding {
            let pane = self.pane();
            if let Some(finder) = &mut pane.finder {
                finder.what.char(c);
                pane.search();
            }
        } else if self.pane().state == State::Runs {
            if self.pane().look.hide_pointer {
                self.hides = true;
                point_with(Pointer::Hidden);
            }
            self.pane().type_in(keys::typed(c), true);
        }
    }

    // ---- the mouse ----

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn pane_at(&mut self, x: f32, y: f32) -> Option<&mut Pane> {
        let tab = self.tabs.get_mut(self.at)?;
        let (alone, focus) = (tab.alone, tab.focus);
        tab.panes.iter_mut().find(|pane| pane.area.has(x, y) && (!alone || pane.id == focus))
    }

    fn down(&mut self, win: Win, button: Button, x: f32, y: f32) {
        self.mouse = (x, y);
        let hot = self.at(x, y);
        if button == Button::Left {
            win.capture(true);
        }
        if self.question.is_some() || matches!(hot, Some(Hot::Yes | Hot::No)) {
            self.pressed = hot;
            return;
        }
        if self.panel.has(x, y) {
            if button == Button::Left {
                self.held = Some(Held::Panel);
                let wish = self.panel.down(&mut self.book, &mut self.text, x, y);
                // What opens now takes the end of this click with it.
                if !matches!(wish, panel::Wish::Nothing | panel::Wish::Changed | panel::Wish::Close) {
                    win.capture(false);
                    self.held = None;
                    self.panel.up();
                }
                self.follow(win, wish);
            }
            return;
        }
        match hot {
            Some(Hot::Tab(at)) if button == Button::Left => {
                self.go(at);
                self.held = Some(Held::Tab { at, from: x, grip: x - self.tabs[at].x.x, moves: false });
            }
            Some(Hot::Tab(at) | Hot::Shut(at)) if button == Button::Middle => self.close(Closing::Tab(at)),
            Some(Hot::Divider(at)) if button == Button::Left => self.held = self.dividers.get(at).cloned().map(Held::Divider),
            Some(Hot::What) => {
                self.finding = true;
                let left = self.hot.iter().find(|(_, hot)| *hot == Hot::What).map_or(0.0, |(area, _)| area.x + 12.0);
                let Self { tabs, text, .. } = self;
                if let Some(finder) = &mut tabs[self.at].pane_mut().finder {
                    finder.what.click(text, head::PLAIN, left, x);
                }
            }
            Some(hot) => self.pressed = (button == Button::Left).then_some(hot),
            None => self.down_in_pane(win, button, x, y),
        }
    }

    fn down_in_pane(&mut self, _win: Win, button: Button, x: f32, y: f32) {
        let now = Instant::now();
        let Some(id) = self.pane_at(x, y).map(|pane| pane.id) else { return };
        let keys = for_mouse();
        if self.tabs[self.at].focus != id {
            self.tabs[self.at].focus = id;
        }
        self.finding = false;
        if button == Button::Left {
            if let Some((_, address)) = self.pane().link.clone().filter(|_| keys & 16 != 0) {
                return desk::open_link(&address);
            }
            let (last, count, (px, py)) = self.clicks;
            let again = now - last < kit::window::double_click() && (x - px).abs() < 5.0 && (y - py).abs() < 5.0;
            self.clicks = (now, if again { count % 3 + 1 } else { 1 }, (x, y));
        }
        let count = self.clicks.1;
        self.pane().down(button, x, y, count, keys);
        if self.pane().holds() {
            self.held = Some(Held::Pane(id));
        } else if button == Button::Middle {
            self.paste();
        }
    }

    fn up(&mut self, win: Win, button: Button, x: f32, y: f32) {
        if button == Button::Left {
            win.capture(false);
        }
        win.stop_timer(PULL);
        let (hot, pressed) = (self.at(x, y), self.pressed.take());
        match self.held.take() {
            Some(Held::Panel) => return self.panel.up(),
            Some(Held::Tab { .. } | Held::Divider(_)) => {
                self.shift = None;
                return;
            }
            Some(Held::Pane(id)) => {
                let keys = for_mouse();
                let Some(pane) = self.find_pane(id) else { return };
                if pane.up(button, x, y, keys) && pane.look.copy_at_once {
                    pane.selected().iter().for_each(|text| kit::input::copy(text));
                }
                return;
            }
            None => {}
        }
        if button == Button::Right && self.question.is_none() && !self.panel.has(x, y) {
            return match hot {
                Some(Hot::Tab(at) | Hot::Shut(at)) => self.tab_menu(win, at),
                Some(_) => {}
                None if self.pane_at(x, y).is_none() => {}
                None if self.pane().look.right_pastes => match self.pane().selected() {
                    Some(_) => self.act(win, Action::Copy),
                    None => self.paste(),
                },
                None => self.pane_menu(win),
            };
        }
        let Some(hot) = hot.filter(|hot| pressed == Some(*hot)) else { return };
        match hot {
            Hot::Shut(at) => self.close(Closing::Tab(at)),
            Hot::New => self.open(self.shell(None), None, None),
            Hot::Shells => self.list_shells(win),
            Hot::Settings => self.act(win, Action::Settings),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.close(Closing::Window),
            Hot::Before => self.pane().next(true),
            Hot::Next => self.pane().next(false),
            Hot::Leave => {
                self.pane().finder = None;
                self.finding = false;
            }
            Hot::Yes => self.answer(true),
            Hot::No => self.answer(false),
            _ => {}
        }
    }

    /// Returns whether something looks different now.
    fn moved(&mut self, win: Win, x: f32, y: f32) -> bool {
        self.mouse = (x, y);
        let keys = for_mouse();
        match &mut self.held {
            Some(Held::Panel) => {
                let wish = self.panel.moved(&mut self.book, x, y);
                self.follow(win, wish);
                return true;
            }
            Some(Held::Tab { at, from, grip, moves }) => {
                *moves |= (x - *from).abs() > 5.0;
                if *moves {
                    let (at, x) = (*at, x - *grip);
                    self.drag_tab(at, x);
                }
                return true;
            }
            Some(Held::Divider(line)) => {
                self.tabs[self.at].tree.set(&line.path, line.part(x, y));
                return true;
            }
            Some(Held::Pane(id)) => {
                let id = *id;
                win.timer(PULL, 30, 0);
                return self.find_pane(id).is_some_and(|pane| pane.moved(x, y, keys));
            }
            None => {}
        }
        if self.question.is_none() && self.panel.has(x, y) {
            let wish = self.panel.moved(&mut self.book, x, y);
            self.follow(win, wish);
            self.over = None;
            return true;
        }
        self.panel.left();
        let over = self.at(x, y);
        let mut changed = std::mem::replace(&mut self.over, over) != over;
        let free = over.is_none() && self.question.is_none();
        for pane in &mut self.tabs[self.at].panes {
            if free && pane.area.has(x, y) {
                changed |= pane.moved(x, y, keys);
            } else {
                pane.left();
            }
        }
        changed
    }

    /// A tab follows the mouse, and the others make room for it.
    fn drag_tab(&mut self, at: usize, x: f32) {
        self.shift = Some((at, x));
        let centre = x + self.tabs[at].wide.x / 2.0;
        let over = |tab: &Tab| (tab.x.to..tab.x.to + tab.wide.x).contains(&centre);
        let Some(to) = self.tabs.iter().position(over).filter(|to| *to != at) else { return };
        let tab = self.tabs.remove(at);
        self.tabs.insert(to, tab);
        self.at = to;
        self.shift = Some((to, x));
        if let Some(Held::Tab { at, .. }) = &mut self.held {
            *at = to;
        }
    }

    fn wheel(&mut self, by: f32) {
        let ((x, y), (ctrl, ..)) = (self.mouse, held_keys());
        if self.question.is_some() {
            return;
        }
        if self.panel.has(x, y) {
            return self.panel.wheel(by);
        }
        if ctrl {
            return self.zoom_by(by.signum());
        }
        let keys = for_mouse();
        if let Some(pane) = self.pane_at(x, y) {
            return pane.wheel(by, x, y, keys);
        }
        if self.tabs.len() > 1 {
            self.go(if by > 0.0 { self.at.saturating_sub(1) } else { self.at + 1 });
        }
    }

    // ---- what comes from the shells ----

    /// Returns whether there is something new to be seen.
    fn listen(&mut self) -> bool {
        (self.heard, self.late) = (Instant::now(), false);
        let (at, mut seen, mut over) = (self.at, false, Vec::new());
        let mut heard = Vec::new();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            for pane in &mut tab.panes {
                let (wishes, wrote) = pane.news();
                seen |= (wrote || !wishes.is_empty()) && i == at;
                if wrote && i != at && !tab.news {
                    (tab.news, seen) = (true, true);
                }
                for wish in wishes {
                    match wish {
                        session::Wish::Copy(text) => heard.push(text),
                        session::Wish::Bell => match pane.look.bell {
                            "flash" => pane.flash.x = 1.0,
                            "sound" => native::desk::ring(),
                            _ => {}
                        },
                        session::Wish::Ended(code) if pane.leaves(code) => over.push(pane.id),
                        _ => {}
                    }
                }
            }
        }
        heard.iter().for_each(|text| kit::input::copy(text));
        seen |= !over.is_empty();
        over.into_iter().for_each(|id| self.remove(id));
        seen
    }

    fn body(&self, (w, h): (f32, f32)) -> Rect {
        let header = self.tab().pane().look.header;
        Rect::new(0.0, header, w, (h - header).max(1.0))
    }

    fn drop_files(&mut self, win: Win, handle: usize) {
        let files = menu::dropped(handle);
        match &files[..] {
            [picture] if self.panel.open && (picture.is_dir() || backdrop::is_picture(picture)) => self.hang(win, &picture.clone()),
            [] => {}
            _ => {
                let all: Vec<String> = files.iter().map(|path| quoted(&path.to_string_lossy())).collect();
                self.pane().paste(&all.join(" "));
            }
        }
    }
}

impl View for Term {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, ..) => {
                let wait = PACE.saturating_sub(self.heard.elapsed());
                if !wait.is_zero() {
                    self.late = true;
                    return win.timer(WAKE, wait.as_millis() as u32 + 1, 0);
                }
                if !self.listen() {
                    return;
                }
            }
            Event::Timer(WAKE) => {
                win.stop_timer(WAKE);
                self.listen();
            }
            Event::User(PICTURE, ..) => {}
            Event::User(WM_ENDSESSION, ..) => return self.save(),
            Event::User(..) => return,
            Event::Timer(SAVE) => {
                win.stop_timer(SAVE);
                return self.save();
            }
            Event::Timer(PULL) => {
                let (x, y) = self.mouse;
                let id = if let Some(Held::Pane(id)) = self.held { id } else { return win.stop_timer(PULL) };
                if !self.find_pane(id).is_some_and(|pane| pane.pull(x, y)) {
                    return win.stop_timer(PULL);
                }
            }
            Event::Active(on) => {
                self.active = on;
                if on {
                    self.look_again();
                } else {
                    self.save();
                }
            }
            Event::Move(x, y) => {
                self.hides &= self.mouse == (x, y);
                if !self.moved(win, x, y) {
                    return;
                }
            }
            Event::Leave => {
                self.over = None;
                self.panel.left();
                self.tabs.iter_mut().flat_map(|tab| &mut tab.panes).for_each(Pane::left);
            }
            Event::Down(button, x, y) => self.down(win, button, x, y),
            Event::Double(x, y) => self.down(win, Button::Left, x, y),
            Event::Up(button, x, y) => self.up(win, button, x, y),
            Event::Wheel(by) => self.wheel(by),
            Event::Key(key) => {
                self.key(win, VIRTUAL_KEY(key));
                let (x, y) = self.mouse;
                // Ctrl turns what is under the pointer into a link.
                if VIRTUAL_KEY(key) == VK_CONTROL && self.held.is_none() {
                    if !self.moved(win, x, y) {
                        return;
                    }
                    point_with(self.pointer());
                }
            }
            Event::Char(c) => self.letter(win, c),
            Event::Dropped(handle) => self.drop_files(win, handle),
            Event::Resized => {}
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Close => self.close(Closing::Window),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        let moving = self.draw(win, c, dt);
        self.settle(win, moving);
        moving
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let header = self.tabs.get(self.at).map_or(0.0, |tab| tab.pane().look.header);
        match self.at(x, y) {
            _ if self.panel.has(x, y) => Hit::Client,
            Some(Hot::Maximise) if self.full.is_none() => Hit::Maximise,
            None if y < header && self.question.is_none() && self.full.is_none() => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        let (x, y) = self.mouse;
        if self.hides {
            return Pointer::Hidden;
        }
        if self.question.is_some() {
            return Pointer::Arrow;
        }
        let over_panel = self.panel.has(x, y);
        match self.over {
            _ if over_panel && self.panel.over_text() => Pointer::Text,
            _ if over_panel => Pointer::Arrow,
            Some(Hot::Divider(at)) => if self.dividers.get(at).is_some_and(|line| line.down) { Pointer::Down } else { Pointer::Across },
            Some(Hot::What) => Pointer::Text,
            Some(_) => Pointer::Arrow,
            None => {
                let shift = held_keys().1;
                let panes = &self.tab().panes;
                if panes.iter().any(|pane| pane.link.is_some()) {
                    Pointer::Hand
                } else if panes.iter().any(|pane| pane.over_text(x, y, shift)) {
                    Pointer::Text
                } else {
                    Pointer::Arrow
                }
            }
        }
    }

    fn least(&self) -> (i32, i32) {
        (360, 220)
    }
}

impl Term {
    /// Everything on the window. Returns true while something still moves.
    fn draw(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        if self.tabs.is_empty() {
            return false;
        }
        let now = Instant::now();
        let passed = (now - self.drawn).as_secs_f32().min(0.1);
        self.drawn = now;
        if std::mem::replace(&mut self.suite, suite()) != self.suite {
            self.dress();
        }
        let (w, h) = (c.w as f32, c.h as f32);
        let mut look = self.tab().pane().look.clone();
        if self.bare {
            look = Rc::new(Look { behind: Behind::Nothing, moving: None, ..(*look).clone() });
        }
        let rests = look.rests && !self.active;
        let (across, down) = c.real_size();
        self.backdrop.update(&look, (across as usize, down as usize), rests, win.hwnd, PICTURE);
        let back = kit::rgb(look.scheme.back).premultiply(look.solid);
        for y in 0..down {
            match self.backdrop.line(y as usize) {
                Some(line) => c.line(y).copy_from_slice(line),
                None => c.line(y).fill(back),
            }
        }
        if let Some(moves) = &look.moving {
            let font = pane::font(&mut self.fonts, &look, self.zoom);
            self.air.draw(c, moves, font, if rests { 0.0 } else { passed });
        }

        let body = self.body((w, h));
        let (areas, lines) = self.tab().areas(body);
        let mut moving = false;
        self.hot.clear();
        let Self { fonts, text, backdrop, tabs, at, finding, active, zoom, question, panel, .. } = self;
        let tab = &mut tabs[*at];
        let writes = question.is_none() && !panel.listens() && !*finding;
        for (id, area) in areas {
            let behind = |y: usize| backdrop.line(y);
            let focus = id == tab.focus;
            let Some(pane) = tab.panes.iter_mut().find(|pane| pane.id == id) else { continue };
            let mut scene = Scene { fonts: &mut *fonts, text: &mut *text, window: win.hwnd, focus, active: *active && writes, top: area.y <= body.y, zoom: *zoom, back: look.scheme.back, behind: &behind, now, dt, passed };
            moving |= pane.draw(c, &mut scene, area);
        }
        for (i, line) in lines.iter().enumerate() {
            c.fill(line.line, 0.0, kit::rgb(look.scheme.text).fade(0.13));
            self.hot.push((line.line.inset(-3.0), Hot::Divider(i)));
        }
        self.dividers = lines;

        moving |= self.head(c, w, &look, dt);
        self.finder(c);
        moving |= self.say_note(c, body, dt);
        let wide = panel::WIDE.min(w - 24.0);
        let sheet = Rect::new(w - wide - 12.0, look.header + 2.0, wide, (h - look.header - 14.0).max(60.0));
        moving |= self.panel.draw(c, &mut self.text, &self.book, &self.shells, sheet, dt);
        moving |= self.ask(c, (w, h), look.scheme.back, dt);
        moving
    }

    /// What the window itself has to follow after a picture, and when the next one is due.
    fn settle(&mut self, win: Win, moving: bool) {
        let Some(tab) = self.tabs.get(self.at) else { return };
        let (pane, look) = (tab.pane(), tab.pane().look.clone());
        let name = pane.name();
        let caret = pane.caret();
        if self.called != name {
            win.title(&name);
            self.called = name;
        }
        if self.caret != caret {
            self.caret = caret;
            caret.into_iter().for_each(|caret| native::desk::write_at(win.hwnd, caret));
        }
        let glass = if look.solid >= 1.0 { Glass::None } else if look.frosted { Glass::Frosted } else { Glass::Clear };
        let before = self.dressed.replace((glass, look.on_top));
        if before.map_or(glass != Glass::None, |(old, _)| old != glass) {
            win.glass(glass);
        }
        if before.map_or(look.on_top, |(_, old)| old != look.on_top) {
            win.stay_on_top(look.on_top);
        }
        if moving {
            return;
        }
        let now = Instant::now();
        let rests = look.rests && !self.active;
        let shown = tab.panes.iter().filter(|pane| !tab.alone || pane.id == tab.focus);
        let panes = shown.filter_map(|pane| pane.due(self.active && pane.id == tab.focus && !self.finding, now));
        let air = (look.moving.is_some() && !self.bare && !rests).then(|| now + Duration::from_millis(1000 / BEAT as u64));
        let picture = self.backdrop.due().filter(|_| !rests && !self.bare);
        let note = self.note.as_ref().map(|(_, since, _)| *since + NOTE);
        let news = self.late.then(|| self.heard + PACE);
        match panes.chain(air).chain(picture).chain(note).chain(news).min() {
            Some(due) => win.timer(WAKE, (due.saturating_duration_since(now).as_millis() as u32).max(10), 0),
            None => win.stop_timer(WAKE),
        }
    }
}

/// `--shot LAYOUT OUT`: draws the window into a picture. A layout is a chain of words, such as
/// `look:Night,split,find`.
pub fn shot(layout: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: Default::default() };
    let mut term = Term::new(Book::default());
    let steps: Vec<(&str, &str)> = layout.split(',').map(|step| step.split_once(':').unwrap_or((step, ""))).collect();
    for (name, value) in &steps {
        match *name {
            "look" => {
                if let Some((_, values)) = READY.iter().find(|(name, _)| name == value) {
                    term.book.wear("", values.iter().copied());
                }
            }
            "set" => {
                let (setting, value) = value.split_once('=').unwrap_or((value, ""));
                term.book.set("", setting, value);
            }
            _ => {}
        }
    }
    term.dress();
    let shell = term.shell(steps.iter().find(|(name, _)| *name == "shell").map(|(_, name)| *name));
    term.open(shell, None, None);
    let mut canvas = Canvas::new(1000, 620);
    let mut wait = |term: &mut Term, seconds: f32| {
        let until = Instant::now() + Duration::from_secs_f32(seconds);
        while Instant::now() < until {
            term.listen();
            term.draw(win, &mut canvas, 1.0 / 60.0);
            std::thread::sleep(Duration::from_millis(12));
        }
    };
    wait(&mut term, 2.0);
    for (name, value) in &steps {
        match *name {
            "type" => {
                value.chars().for_each(|c| term.letter(win, c));
                term.press(win, VK_RETURN, false, false, false);
            }
            "tab" => term.act(win, Action::NewTab),
            "split" => term.split(false),
            "down" => term.split(true),
            "find" => {
                term.act(win, Action::Find);
                value.chars().for_each(|c| term.letter(win, c));
            }
            "panel" => {
                term.panel.show();
                term.panel.go(panel::Page::Looks);
            }
            "ask" => term.question = Some((Question::Close(Closing::Window, value.to_string()), Spring { x: 0.0, v: 0.0, to: 1.0 })),
            "say" => term.say(*value),
            _ => continue,
        }
        wait(&mut term, 0.8);
    }
    wait(&mut term, 0.3);
    let _ = canvas.save(out);
}

#[cfg(test)]
mod tests;
