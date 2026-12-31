//! Win+. and Win+V without Explorer: a small panel with emoji, symbols and what was copied before. What is chosen goes
//! to the window that was in front.

mod clips;
mod letters;

use clips::{Body, Clip};
use letters::Set;
use kit::window::{key_down, pointer, screen_at, switch_to};
use kit::{rgba, theme, Align, Button, Canvas, Event, Input, Rect, Spring, Sprite, Style, Text, View, Win};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const READ: u32 = WM_APP + 1;
const SHADE: f32 = 36.0;
const CARD: (f32, f32) = (356.0, 420.0);
const HEAD: f32 = 96.0;
const EDGE: f32 = 12.0;
const COLUMNS: usize = 8;
const CELL: f32 = (CARD.0 - EDGE * 2.0) / COLUMNS as f32;
const LETTER: f32 = 32.0;
const TITLE: f32 = 26.0;
const WORDS: f32 = 52.0;
const PICTURE: f32 = 96.0;
/// The line that says what a symbol is called.
const FOOT: f32 = 30.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Emoji,
    Symbols,
    Clips,
}

const PAGES: [(Page, &str, &str); 3] =
    [(Page::Emoji, "Emoji", "Search emoji"), (Page::Symbols, "Symbols", "Search symbols by name"), (Page::Clips, "Clipboard", "Search what you copied")];

impl Page {
    pub fn named(name: &str) -> Self {
        match name {
            "clips" => Page::Clips,
            "symbols" => Page::Symbols,
            _ => Page::Emoji,
        }
    }

