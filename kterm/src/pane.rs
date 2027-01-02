//! One shell in the window: how it is drawn, and what the mouse and the keyboard do to it.

use crate::glyphs::{Cell, Glyphs};
use crate::look::Look;
use crate::native;
use crate::moving::{self, Sparks};
use crate::screen::{self, Found, Marks, Screen, Spot};
use crate::session::{Session, Size, Wish};
use crate::shells::{self, Shell};
use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::search::{RegexIter, RegexSearch};
use alacritty_terminal::term::{Config, Osc52, Term, TermMode, SEMANTIC_ESCAPE_CHARS};
use alacritty_terminal::vte::ansi::{CursorShape, CursorStyle, Rgb};
use kit::{rgb, theme, Align, Button, Canvas, Color, Input, Rect, Spring, Style, Text};
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;

/// Room that the bar on the right takes for itself.
const BAR: f32 = 12.0;
/// A new size is only told to the shell once it stays the same for so long.
const CALM: Duration = Duration::from_millis(60);
/// The cursor stops blinking some time after the last key, so that nothing has to be drawn any more.
const BLINKS: Duration = Duration::from_secs(20);
const BLINK: f32 = 0.55;
const MOST_FOUND: usize = 9999;

#[derive(Clone, PartialEq, Debug)]
pub enum State {
    Waits,
    Runs,
    Ended(u32),
    Failed(String),
}

pub struct Finder {
    pub what: Input,
    found: Vec<Found>,
    at: usize,
    /// What `found` was searched for.
    of: String,
}

/// What the held button of the mouse does.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Selects,
    /// A program in the shell follows the mouse.
    Told(u8),
    Bar(f32),
}

pub struct Pane {
    pub id: usize,
    pub shell: Shell,
    /// A command that was asked for in place of the shell's own.
    pub command: Option<String>,
    pub look: Rc<Look>,
    pub state: State,
    pub folder: Option<String>,
    pub title: Option<String>,
    pub area: Rect,
    pub session: Option<Session>,
    pub finder: Option<Finder>,
    /// A link under the pointer, and where it leads.
    pub link: Option<(Found, String)>,
    began: Instant,
    typed: Instant,
    screen: Screen,
    spot: Option<Spot>,
    cell: Cell,
    /// The corner of the first cell, in real pixels.
    origin: (i32, i32),
    wanted: Option<(Size, Instant)>,
    held: Option<Held>,
    /// The last cell a program was told about.
    told: Option<(usize, usize)>,
    turned: f32,
    slide: Spring,
    cursor: (Spring, Spring),
    tail: (Spring, Spring),
    bar: Spring,
    near_bar: bool,
    pub flash: Spring,
    sparks: Sparks,
    dim: Spring,
}

pub fn config(look: &Look) -> Config {
    let shape = match look.cursor {
        "block" => CursorShape::Block,
        "underline" => CursorShape::Underline,
        "box" => CursorShape::HollowBlock,
        _ => CursorShape::Beam,
    };
    Config {
        scrolling_history: look.history,
        semantic_escape_chars: if look.word_ends.is_empty() { SEMANTIC_ESCAPE_CHARS.into() } else { look.word_ends.clone() },
        default_cursor_style: CursorStyle { shape, blinking: look.blink != "no" },
        osc52: Osc52::OnlyCopy,
        ..Config::default()
    }
}

/// Everything that `Pane::draw` needs from the window.
pub struct Scene<'a> {
    pub fonts: &'a mut Vec<Glyphs>,
    pub text: &'a mut Text,
    pub window: HWND,
    /// The keyboard writes into this pane.
    pub focus: bool,
    pub active: bool,
    /// Below the header, where less space is needed.
    pub top: bool,
    /// How much larger letters are than the settings say.
    pub zoom: f32,
    /// The colour behind the whole window.
    pub back: u32,
    pub behind: &'a dyn Fn(usize) -> Option<&'a [u32]>,
    pub now: Instant,
    pub dt: f32,
    /// The time that passed since the last picture, for what does not swing.
    pub passed: f32,
}

/// The letters of a kind, which all panes share. They and their grid are measured in real pixels.
pub fn font<'a>(fonts: &'a mut Vec<Glyphs>, look: &Look, zoom: f32) -> &'a mut Glyphs {
    let (mut kind, scale) = (look.kind.clone(), kit::scale::now());
    (kind.size, kind.gap) = ((kind.size + zoom).clamp(6.0, 90.0) * scale, kind.gap * scale);
    let at = fonts.iter().position(|font| font.kind == kind).unwrap_or_else(|| {
        fonts.truncate(5);
        fonts.push(Glyphs::new(kind));
        fonts.len() - 1
    });
    &mut fonts[at]
}

fn escaped(text: &str) -> String {
    text.chars().flat_map(|c| (c.is_ascii_punctuation()).then_some('\\').into_iter().chain([c])).collect()
}

impl Pane {
    pub fn new(id: usize, shell: Shell, folder: Option<String>, look: Rc<Look>) -> Self {
        let now = Instant::now();
        Self {
            id,
            shell,
            command: None,
            look,
            state: State::Waits,
            folder,
            title: None,
            area: Rect::default(),
            session: None,
            finder: None,
            link: None,
            began: now,
            typed: now,
            screen: Screen::default(),
            spot: None,
            cell: Cell::default(),
            origin: (0, 0),
            wanted: None,
            held: None,
            told: None,
            turned: 0.0,
            slide: Spring::default(),
            cursor: Default::default(),
            tail: Default::default(),
            bar: Spring::default(),
            near_bar: false,
            flash: Spring::default(),
            sparks: Sparks::default(),
            dim: Spring::default(),
        }
    }

    fn start(&mut self, window: HWND, size: Size) {
        let shell = Shell { command: self.command.clone().unwrap_or(self.shell.command.clone()), ..self.shell.clone() };
        let call = shells::call(&shell, self.folder.as_deref());
        let more: Vec<(&str, &str)> = call.more.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let start = native::pty::Start { command: &call.command, folder: call.folder.as_deref(), more: &more, size: (size.0 as u16, size.1 as u16) };
        self.began = Instant::now();
        match Session::new(window, &start, config(&self.look)) {
            Ok(session) => (self.session, self.state) = (Some(session), State::Runs),
            Err(problem) => (self.session, self.state) = (None, State::Failed(problem)),
        }
    }

    pub fn again(&mut self) {
        (self.session, self.state, self.title) = (None, State::Waits, None);
    }

    pub fn restyle(&mut self, look: Rc<Look>) {
        if let Some(session) = &self.session {
            session.term.lock().set_options(config(&look));
        }
        self.look = look;
    }

    /// The name on its tab: what runs, else the folder, else the shell.
    pub fn name(&self) -> String {
        let title = self.title.as_deref().unwrap_or_default().trim();
        let last = |path: &str| path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default().to_string();
        let own = last(self.shell.command.trim().trim_matches('"').split('"').next().unwrap_or_default()).to_lowercase();
        let is_shell = |title: &str| title.is_empty() || native::desk::is_own_title(title) || title == self.shell.name || last(title).to_lowercase() == own || title.starts_with("MINGW64:") || title == "Windows PowerShell";
        // The Command Prompt puts what runs behind its own path.
        if let Some((shell, running)) = title.split_once(" - ") {
            if is_shell(shell) && !running.trim().is_empty() {
                return running.split_whitespace().next().unwrap_or_default().trim_matches('"').into();
            }
        }
        if !is_shell(title) {
            return if title.contains(['\\', '/']) && !title.contains(' ') { last(title) } else { title.into() };
        }
        let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
        let folder = self.folder.as_deref().filter(|folder| !folder.trim_end_matches(['\\', '/']).eq_ignore_ascii_case(&home)).map(last);
        folder.filter(|name| !name.is_empty()).unwrap_or(self.shell.name.clone())
    }

    fn write(&mut self, bytes: impl Into<Vec<u8>>) {
        if let Some(session) = &self.session {
            session.pty.write(bytes);
        }
    }