    fn letters(self) -> Option<&'static Set> {
        match self {
            Page::Emoji => Some(&letters::EMOJI),
            Page::Symbols => Some(&letters::SYMBOLS),
            Page::Clips => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Letter(&'static str),
    Clip(usize),
    TurnOn,
    Clear,
}

/// What has been read of the clipboard so far.
enum Known {
    Nothing,
    Off,
    Denied,
    Clips(Vec<Clip>),
}

/// Filled by a thread of its own, since pictures take a while.
static FOUND: Mutex<Option<Known>> = Mutex::new(None);

struct Insert {
    page: Page,
    find: Input,
    known: Known,
    spots: Vec<(Rect, Spot)>,
    titles: Vec<(f32, &'static str)>,
    long: f32,
    roll: Spring,
    chosen: usize,
    over: Option<(f32, f32)>,
    text: Text,
    painter: Option<letters::Painter>,
    painted: HashMap<&'static str, Option<Sprite>>,
    seen: Spring,
    /// The window that gets what is chosen, and what that is.
    back: HWND,
    taken: Option<Spot>,
}

pub fn show(page: Page) {
    kit::window::init();
    kit::settings::Settings::load();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let back = unsafe { GetForegroundWindow() };
    let at = caret(back).unwrap_or_else(pointer);
    let Ok(win) = Win::overlay("kshell insert", WS_EX_TOPMOST, Box::new(Insert::new(page, back))) else { return };
    let (area, scale) = screen_at(at, true);
    let (w, h) = size();
    win.lay(place(area, (at.x as f32 / scale, at.y as f32 / scale), (w, h)), scale);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.post(READ, 1, 0);
    kit::window::run();
}

fn size() -> (f32, f32) {
    (CARD.0 + SHADE * 2.0, CARD.1 + SHADE * 2.0)
}

/// Below the text cursor, or above it where there is no room.
fn place(area: Rect, (x, y): (f32, f32), (w, h): (f32, f32)) -> Rect {
    const GAP: f32 = 10.0;
    let below = y + GAP - SHADE;
    let top = if below + h - SHADE <= area.bottom() { below } else { y - CARD.1 - GAP * 3.0 - SHADE };
    let (left, lowest) = (area.x - SHADE + GAP, area.bottom() - h + SHADE - GAP);
    Rect::new((x - SHADE).clamp(left, (area.right() - w + SHADE - GAP).max(left)), top.clamp((area.y - SHADE + GAP).min(lowest), lowest), w, h)
}

/// Where the text goes on in the window in front, if it uses the text cursor of Windows.
pub(crate) fn caret(window: HWND) -> Option<POINT> {
    let mut about = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    unsafe {
        GetGUIThreadInfo(GetWindowThreadProcessId(window, None), &mut about).ok()?;
        let mut at = POINT { x: about.rcCaret.left, y: about.rcCaret.bottom };
        (!about.hwndCaret.is_invalid() && ClientToScreen(about.hwndCaret, &mut at).as_bool()).then_some(at)
    }
}

impl Insert {
    fn new(page: Page, back: HWND) -> Self {
        let mut new = Self {
            page,
            find: Input::new("", 0),
            known: Known::Nothing,
            spots: Vec::new(),
            titles: Vec::new(),
            long: 0.0,
            roll: Spring::default(),
            chosen: 0,
            over: None,
            text: Text::new(),
            painter: None,
            painted: HashMap::new(),
            seen: Spring { to: 1.0, ..Default::default() },
            back,
            taken: None,
        };
        new.lay_out();
        new
    }

    fn list(&self) -> Rect {
        let foot = if self.page == Page::Symbols { FOOT } else { 8.0 };
        Rect::new(SHADE, SHADE + HEAD, CARD.0, CARD.1 - HEAD - foot)
    }

    fn tab(i: usize) -> Rect {
        Rect::new(SHADE + EDGE + i as f32 * 104.0, SHADE + 10.0, 100.0, 32.0)
    }

    /// Everything in the list, measured from its beginning.
    fn lay_out(&mut self) {
        (self.spots, self.titles, self.long) = (Vec::new(), Vec::new(), 0.0);
        match self.page.letters() {
            Some(set) => self.lay_out_letters(set),
            None => self.lay_out_clips(),
        }
        self.long += 4.0;
        (self.chosen, self.roll) = (0, Spring::default());
    }

    fn lay_out_letters(&mut self, set: &Set) {
        let recent = letters::Group { name: "Used last", letters: if self.find.is_empty() { set.recent() } else { Vec::new() } };
        let groups = std::iter::once(recent).filter(|group| !group.letters.is_empty()).chain(set.find(self.find.text()));
        for group in groups {
            self.titles.push((self.long, group.name));
            let top = self.long + TITLE;
            let cell = |(i, (letter, _)): (usize, &(&'static str, &str))| {
                (Rect::new(EDGE + (i % COLUMNS) as f32 * CELL, top + (i / COLUMNS) as f32 * CELL, CELL, CELL), Spot::Letter(letter))
            };
            self.spots.extend(group.letters.iter().enumerate().map(cell));
            self.long = top + group.letters.len().div_ceil(COLUMNS) as f32 * CELL + 4.0;
        }
    }

    fn lay_out_clips(&mut self) {
        let wide = CARD.0 - EDGE * 2.0;
        match &self.known {
            Known::Nothing | Known::Denied => {}
            Known::Off => self.spots.push((Rect::new((CARD.0 - 120.0) / 2.0, 150.0, 120.0, 36.0), Spot::TurnOn)),
            Known::Clips(clips) => {
                for (i, clip) in clips.iter().enumerate().filter(|(_, clip)| clip.fits(self.find.text())) {
                    let high = if matches!(clip.body, Body::Picture(..)) { PICTURE } else { WORDS };
                    self.spots.push((Rect::new(EDGE, self.long, wide, high), Spot::Clip(i)));
                    self.long += high + 6.0;
                }
                if !self.spots.is_empty() && self.find.is_empty() {
                    self.spots.push((Rect::new((CARD.0 - 110.0) / 2.0, self.long + 2.0, 110.0, 32.0), Spot::Clear));
                    self.long += 38.0;
                }
            }
        }
    }

    fn turn_to(&mut self, page: Page) {
        if self.page != page {
            self.page = page;
            self.find.clear();
            // Each set of letters has a font of its own.
            self.painter = None;
            self.painted.clear();
            self.lay_out();
        }
    }

    fn scroll(&mut self, by: f32) {
        self.roll.to = (self.roll.to + by).clamp(0.0, (self.long - self.list().h).max(0.0));
    }

    /// Where something from the list is on the card now.
    fn shown(&self, area: Rect) -> Rect {
        let list = self.list();
        Rect { x: area.x + list.x, y: area.y + list.y - self.roll.x, ..area }
    }

    fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.spots.iter().position(|(area, _)| self.list().has(x, y) && self.shown(*area).has(x, y))
    }

    /// The cross in the corner of what was copied.
    fn cross(area: Rect) -> Rect {
        Rect::new(area.right() - 32.0, area.y + 6.0, 26.0, 26.0)
    }

    fn walk(&mut self, key: VIRTUAL_KEY) {
        let Some((from, _)) = self.spots.get(self.chosen) else { return };
        let (x, y) = from.centre();
        self.chosen = match key {
            VK_LEFT => self.chosen.saturating_sub(1),
            VK_RIGHT => (self.chosen + 1).min(self.spots.len() - 1),
            _ => {
                let way = if key == VK_DOWN { 1.0 } else { -1.0 };
                let far = |(area, _): &(Rect, Spot)| {
                    let (dx, dy) = ((area.centre().0 - x).abs(), (area.centre().1 - y) * way);
                    (dy > 1.0).then_some(dy * 100.0 + dx)
                };
                let next = self.spots.iter().enumerate().filter_map(|(i, spot)| Some((i, far(spot)?))).min_by(|a, b| a.1.total_cmp(&b.1));
                next.map_or(self.chosen, |(i, _)| i)
            }
        };
        let (area, list) = (self.spots[self.chosen].0, self.list().h);
        // The first row keeps its title.
        let above = if area.y <= TITLE { 0.0 } else { area.y - 6.0 };
        self.roll.to = self.roll.to.clamp((area.bottom() + 6.0 - list).max(0.0), above.max((area.bottom() + 6.0 - list).max(0.0)));
    }

    fn choose(&mut self, win: Win, i: usize) {
        match self.spots.get(i).map(|(_, spot)| *spot) {
            Some(Spot::TurnOn) => {
                clips::turn_on();
                self.known = Known::Clips(Vec::new());
                self.lay_out();
            }
            Some(Spot::Clear) => {
                clips::forget_all();
                self.known = Known::Clips(Vec::new());
                self.lay_out();
            }
            Some(spot) => {
                self.taken = Some(spot);
                self.leave(win);
            }
            None => {}
        }
    }

    fn drop_clip(&mut self, i: usize) {
        if let (Known::Clips(clips), Some((_, Spot::Clip(clip)))) = (&mut self.known, self.spots.get(i)) {
            clips.remove(*clip).forget();
            let (chosen, roll) = (self.chosen, self.roll);
            self.lay_out();
            (self.chosen, self.roll) = (chosen.min(self.spots.len().saturating_sub(1)), roll);
            self.scroll(0.0);
        }
    }

    fn leave(&mut self, win: Win) {
        self.seen.to = 0.0;
        win.redraw();
    }

    /// Hands over what was chosen, once the window from before is in front again.
    fn hand_over(&self) {
        let is_ready = match (self.taken, &self.known) {
            (Some(Spot::Letter(letter)), _) => {
                if let Some(set) = self.page.letters() {
                    set.remember(letter);
                }
                true
            }
            (Some(Spot::Clip(i)), Known::Clips(clips)) => clips[i].take(),
            _ => false,
        };
        if !is_ready {
            return;
        }
        // It may have been a box that is gone by now. Then this goes to whatever Windows put in front instead.
        let is_there = unsafe { IsWindow(Some(self.back)) }.as_bool();
        let back = if is_there { self.back } else { unsafe { GetForegroundWindow() } };
        switch_to(back);
        const PATIENCE: usize = 40;
        let is_back = (0..PATIENCE).any(|_| {
            std::thread::sleep(Duration::from_millis(15));
            unsafe { GetForegroundWindow() == back }
        });
        match self.taken {
            Some(Spot::Letter(letter)) if is_back && takes_text(back) => type_text(letter),
            Some(Spot::Letter(letter)) => kit::input::copy(letter),
            Some(Spot::Clip(_)) if is_back => press_paste(),
            _ => {}
        }
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let card = Rect::new(SHADE, SHADE + 8.0 * (1.0 - self.seen.x), CARD.0, CARD.1);
        c.shadow(Rect { y: card.y + 8.0, ..card }, 16.0, 26.0, theme::shadow(80).fade(seen));
        c.fill(card, 16.0, theme::card().fade(seen));
        c.stroke(card, 16.0, 1.0, theme::shade(20).fade(seen));
        for (i, (page, name, _)) in PAGES.iter().enumerate() {
            let tab = Self::tab(i);
            let is_open = *page == self.page;
            if is_open || self.over.is_some_and(|(x, y)| tab.has(x, y)) {
                c.fill(tab, 10.0, if is_open { theme::press() } else { theme::hover() }.fade(seen));
            }
            let ink = if is_open { theme::ink() } else { theme::muted() };
            self.text.draw(c, name, Style::ui(13.0, if is_open { 600 } else { 400 }), tab.centre(), Align::Centre, ink.fade(seen));
        }
        let field = Rect::new(card.x + EDGE, SHADE + 50.0, card.w - EDGE * 2.0, 34.0);
        c.fill(field, 10.0, theme::hover().fade(seen));
        let y = field.centre().1;
        self.text.draw(c, "\u{E721}", Style::icon(13.0), (field.x + 18.0, y), Align::Centre, theme::muted().fade(seen));
        let words = Rect::new(field.x + 34.0, field.y + 6.0, field.w - 44.0, field.h - 12.0);
        if self.find.is_empty() {
            let (_, _, hint) = PAGES[self.page as usize];
            self.text.draw(c, hint, Style::ui(13.5, 400), (words.x, y), Align::Left, theme::faint().fade(seen));
        }
        self.find.draw(c, &mut self.text, Style::ui(13.5, 400), words, theme::ink().fade(seen));
        c.clipped(self.list(), |c| self.draw_list(c, seen));
        if let (Page::Symbols, Some((_, Spot::Letter(letter)))) = (self.page, self.spots.get(self.chosen)) {
            let about = letters::SYMBOLS.words(letter).map(letters::about).unwrap_or_default();
            let y = card.bottom() - FOOT / 2.0;
            self.text.draw_fit(c, &about, Style::ui(12.0, 400), (card.x + EDGE + 6.0, y), card.w - EDGE * 2.0 - 12.0, theme::muted().fade(seen));
        }
    }

    fn draw_list(&mut self, c: &mut Canvas, seen: f32) {
        let list = self.list();
        let is_near = |area: Rect| area.bottom() > list.y && area.y < list.bottom();
        for (y, name) in self.titles.clone() {
            let area = self.shown(Rect::new(EDGE + 6.0, y, 200.0, TITLE));
            if is_near(area) {
                self.text.draw(c, name, Style::ui(11.5, 600), (area.x, area.centre().1), Align::Left, theme::muted().fade(seen));
            }
        }
        for i in 0..self.spots.len() {
            let (area, spot) = self.spots[i];
            let area = self.shown(area);
            if !is_near(area) {
                continue;
            }
            let is_chosen = i == self.chosen;
            match spot {
                Spot::Letter(letter) => {
                    if is_chosen {
                        c.fill(area.inset(2.0), 9.0, theme::press().fade(seen));
                    }
                    self.draw_letter(c, letter, area, seen);
                }
                Spot::Clip(clip) => self.draw_clip(c, clip, area, is_chosen, seen),
                Spot::TurnOn | Spot::Clear => {
                    let is_main = spot == Spot::TurnOn;
                    let (back, ink) = if is_main { (theme::accent(), rgba(0xFFFFFF, 255)) } else { (if is_chosen { theme::press() } else { theme::hover() }, theme::ink()) };
                    c.fill(area, 10.0, back.fade(seen));
                    self.text.draw(c, if is_main { "Turn it on" } else { "Clear all" }, Style::ui(13.0, 500), area.centre(), Align::Centre, ink.fade(seen));
                }
            }
        }
        let said = match (self.page, &self.known) {
            (Page::Clips, Known::Off) => "Windows does not keep what you copy yet",
            (Page::Clips, Known::Denied) => "Windows does not say what was copied",
            (Page::Clips, Known::Clips(clips)) if clips.is_empty() => "What you copy from now on appears here",
            (Page::Emoji | Page::Symbols, _) | (Page::Clips, Known::Clips(_)) if self.spots.is_empty() => "Nothing found",
            _ => return,
        };
        self.text.draw(c, said, Style::ui(13.0, 400), (list.centre().0, list.y + 120.0), Align::Centre, theme::muted().fade(seen));
    }

    fn draw_letter(&mut self, c: &mut Canvas, letter: &'static str, area: Rect, seen: f32) {
        let side = (LETTER * c.scale).round().max(1.0);
        if self.painter.is_none() {
            self.painter = self.page.letters().and_then(|set| letters::Painter::new(side as usize, set).ok());
        }
        let painter = &self.painter;
        let picture = self.painted.entry(letter).or_insert_with(|| painter.as_ref()?.paint(letter).ok());
        if let Some(picture) = picture {
            let ((x, y), side) = (area.centre(), side / c.scale);
            c.sprite(picture, Rect::around(x, y, side, side), seen);
        }
    }

    fn draw_clip(&mut self, c: &mut Canvas, clip: usize, area: Rect, is_chosen: bool, seen: f32) {
        c.fill(area, 10.0, if is_chosen { theme::press() } else { theme::hover() }.fade(seen));
        let Known::Clips(clips) = &self.known else { return };
        let room = area.w - 24.0 - if is_chosen { 28.0 } else { 0.0 };
        match &clips[clip].body {
            Body::Picture(picture, (w, h)) => {
                let side = (PICTURE - 16.0).min((area.w - 60.0) / w) / h.max(0.25);
                let frame = Rect::new(area.x + 12.0, area.y + (area.h - side * h) / 2.0, side * w, side * h);
                c.clipped(frame, |c| c.sprite(picture, Rect { w: side, h: side, ..frame }, seen));
            }
            Body::Words(words) => {
                let style = Style::ui(13.0, 400);
                let first = self.text.prefix(words, "", style, room).min(words.len());
                // A line ends between words if it can.
                let end = if first < words.len() { words[..first].rfind(' ').map_or(first, |space| space + 1) } else { first };
                let (one, two) = words.split_at(end);
                let (x, y) = (area.x + 12.0, area.centre().1);
                if two.is_empty() {
                    self.text.draw_fit(c, one, style, (x, y), room, theme::ink().fade(seen));
                } else {
                    self.text.draw_fit(c, one.trim_end(), style, (x, y - 9.5), room, theme::ink().fade(seen));
                    self.text.draw_fit(c, two, style, (x, y + 9.5), room, theme::ink().fade(seen));
                }
            }
            Body::Files(names) => {
                self.text.draw(c, "\u{E8B7}", Style::icon(15.0), (area.x + 22.0, area.centre().1), Align::Centre, theme::accent().fade(seen));
                self.text.draw_fit(c, names, Style::ui(13.0, 400), (area.x + 42.0, area.centre().1), room - 30.0, theme::ink().fade(seen));
            }
        }
        if is_chosen {
            let cross = Self::cross(area);
            let is_over = self.over.is_some_and(|(x, y)| cross.has(x, y));
            let ink = if is_over { theme::danger() } else { theme::muted() };
            self.text.draw(c, "\u{E711}", Style::icon(11.0), cross.centre(), Align::Centre, ink.fade(seen));
        }
    }
}

/// Nobody can write on the desktop.
pub(crate) fn takes_text(window: HWND) -> bool {
    !window.is_invalid() && !kit::sight::is_desktop_part(window)
}

pub(crate) fn press(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

pub(crate) fn stroke(key: VIRTUAL_KEY, unit: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: key, wScan: unit, dwFlags: flags, ..Default::default() } } }
}

pub(crate) fn type_text(text: &str) {
    let both = |unit| [stroke(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE), stroke(VIRTUAL_KEY(0), unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)];
    press(&text.encode_utf16().flat_map(both).collect::<Vec<_>>());
}

fn press_paste() {
    let down = KEYBD_EVENT_FLAGS(0);
    press(&[stroke(VK_CONTROL, 0, down), stroke(VK_V, 0, down), stroke(VK_V, 0, KEYEVENTF_KEYUP), stroke(VK_CONTROL, 0, KEYEVENTF_KEYUP)]);
}

fn read(win: Win) {
    let window = win.hwnd.0 as isize;
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let known = if clips::is_on() { clips::read().map_or(Known::Denied, Known::Clips) } else { Known::Off };
        *FOUND.lock().unwrap() = Some(known);
        Win { hwnd: HWND(window as *mut _) }.post(READ, 0, 0);
    });
}