    /// Passes on what was typed, and shows the end if one had scrolled away from it.
    pub fn type_in(&mut self, bytes: String, sparks: bool) {
        self.typed = Instant::now();
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.selection = None;
            let away = term.grid().display_offset();
            term.scroll_display(Scroll::Bottom);
            self.slide.x -= (away.min(3) as i32 * self.cell.h) as f32;
        }
        if let (true, Some(spot)) = (sparks && self.look.sparks > 0.0, &self.spot) {
            let (x, y) = (self.origin.0 + (spot.column as i32 + 1) * self.cell.w, self.origin.1 + spot.row as i32 * self.cell.h);
            let scale = kit::scale::now();
            self.sparks.fly(x as f32 / scale, (y + self.cell.h / 2) as f32 / scale, self.look.sparks);
        }
        self.write(bytes);
    }

    pub fn paste(&mut self, text: &str) {
        let wrapped = self.mode().contains(TermMode::BRACKETED_PASTE);
        self.type_in(crate::keys::pasted(text, wrapped), false);
    }

    pub fn mode(&self) -> TermMode {
        self.session.as_ref().map_or(TermMode::empty(), |session| *session.term.lock().mode())
    }

    /// What the shell wants from the window. Things the pane can do itself are done.
    pub fn news(&mut self) -> (Vec<Wish>, bool) {
        let Some(session) = &self.session else { return Default::default() };
        let (wishes, wrote) = session.news();
        let mut left = Vec::new();
        for wish in wishes {
            match wish {
                Wish::Title(title) => self.title = title,
                Wish::Folder(folder) => self.folder = Some(shells::said(folder, &self.shell)),
                Wish::Colour(index, answer) => {
                    let color = session.term.lock().colors()[index].unwrap_or_else(|| {
                        let color = screen::numbered(index, &self.look);
                        Rgb { r: (color >> 16) as u8, g: (color >> 8) as u8, b: color as u8 }
                    });
                    session.pty.write(answer(color));
                }
                Wish::Size(answer) => {
                    let size = WindowSize { num_lines: session.size.1 as u16, num_cols: session.size.0 as u16, cell_width: self.cell.w as u16, cell_height: self.cell.h as u16 };
                    session.pty.write(answer(size));
                }
                Wish::Blink => {}
                Wish::Ended(code) => {
                    self.state = State::Ended(code);
                    left.push(Wish::Ended(code));
                }
                other => left.push(other),
            }
        }
        if wrote {
            // Many shells never say where they are, but some systems do.
            self.folder = session.pty.folder().or(self.folder.take());
            self.search_again();
        }
        (left, wrote)
    }

    /// Whether the pane goes away when its shell has ended.
    pub fn leaves(&self, code: u32) -> bool {
        const STOPPED: u32 = 0xC000_013A;
        match self.look.at_end {
            "close" => true,
            "stay" => false,
            // Someone who worked in a shell and leaves it does not care how its last command went.
            _ => code == 0 || code == STOPPED || self.command.is_none() && self.began.elapsed() > Duration::from_secs(3),
        }
    }

    // ---- places ----

    fn place(&self, x: f32, y: f32) -> (usize, usize, Side) {
        let Some(session) = self.session.as_ref().filter(|_| self.cell.w > 0) else { return (0, 0, Side::Left) };
        let scale = kit::scale::now();
        let across = (x * scale - self.origin.0 as f32) / self.cell.w as f32;
        let down = (y * scale - self.origin.1 as f32 - self.slide.x) / self.cell.h as f32;
        let column = (across.max(0.0) as usize).min(session.size.0 - 1);
        let side = if across - column as f32 > 0.5 { Side::Right } else { Side::Left };
        (column, (down.max(0.0) as usize).min(session.size.1 - 1), side)
    }

    fn point(term: &Term<crate::session::Ear>, column: usize, row: usize) -> Point {
        Point::new(Line(row as i32 - term.grid().display_offset() as i32), Column(column))
    }

    pub fn over_text(&self, x: f32, y: f32, shift: bool) -> bool {
        self.link.is_none() && !self.near_bar && self.area.has(x, y) && (shift || !screen::wants_mouse(&self.mode()))
    }

    // ---- the mouse ----

    /// Tells the program in the shell about the mouse. Returns false if it does not want to know.
    fn tell(&mut self, button: u8, down: bool, (x, y): (f32, f32), held: u8) -> bool {
        let mode = self.mode();
        if !screen::wants_mouse(&mode) {
            return false;
        }
        let (column, row, _) = self.place(x, y);
        let code = button + held;
        if mode.contains(TermMode::SGR_MOUSE) {
            self.write(format!("\x1b[<{code};{};{}{}", column + 1, row + 1, if down { 'M' } else { 'm' }));
        } else if column < 223 && row < 223 {
            let code = if down { code } else { 3 + held };
            self.write([0x1B, b'[', b'M', 32 + code, 33 + column as u8, 33 + row as u8]);
        }
        true
    }

    fn track(&self) -> Option<Rect> {
        let term = self.session.as_ref()?.term.lock();
        let (history, rows) = (term.grid().history_size(), term.grid().screen_lines());
        let room = Rect::new(self.area.right() - BAR, self.area.y + 4.0, BAR, self.area.h - 8.0);
        if history == 0 || self.look.bar == "never" {
            return None;
        }
        let long = (room.h * rows as f32 / (rows + history) as f32).max(28.0);
        let at = 1.0 - term.grid().display_offset() as f32 / history as f32;
        Some(Rect::new(room.x + 3.0, room.y + (room.h - long) * at, 6.0, long))
    }

    /// `clicks` is how often the button was pressed in a row, `held` the keys: Shift 4, Alt 8, Ctrl 16.
    pub fn down(&mut self, button: Button, x: f32, y: f32, clicks: u32, held: u8) {
        if button == Button::Left && self.near_bar {
            if let Some(thumb) = self.track() {
                let grip = if (thumb.y..thumb.bottom()).contains(&y) { y - thumb.y } else { thumb.h / 2.0 };
                self.held = Some(Held::Bar(grip));
                return self.drag(x, y);
            }
        }
        let number = match button {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            _ => return,
        };
        if held & 4 == 0 && self.tell(number, true, (x, y), held) {
            self.held = Some(Held::Told(number));
            return;
        }
        if button != Button::Left {
            return;
        }
        let (column, row, side) = self.place(x, y);
        let Some(session) = &self.session else { return };
        let mut term = session.term.lock();
        let point = Self::point(&term, column, row);
        let kind = match clicks {
            1 if held & 8 != 0 => SelectionType::Block,
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        match &mut term.selection {
            Some(selection) if held & 4 != 0 && clicks == 1 => selection.update(point, side),
            selection => *selection = Some(Selection::new(kind, point, side)),
        }
        self.held = Some(Held::Selects);
    }

    pub fn holds(&self) -> bool {
        self.held.is_some()
    }

    /// Returns whether it looks different now.
    pub fn moved(&mut self, x: f32, y: f32, held: u8) -> bool {
        let before = (self.near_bar, self.link.take());
        self.near_bar = self.area.has(x, y) && x > self.area.right() - BAR && self.track().is_some();
        self.link = (held & 16 != 0).then(|| self.link_at(x, y)).flatten();
        match self.held {
            Some(Held::Told(button)) => self.follow(button, x, y, held),
            Some(_) => self.drag(x, y),
            None if self.area.has(x, y) && self.mode().contains(TermMode::MOUSE_MOTION) => self.follow(3, x, y, held),
            None => {}
        }
        self.held.is_some() || before != (self.near_bar, self.link.clone())
    }

    pub fn left(&mut self) {
        (self.near_bar, self.link) = (false, None);
    }

    fn follow(&mut self, button: u8, x: f32, y: f32, held: u8) {
        let (column, row, _) = self.place(x, y);
        let wants = self.mode().intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION);
        if wants && self.told.replace((column, row)) != Some((column, row)) {
            self.tell(button + 32, true, (x, y), held);
        }
    }

    fn drag(&mut self, x: f32, y: f32) {
        match self.held {
            Some(Held::Bar(grip)) => {
                let (Some(thumb), Some(session)) = (self.track(), &self.session) else { return };
                let mut term = session.term.lock();
                let room = self.area.h - 8.0 - thumb.h;
                let at = 1.0 - ((y - grip - self.area.y - 4.0) / room.max(1.0)).clamp(0.0, 1.0);
                let to = (at * term.grid().history_size() as f32).round() as i32;
                let by = to - term.grid().display_offset() as i32;
                term.scroll_display(Scroll::Delta(by));
            }
            Some(Held::Selects) => {
                let (column, row, side) = self.place(x, y);
                let Some(session) = &self.session else { return };
                let mut term = session.term.lock();
                let point = Self::point(&term, column, row);
                if let Some(selection) = &mut term.selection {
                    selection.update(point, side);
                }
            }
            _ => {}
        }
    }

    /// Scrolls on while something is selected and the pointer is beyond the edge.
    pub fn pull(&mut self, x: f32, y: f32) -> bool {
        let away = if y < self.area.y { self.area.y - y } else { self.area.bottom() - y };
        if self.held != Some(Held::Selects) || (self.area.y..self.area.bottom()).contains(&y) {
            return false;
        }
        if let Some(session) = &self.session {
            let lines = (away / 30.0).clamp(-8.0, 8.0) as i32 + away.signum() as i32;
            session.term.lock().scroll_display(Scroll::Delta(lines));
        }
        self.drag(x, y);
        true
    }

    /// Returns true if something was selected with it.
    pub fn up(&mut self, button: Button, x: f32, y: f32, held: u8) -> bool {
        self.told = None;
        match self.held.take() {
            Some(Held::Told(number)) => {
                self.tell(number, false, (x, y), held);
                false
            }
            Some(Held::Selects) => button == Button::Left && self.selected().is_some(),
            _ => false,
        }
    }

    pub fn wheel(&mut self, by: f32, x: f32, y: f32, held: u8) {
        self.turned += by * self.look.wheel;
        let lines = self.turned.trunc();
        self.turned -= lines;
        if lines == 0.0 {
            return;
        }
        let mode = self.mode();
        let count = lines.abs() as usize;
        if held & 4 == 0 && screen::wants_mouse(&mode) {
            // A program scrolls by its own number of lines for each step.
            let steps = (count as f32 / self.look.wheel).ceil().max(1.0) as usize;
            (0..steps).for_each(|_| _ = self.tell(if lines > 0.0 { 64 } else { 65 }, true, (x, y), held));
        } else if mode.contains(TermMode::ALT_SCREEN) {
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_UP};
            let key = crate::keys::told(if lines > 0.0 { VK_UP } else { VK_DOWN }, 0, (false, false, false), mode);
            self.write(key.repeat(count));
        } else {
            self.scroll(Scroll::Delta(lines as i32));
        }
    }

    /// Goes through what was written before, gliding if it is not far.
    pub fn scroll(&mut self, how: Scroll) {
        let Some(session) = &self.session else { return };
        let mut term = session.term.lock();
        let before = term.grid().display_offset() as i32;
        term.scroll_display(how);
        let lines = term.grid().display_offset() as i32 - before;
        let far = 12;
        self.slide.x = (self.slide.x - (lines.clamp(-far, far) * self.cell.h) as f32).clamp(-(far * self.cell.h) as f32, (far * self.cell.h) as f32);
    }

    // ---- what is selected, searched, and linked to ----

    pub fn selected(&self) -> Option<String> {
        self.session.as_ref()?.term.lock().selection_to_string().filter(|text| !text.is_empty())
    }

    pub fn unselect(&mut self) {
        if let Some(session) = &self.session {
            session.term.lock().selection = None;
        }
    }

    pub fn select_all(&mut self) {
        let Some(session) = &self.session else { return };
        let mut term = session.term.lock();
        let (first, last) = (Point::new(term.topmost_line(), Column(0)), Point::new(term.bottommost_line(), term.last_column()));
        let mut selection = Selection::new(SelectionType::Simple, first, Side::Left);
        selection.update(last, Side::Right);
        term.selection = Some(selection);
    }

    /// Forgets what was written before, and lets the shell start with an empty window.
    pub fn clear(&mut self) {
        if let Some(session) = &self.session {
            session.term.lock().grid_mut().clear_history();
        }
        // Ctrl + L is what shells know; the Command Prompt only knows a word.
        let is_plain = self.shell.command.to_lowercase().contains("cmd.exe");
        self.type_in(if is_plain { "\x1bcls\r".into() } else { "\x0c".into() }, false);
    }

    pub fn find(&mut self) {
        let chosen = self.selected().filter(|text| !text.contains('\n'));
        let what = chosen.or(self.finder.take().map(|old| old.what.text().to_string())).unwrap_or_default();
        self.finder = Some(Finder { what: Input::new(&what, what.len()), found: Vec::new(), at: 0, of: String::new() });
        self.search();
    }

    /// Searches again if the words have changed, and shows the last place.
    pub fn search(&mut self) {
        let (Some(finder), Some(session)) = (&mut self.finder, &self.session) else { return };
        if finder.of == finder.what.text() {
            return;
        }
        finder.of = finder.what.text().into();
        let mut term = session.term.lock();
        finder.found = find_all(&term, &finder.of);
        finder.at = finder.found.len().saturating_sub(1);
        if let Some(found) = finder.found.get(finder.at) {
            term.scroll_to_point(*found.start());
        }
    }

    fn search_again(&mut self) {
        let (Some(finder), Some(session)) = (&mut self.finder, &self.session) else { return };
        let from_end = finder.found.len() - finder.at.min(finder.found.len());
        finder.found = find_all(&session.term.lock(), &finder.of);
        finder.at = finder.found.len().saturating_sub(from_end.max(1));
    }

    pub fn next(&mut self, back: bool) {
        let (Some(finder), Some(session)) = (&mut self.finder, &self.session) else { return };
        let count = finder.found.len();
        if count > 0 {
            finder.at = (finder.at + if back { count - 1 } else { 1 }) % count;
            session.term.lock().scroll_to_point(*finder.found[finder.at].start());
        }
    }

    pub fn count(&self) -> String {
        match &self.finder {
            Some(finder) if !finder.of.is_empty() => match finder.found.len() {
                0 => "Nothing".into(),
                count => format!("{} of {count}{}", finder.at + 1, if count == MOST_FOUND { "+" } else { "" }),
            },
            _ => String::new(),
        }
    }

    fn link_at(&self, x: f32, y: f32) -> Option<(Found, String)> {
        let (column, row, _) = self.place(x, y);
        let term = self.session.as_ref().filter(|_| self.area.has(x, y))?.term.lock();
        link(&term, Self::point(&term, column, row))
    }

    // ---- drawing ----

    /// When something changes by itself, if ever.
    pub fn due(&self, focus: bool, now: Instant) -> Option<Instant> {
        let settles = self.session.as_ref().and_then(Session::settle);
        let calm = self.wanted.map(|(_, since)| since + CALM);
        let blinks = focus && self.blinks() && now - self.typed < BLINKS;
        let blink = blinks.then(|| {
            let at = (now - self.typed).as_secs_f32();
            let edge = (at / BLINK).floor() * BLINK;
            let fades = self.look.blink == "soft" && at - edge < FADE && at > BLINK;
            now + if fades { Duration::from_millis(30) } else { Duration::from_secs_f32(edge + BLINK - at + 0.002) }
        });
        settles.into_iter().chain(calm).chain(blink).min()
    }

    fn blinks(&self) -> bool {
        self.look.blink != "no" && self.spot.is_some() && self.session.as_ref().is_some_and(|session| session.term.lock().cursor_style().blinking)
    }

    /// How much of the cursor is there right now.
    fn shine(&self, now: Instant) -> f32 {
        let at = (now - self.typed).as_secs_f32();
        if !self.blinks() || now - self.typed >= BLINKS {
            return 1.0;
        }
        let (turn, part) = ((at / BLINK) as u32, at % BLINK);
        let on = turn.is_multiple_of(2);
        if self.look.blink == "hard" || turn == 0 {
            return on as u8 as f32;
        }
        let part = (part / FADE).min(1.0);
        let part = part * part * (3.0 - 2.0 * part);
        if on { part } else { 1.0 - part }
    }

    pub fn draw(&mut self, c: &mut Canvas, scene: &mut Scene, area: Rect) -> bool {
        self.area = area;
        let (real, scale) = (c.grow(area), c.scale);
        let look = self.look.clone();
        let (back, dt) = (look.scheme.back, scene.dt);
        if back != scene.back {
            c.fill(area, 0.0, rgb(back).fade(look.solid));
        }
        let glyphs = font(scene.fonts, &look, scene.zoom);
        self.cell = glyphs.cell;
        let (w, h) = (self.cell.w, self.cell.h);
        let edge = look.edge.min(area.w / 6.0).min(area.h / 6.0);
        let above = if scene.top { (edge * 0.3).round() } else { edge };
        self.origin = (((area.x + edge) * scale) as i32, ((area.y + above) * scale) as i32);
        let room = |long: f32, cell: i32, least: usize| ((long * scale / cell as f32) as usize).max(least);
        self.fit(scene.window, Size(room(area.w - edge * 2.0, w, 2), room(area.h - above - edge * 0.5, h, 1)), scene.now);

        let mut moving = self.slide.step(dt, 0.16, 1.0);
        let shift = self.slide.x.round() as i32;
        let found: &[Found] = self.finder.as_ref().map_or(&[], |finder| &finder.found);
        let current = self.finder.as_ref().and_then(|finder| finder.found.get(finder.at));
        let marks = Marks { found, current, link: self.link.as_ref().map(|(link, _)| link) };
        let mut offset = 0;
        let mut spot = None;
        if let Some(session) = &self.session {
            let term = session.term.lock();
            offset = term.grid().display_offset();
            c.clipped(area, |c| spot = c.exactly(|c| self.screen.draw(c, &term, glyphs, &look, self.origin, shift, &marks)));
        }
        self.spot = spot.filter(|_| self.state == State::Runs);
        let writes = scene.focus && scene.active;
        let shine = if writes { self.shine(scene.now) } else { 1.0 };
        if let Some(spot) = &self.spot.clone() {
            let home = (self.origin.0 + spot.column as i32 * w, self.origin.1 + spot.row as i32 * h + shift);
            moving |= self.glide(home, dt);
            c.clipped(area, |c| c.exactly(|c| {
                if look.tail && scene.focus {
                    streak(c, (self.tail.0.x, self.tail.1.x), (self.cursor.0.x, self.cursor.1.x), (w as f32, h as f32), rgb(spot.color).fade(0.5));
                }
                screen::cursor(c, spot, glyphs, &look, (self.cursor.0.x.round(), self.cursor.1.x.round()), home, shine, writes);
            }));
        }
        moving |= c_sparks(c, &mut self.sparks, area, rgb(look.scheme.cursor), scene.passed);
        if look.glow > 0.0 {
            c.exactly(|c| moving::glow(c, real, look.glow, scene.behind, rgb(back).premultiply(look.solid)));
        }
        if look.lines > 0.0 || look.vignette > 0.0 {
            c.exactly(|c| moving::age(c, real, look.lines, look.vignette));
        }

        self.dim.to = if scene.focus { 0.0 } else { look.dim };
        moving |= self.dim.step(dt, 0.2, 1.0);
        c.fill(area, 0.0, rgb(back).fade(self.dim.x));
        moving |= self.flash.step(dt, 0.35, 1.0);
        c.fill(area, 0.0, rgb(look.scheme.text).fade(self.flash.x * 0.2));

        self.bar.to = match look.bar {
            "always" => 1.0,
            _ => (offset > 0 || self.near_bar || matches!(self.held, Some(Held::Bar(_)))) as u8 as f32,
        };
        moving |= self.bar.step(dt, 0.25, 1.0);
        if let Some(thumb) = self.track().filter(|_| self.bar.x > 0.01) {
            let strong = if self.near_bar { 0.5 } else { 0.3 };
            c.fill(thumb, 3.0, rgb(look.scheme.text).fade(self.bar.x * strong));
        }
        self.end(c, scene.text, area);
        moving
    }

    fn fit(&mut self, window: HWND, size: Size, now: Instant) {
        if self.state == State::Waits {
            return self.start(window, size);
        }
        let Some(session) = &mut self.session else { return };
        if session.size == size {
            self.wanted = None;
            return;
        }
        match self.wanted {
            Some((wanted, since)) if wanted == size => {
                if now - since >= CALM {
                    session.resize(size);
                    self.wanted = None;
                }
            }
            _ => self.wanted = Some((size, now)),
        }
    }

    fn glide(&mut self, home: (i32, i32), dt: f32) -> bool {
        let to = (home.0 as f32, home.1 as f32);
        let fresh = self.cursor.0.to == 0.0 && self.cursor.1.to == 0.0;
        // Along with the text it has to move at once.
        if fresh || !self.look.glide || self.slide.x != 0.0 {
            for (spring, to) in [(&mut self.cursor.0, to.0), (&mut self.cursor.1, to.1), (&mut self.tail.0, to.0), (&mut self.tail.1, to.1)] {
                spring.jump(to);
            }
            return false;
        }
        let mut moving = false;
        for (spring, to, response) in [(&mut self.cursor.0, to.0, 0.09), (&mut self.cursor.1, to.1, 0.09), (&mut self.tail.0, to.0, 0.26), (&mut self.tail.1, to.1, 0.26)] {
            spring.to = to;
            moving |= spring.step(dt, response, 1.0);
        }
        moving
    }

    /// Says that and why nothing runs here any more.
    fn end(&self, c: &mut Canvas, text: &mut Text, area: Rect) {
        let words = match &self.state {
            State::Ended(code) => format!("Ended with {} · Enter starts it again", if *code < 1 << 16 { code.to_string() } else { format!("{code:X}") }),
            State::Failed(why) => format!("Could not start: {}", why.trim_end_matches('.')),
            _ => return,
        };
        const SMALL: Style = Style::ui(12.5, 400);
        let words = text.fit(&words, SMALL, area.w - 60.0);
        let wide = text.width(&words, SMALL) + 28.0;
        let pill = Rect::new(area.centre().0 - wide / 2.0, area.bottom() - 46.0, wide, 30.0);
        c.shadow(pill, 15.0, 14.0, theme::shadow(50));
        c.fill(pill, 15.0, theme::page());
        c.stroke(pill, 15.0, 1.0, theme::line());
        text.draw(c, &words, SMALL, (pill.centre().0, pill.centre().1 - 0.5), Align::Centre, theme::ink());
    }

    /// Where the letters go that are typed with the help of another window, as in Japanese, in real pixels.
    pub fn caret(&self) -> Option<(i32, i32, i32)> {
        let spot = self.spot.as_ref()?;
        Some((self.origin.0 + spot.column as i32 * self.cell.w, self.origin.1 + spot.row as i32 * self.cell.h, self.cell.h))
    }
}

/// How long the cursor takes to come and go.
const FADE: f32 = 0.16;

fn c_sparks(c: &mut Canvas, sparks: &mut Sparks, area: Rect, color: Color, passed: f32) -> bool {
    let mut moving = false;
    c.clipped(area, |c| moving = sparks.draw(c, color, passed));
    moving
}

/// What the cursor leaves behind on its way.
fn streak(c: &mut Canvas, from: (f32, f32), to: (f32, f32), (w, h): (f32, f32), color: Color) {
    let far = (to.0 - from.0).abs().max((to.1 - from.1).abs());
    if far < 2.0 {
        return;
    }
    let steps = (far / 3.0).clamp(4.0, 60.0) as i32;
    for i in 0..steps {
        let part = i as f32 / steps as f32;
        let (x, y) = (from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part);
        let thin = 0.35 + part * 0.65;
        let area = Rect::around(x + w / 2.0, y + h / 2.0, (w * thin).max(1.0), h * thin);
        c.fill(area, 2.0, color.fade(part * part * 0.3));
    }
}

fn find_all(term: &Term<crate::session::Ear>, what: &str) -> Vec<Found> {
    let Some(mut pattern) = (!what.is_empty()).then(|| RegexSearch::new(&escaped(what)).ok()).flatten() else { return Vec::new() };
    let (first, last) = (Point::new(term.topmost_line(), Column(0)), Point::new(term.bottommost_line(), term.last_column()));
    RegexIter::new(first, last, Direction::Right, term, &mut pattern).take(MOST_FOUND).collect()
}