impl View for Insert {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(READ, 1, _) => return read(win),
            Event::User(READ, ..) => {
                self.known = FOUND.lock().unwrap().take().unwrap_or(Known::Denied);
                if self.page == Page::Clips {
                    self.lay_out();
                }
            }
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => self.leave(win),
                VK_RETURN => self.choose(win, self.chosen),
                VK_TAB => self.turn_to(PAGES[(self.page as usize + 1) % PAGES.len()].0),
                key @ (VK_UP | VK_DOWN) => self.walk(key),
                key @ (VK_LEFT | VK_RIGHT) if self.page != Page::Clips && !key_down(VK_SHIFT) => self.walk(key),
                VK_DELETE if self.find.is_empty() => self.drop_clip(self.chosen),
                _ => {
                    if self.find.key(key) {
                        self.lay_out();
                    }
                }
            },
            Event::Char(letter) if !letter.is_control() => {
                self.find.char(letter);
                self.lay_out();
            }
            Event::Wheel(by) => self.scroll(-by * CELL * 2.0),
            Event::Leave => self.over = None,
            Event::Move(x, y) => {
                // The panel may open right under a pointer that rests.
                if self.over.replace((x, y)).is_some_and(|before| before != (x, y)) {
                    self.chosen = self.at(x, y).unwrap_or(self.chosen);
                }
            }
            Event::Down(Button::Left, x, y) => {
                if let Some(i) = (0..PAGES.len()).find(|i| Self::tab(*i).has(x, y)) {
                    self.turn_to(PAGES[i].0);
                } else if let Some(i) = self.at(x, y) {
                    let is_cross = matches!(self.spots[i].1, Spot::Clip(_)) && Self::cross(self.shown(self.spots[i].0)).has(x, y);
                    if is_cross { self.drop_clip(i) } else { self.choose(win, i) }
                }
            }
            Event::Active(false) => self.leave(win),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.2, 0.86) | self.roll.step(dt, 0.2, 1.0);
        self.draw(canvas);
        if self.seen.to == 0.0 && self.seen.x < 0.03 {
            win.hide();
            self.hand_over();
            kit::window::quit();
        }
        moving
    }
}