/// The link that a cell belongs to: one that a program has marked, or an address in the text.
fn link(term: &Term<crate::session::Ear>, at: Point) -> Option<(Found, String)> {
    let grid = term.grid();
    let (first, last) = (term.line_search_left(at), term.line_search_right(at));
    let mut cells: Vec<Point> = Vec::new();
    let mut line = first.line;
    while line <= last.line {
        cells.extend((0..grid.columns()).map(|column| Point::new(line, Column(column))));
        line += 1;
    }
    let here = cells.iter().position(|cell| *cell == at)?;
    if let Some(own) = grid[at].hyperlink() {
        let same = |cell: &Point| grid[*cell].hyperlink().is_some_and(|other| other.uri() == own.uri());
        let start = here - cells[..here].iter().rev().take_while(|cell| same(cell)).count();
        let end = here + cells[here..].iter().take_while(|cell| same(cell)).count() - 1;
        return Some((cells[start]..=cells[end], own.uri().to_string()));
    }
    let letters: Vec<char> = cells.iter().map(|cell| if grid[*cell].flags.contains(Flags::WIDE_CHAR_SPACER) { '\0' } else { grid[*cell].c }).collect();
    let (start, end) = address(&letters, here)?;
    Some((cells[start]..=cells[end - 1], letters[start..end].iter().filter(|c| **c != '\0').collect()))
}