/// `--shot-insert`
pub fn shot(page: &str, path: &str) -> std::io::Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    kit::settings::Settings::load();
    let mut insert = Insert::new(Page::named(page), HWND::default());
    if page == "off" {
        (insert.page, insert.known) = (Page::Clips, Known::Off);
        insert.lay_out();
    }
    (insert.seen, insert.chosen) = (Spring::at(1.0), 9);
    let (w, h) = size();
    let mut canvas = Canvas::new(w as i32, h as i32);
    insert.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_opens_where_there_is_room() {
        let area = Rect::new(0.0, 0.0, 1920.0, 1080.0);
        let card = |x, y| {
            let at = place(area, (x, y), size());
            Rect::new(at.x + SHADE, at.y + SHADE, CARD.0, CARD.1)
        };
        assert!(card(400.0, 200.0).y > 200.0);
        assert!(card(400.0, 1000.0).bottom() < 1000.0, "above the line that is written");
        for (x, y) in [(0.0, 0.0), (1919.0, 1079.0), (0.0, 1079.0), (1919.0, 0.0), (900.0, 540.0)] {
            let card = card(x, y);
            assert!(card.x >= 0.0 && card.right() <= 1920.0 && card.y >= 0.0 && card.bottom() <= 1080.0, "{x} {y}");
        }
    }

    #[test]
    fn the_arrows_go_from_row_to_row() {
        let mut insert = Insert::new(Page::Emoji, HWND::default());
        "heart".chars().for_each(|letter| insert.find.char(letter));
        insert.lay_out();
        insert.walk(VK_RIGHT);
        let from = insert.spots[insert.chosen].0;
        insert.walk(VK_DOWN);
        let to = insert.spots[insert.chosen].0;
        assert!(to.y > from.y && (to.x - from.x).abs() < CELL * 1.5);
        insert.walk(VK_UP);
        assert_eq!(insert.spots[insert.chosen].0.y, from.y);
        (0..500).for_each(|_| insert.walk(VK_DOWN));
        assert!(insert.roll.to + insert.list().h <= insert.long.max(insert.list().h) + 6.0);
    }
}