/// Finds the web address around a letter: where it starts and ends.
fn address(letters: &[char], here: usize) -> Option<(usize, usize)> {
    let ends = |c: &char| c.is_whitespace() || c.is_control() && *c != '\0' || "\"'<>`|{}^\\".contains(*c);
    let from = here - letters[..here].iter().rev().take_while(|c| !ends(c)).count();
    let mut to = here + letters[here..].iter().take_while(|c| !ends(c)).count();
    let begins = |at: usize| ["https://", "http://", "mailto:", "ftp://"].iter().any(|start| start.chars().eq(letters[at..to].iter().copied().take(start.len())));
    let start = (from..=here).rev().find(|at| begins(*at)).or_else(|| (here..to).find(|at| begins(*at)))?;
    // What closes a sentence or a bracket around it is not part of it.
    while let Some(last) = letters[start..to].last() {
        let opens = |open: char, close: char| letters[start..to].iter().filter(|c| **c == open).count() < letters[start..to].iter().filter(|c| **c == close).count();
        let is_extra = ".,;:!?".contains(*last) || *last == ')' && opens('(', ')') || *last == ']' && opens('[', ']');
        if !is_extra {
            break;
        }
        to -= 1;
    }
    (start <= here && here < to && to - start > 8).then_some((start, to))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::tests::term;

    #[test]
    fn addresses_are_found_in_text() {
        let find = |text: &str, at: usize| {
            let letters: Vec<char> = text.chars().collect();
            address(&letters, at).map(|(from, to)| letters[from..to].iter().collect::<String>())
        };
        assert_eq!(find("see https://a.org/x?y=1, and", 10).as_deref(), Some("https://a.org/x?y=1"));
        assert_eq!(find("(https://en.org/A_(b)).", 5).as_deref(), Some("https://en.org/A_(b)"));
        assert_eq!(find("[x](http://a.org/b)", 9).as_deref(), Some("http://a.org/b"));
        assert_eq!((find("see https://a.org/x now", 1), find("nothing here", 3), find("https://", 2)), (None, None, None));
    }

    #[test]
    fn links_and_words_are_found_in_a_terminal() {
        let term = term("\x1b]8;;https://k.org\x1b\\here\x1b]8;;\x1b\\ and https://long.org/abcdef\r\nA(b) a(B)", Size(20, 6));
        let at = |line, column| Point::new(Line(line), Column(column));
        let (found, to) = link(&term, at(0, 2)).unwrap();
        assert_eq!((found, to.as_str()), (at(0, 0)..=at(0, 3), "https://k.org"));
        let (found, to) = link(&term, at(1, 1)).unwrap();
        assert_eq!((found, to.as_str()), (at(0, 9)..=at(1, 11), "https://long.org/abcdef"));
        assert!(link(&term, at(0, 6)).is_none());
        assert_eq!(find_all(&term, "a(b)").len(), 2, "small letters find both");
        assert_eq!(find_all(&term, "a(B)").len(), 1);
        assert!(find_all(&term, "").is_empty() && find_all(&term, "[").is_empty());
    }

    #[test]
    fn a_tab_says_what_runs() {
        let shell = |name: &str, command: &str| Shell { name: name.into(), command: command.into(), folder: String::new() };
        let look = Rc::new(crate::look::Book::default().look(""));
        let name = |shell: Shell, title: &str, folder: Option<&str>| {
            let mut pane = Pane::new(0, shell, folder.map(String::from), look.clone());
            pane.title = Some(title.into());
            pane.name()
        };
        let cmd = || shell("Command Prompt", r#""C:\Windows\System32\cmd.exe""#);
        assert_eq!(name(cmd(), r"C:\WINDOWS\System32\cmd.exe", None), "Command Prompt");
        assert_eq!(name(cmd(), r"C:\WINDOWS\System32\cmd.exe", Some(r"D:\work\game\")), "game");
        assert_eq!(name(cmd(), r"C:\WINDOWS\System32\cmd.exe - ping  -n 3 localhost", Some(r"D:\work")), "ping");
        assert_eq!(name(shell("Git Bash", r#""C:\Git\bin\bash.exe" -i -l"#), "MINGW64:/c/work", Some(r"C:\work")), "work");
        assert_eq!(name(shell("Windows PowerShell", r#""C:\x\powershell.exe""#), "notes.txt - Vim", Some(r"C:\work")), "notes.txt - Vim");
    }
}
