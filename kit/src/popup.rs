//! The suite's own menus: they open where the mouse is, with menus inside of menus, pictures, ticks and the keyboard.

use crate::canvas::{rgba, Canvas, Rect, Sprite};
use crate::window::{self, monitor_area, monitor_at, Button, Event, View, Win};
use crate::{scale, theme, Align, Spring, Style, Text};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);
const HIGH: f32 = 28.0;
const GAP: f32 = 11.0;
const PAD: f32 = 6.0;
/// Room around the card for its shadow.
const MARGIN: f32 = 26.0;
const PICTURE: f32 = 16.0;
const WIDEST: f32 = 430.0;

const HOVER: usize = 1;
/// How long the mouse has to rest on an entry before the menu in it opens.
const REST: u32 = 90;
/// On the way to a menu that is open the mouse may cross other entries.
const DETOUR: u32 = 280;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Mark {
    #[default]
    None,
    Tick,
    Dot,
}

/// What lies in an entry.
#[derive(Default)]
pub enum More {
    #[default]
    None,
    Items(Vec<Item>),
    /// Is only found out once somebody looks.
    Later(Box<dyn FnOnce() -> Vec<Item>>),
}

/// An entry, or a line if it has no name.
#[derive(Default)]
pub struct Item {
    /// What `show` returns for it. Those with a menu of their own need none.
    pub id: u32,
    pub name: String,
    pub keys: String,
    /// Picks it on the keyboard.
    pub letter: Option<char>,
    pub mark: Mark,
    pub off: bool,
    pub picture: Option<Sprite>,
    pub glyph: Option<&'static str>,
    pub more: More,
}

impl Item {
    pub fn new(id: u32, name: impl Into<String>) -> Self {
        Self { id, name: name.into(), ..Self::default() }
    }

    pub fn line() -> Self {
        Self::default()
    }

    /// Reads a name as Windows' menus have it: with an `&` before its letter and the keys after a tab.
    pub fn read(id: u32, label: &str) -> Self {
        let (label, keys) = label.split_once('\t').unwrap_or((label, ""));
        let (mut name, mut letter, mut marked) = (String::new(), None, false);
        for c in label.chars() {
            if c == '&' && !marked {
                marked = true;
                continue;
            }
            if marked && c != '&' {
                letter = c.to_lowercase().next();
            }
            marked = false;
            name.push(c);
        }
        Self { id, name, keys: keys.into(), letter, ..Self::default() }
    }

    pub fn glyph(mut self, glyph: &'static str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn mark(mut self, mark: Mark, on: bool) -> Self {
        self.mark = if on { mark } else { Mark::None };
        self
    }

    pub fn keys(mut self, keys: impl Into<String>) -> Self {
        self.keys = keys.into();
        self
    }

    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    pub fn with(mut self, items: Vec<Item>) -> Self {
        self.more = More::Items(items);
        self
    }

    pub fn is_line(&self) -> bool {
        self.name.is_empty()
    }

    fn opens(&self) -> bool {
        !matches!(self.more, More::None)
    }

    fn is_free(&self) -> bool {
        !self.is_line() && !self.off
    }
}

struct Level {
    win: Win,
    items: Vec<Item>,
    /// The size of its card, and how much of the menu is above it.
    size: (f32, f32),
    above: f32,
    over: Option<usize>,
    /// The entry of the menu before that it belongs to.
    of: usize,
    /// It opens upwards.
    up: bool,
    open: Spring,
    mouse: (f32, f32),
}

#[derive(Default)]
struct Model {
    levels: Vec<Level>,
    picked: Option<u32>,
    /// A button was pressed in here, so letting it go picks something.
    pressed: bool,
    /// The level and entry that wait for the mouse to rest.
    waits: Option<(usize, usize)>,
}

type Shared = Rc<RefCell<Model>>;

struct Sheet {
    model: Shared,
    deep: usize,
}

thread_local! {
    static TEXT: RefCell<Text> = RefCell::new(Text::new());
    /// The windows of the open menu, the window it belongs to, and whether a click beside it has closed it.
    static OPEN: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
    static OWNER: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static GONE: Cell<bool> = const { Cell::new(false) };
}

/// Lines at the ends or beside each other say nothing.
pub fn tidy(items: &mut Vec<Item>) {
    let mut before = true;
    items.retain(|item| {
        let line = item.is_line();
        let keep = !(line && before);
        before = line;
        keep
    });
    if items.last().is_some_and(Item::is_line) {
        items.pop();
    }
}

/// Shows a menu and returns the id of what was picked. Everything else goes on meanwhile.
pub fn show(owner: Win, at: POINT, mut items: Vec<Item>) -> Option<u32> {
    tidy(&mut items);
    if items.is_empty() {
        return None;
    }
    let model = Shared::default();
    let root = Rect::new(at.x as f32, at.y as f32, 0.0, 0.0);
    GONE.set(false);
    OWNER.set(owner.hwnd);
    let front = unsafe { GetForegroundWindow() };
    open(&model, items, root, 0);
    let first = model.borrow().levels.first().map(|level| level.win.hwnd)?;
    let watch = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(beside), None, 0) };
    let keys = window::redirect_keys(Some(first));
    let done = || GONE.get() || model.try_borrow().is_ok_and(|model| model.picked.is_some() || model.levels.is_empty()) || unsafe { GetForegroundWindow() } != front;
    window::modal(|| window::run_until(done));
    window::redirect_keys(keys);
    if let Ok(watch) = watch {
        let _ = unsafe { UnhookWindowsHookEx(watch) };
    }
    close(&model, 0);
    let picked = model.borrow().picked;
    picked
}

/// Notices clicks anywhere beside the menu.
unsafe extern "system" fn beside(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let is_press = matches!(w.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN);
    if code == HC_ACTION as i32 && is_press {
        let under = WindowFromPoint((*(l.0 as *const MSLLHOOKSTRUCT)).pt);
        if !OPEN.with_borrow(|open| open.contains(&under)) {
            GONE.set(true);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
            // In the window it belongs to, such a click only closes the menu.
            if GetAncestor(under, GA_ROOT) == OWNER.get() && w.0 as u32 == WM_LBUTTONDOWN {
                return LRESULT(1);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

fn close(model: &Shared, from: usize) {
    let mut left = model.borrow_mut();
    left.waits = None;
    let from = from.min(left.levels.len());
    let gone = left.levels.split_off(from);
    drop(left);
    for level in gone {
        OPEN.with_borrow_mut(|open| open.retain(|window| *window != level.win.hwnd));
        level.win.hide();
        level.win.close();
    }
}

/// How large the card for `items` is.
fn measure(items: &[Item]) -> (f32, f32) {
    let left = left_of(items);
    let wide = TEXT.with_borrow_mut(|text| {
        let of = |item: &Item, text: &mut Text| {
            let keys = if item.keys.is_empty() { 0.0 } else { text.width(&item.keys, SMALL) + 26.0 };
            text.width(&item.name, PLAIN) + keys + if item.opens() { 26.0 } else { 0.0 }
        };
        items.iter().map(|item| of(item, text)).fold(0.0, f32::max)
    });
    let high: f32 = items.iter().map(height).sum();
    ((wide + left + 16.0 + PAD * 2.0).clamp(150.0, WIDEST).ceil(), high + PAD * 2.0)
}

fn height(item: &Item) -> f32 {
    if item.is_line() { GAP } else { HIGH }
}

/// Where the names begin: pictures and ticks have a column of their own, if there are any.
fn left_of(items: &[Item]) -> f32 {
    let has = items.iter().any(|item| item.mark != Mark::None || item.picture.is_some() || item.glyph.is_some());
    if has { 36.0 } else { 12.0 }
}

/// Opens a menu beside `from`, which is an entry on the screen or just a point, in real pixels.
fn open(model: &Shared, items: Vec<Item>, from: Rect, of: usize) {
    let deep = model.borrow().levels.len();
    let monitor = monitor_at(POINT { x: from.x as i32, y: from.y as i32 });
    let (screen, scale) = (monitor_area(monitor, true), scale::of_monitor(monitor));
    let size = scale::at(scale, || measure(&items));
    let size = (size.0, size.1.min(screen.h / scale - 16.0));
    let (wide, high, edge) = (size.0 * scale, size.1 * scale, 4.0 * scale);
    let fits = from.right() + wide <= screen.right() - edge;
    let x = if fits { from.right() } else if from.x - wide >= screen.x + edge { from.x - wide } else { screen.right() - edge - wide };
    let up = from.y + high > screen.bottom() - edge;
    let y = match (up, deep) {
        // At the mouse it opens to the other side; beside an entry it only moves up as far as it has to.
        (true, 0) if from.y - high >= screen.y + edge => from.y - high,
        (true, _) => screen.bottom() - edge - high,
        _ => from.y,
    };
    let sheet = Sheet { model: model.clone(), deep };
    let Ok(win) = Win::overlay("ksuite menu", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(sheet)) else { return };
    OPEN.with_borrow_mut(|open| open.push(win.hwnd));
    let level = Level { win, items, size, above: 0.0, over: None, of, up, open: Spring { x: 0.0, v: 0.0, to: 1.0 }, mouse: (-1.0, -1.0) };
    model.borrow_mut().levels.push(level);
    let room = MARGIN * scale;
    win.place((x - room).round() as i32, (y - room).round() as i32, (wide + room * 2.0) as i32, (high + room * 2.0) as i32);
    win.show(SW_SHOWNOACTIVATE);
}

impl Level {
    fn card(&self) -> Rect {
        Rect::new(MARGIN, MARGIN, self.size.0, self.size.1)
    }

    /// The entries and where they are in the window.
    fn areas(&self) -> impl Iterator<Item = (usize, Rect)> + '_ {
        let mut y = MARGIN + PAD - self.above;
        self.items.iter().enumerate().map(move |(i, item)| {
            let area = Rect::new(MARGIN + PAD, y, self.size.0 - PAD * 2.0, height(item));
            y = area.bottom();
            (i, area)
        })
    }

    fn at(&self, x: f32, y: f32) -> Option<usize> {
        self.card().has(x, y).then(|| self.areas().find(|(i, area)| area.has(x, y) && self.items[*i].is_free())).flatten().map(|(i, _)| i)
    }

    fn most_above(&self) -> f32 {
        (self.items.iter().map(height).sum::<f32>() + PAD * 2.0 - self.size.1).max(0.0)
    }

    fn scroll(&mut self, by: f32) {
        self.above = (self.above + by).clamp(0.0, self.most_above());
    }

    /// The next entry that can be picked, around the end if it has to be.
    fn next(&self, back: bool) -> Option<usize> {
        let count = self.items.len();
        let start = self.over.unwrap_or(if back { 0 } else { count - 1 });
        (1..=count).map(|step| (start + if back { count * 2 - step } else { step }) % count).find(|i| self.items[*i].is_free())
    }

    /// Goes to an entry and brings it into view.
    fn go(&mut self, to: usize) {
        self.over = Some(to);
        let card = self.card();
        let Some((_, area)) = self.areas().find(|(i, _)| *i == to) else { return };
        let (over, under) = (card.y + PAD - area.y, area.bottom() - card.bottom() + PAD);
        self.scroll(if over > 0.0 { -over } else { under.max(0.0) });
    }

    fn draw(&mut self, c: &mut Canvas, text: &mut Text, child: Option<usize>, dt: f32) -> bool {
        let moving = self.open.step(dt, 0.17, 1.0);
        let seen = self.open.x.clamp(0.0, 1.0);
        c.clear(rgba(0x000000, 0));
        let way = (1.0 - seen) * if self.up { 7.0 } else { -7.0 };
        let card = Rect { y: self.card().y + way, ..self.card() };
        c.shadow(Rect { y: card.y + 5.0, ..card }, 13.0, 20.0, rgba(0x000000, 62).fade(seen));
        c.fill(card, 12.0, theme::raised().fade(seen));
        c.stroke(card, 12.0, 1.0, theme::line().fade(seen));
        let left = left_of(&self.items);
        let areas: Vec<(usize, Rect)> = self.areas().filter(|(_, area)| area.bottom() > MARGIN && area.y < MARGIN + self.size.1).collect();
        c.clipped(card.inset(1.0), |c| {
            for (i, area) in areas {
                let (item, area) = (&self.items[i], Rect { y: area.y + way, ..area });
                let y = area.centre().1;
                if item.is_line() {
                    c.fill(Rect::new(area.x + 8.0, y.floor(), area.w - 16.0, 1.0), 0.0, theme::line().fade(seen));
                    continue;
                }
                if self.over == Some(i) || child == Some(i) {
                    c.fill(area, 7.0, theme::hover().fade(seen));
                }
                let shown = seen * if item.off { 0.4 } else { 1.0 };
                let ink = theme::ink().fade(shown);
                let middle = area.x + 16.0;
                match (item.mark, &item.picture, item.glyph) {
                    (Mark::Tick, ..) => _ = text.draw(c, "\u{E73E}", Style::icon(12.0), (middle, y), Align::Centre, theme::accent().fade(shown)),
                    (Mark::Dot, ..) => c.fill(Rect::around(middle, y, 6.0, 6.0), 3.0, theme::accent().fade(shown)),
                    (_, Some(picture), _) => c.sprite(picture, Rect::around(middle, y, PICTURE, PICTURE), shown),
                    (_, _, Some(glyph)) => _ = text.draw(c, glyph, Style::icon(14.0), (middle, y), Align::Centre, theme::muted().fade(shown)),
                    _ => {}
                }
                let mut right = area.right() - 10.0;
                if item.opens() {
                    text.draw(c, "\u{E76C}", Style::icon(9.0), (right, y), Align::Right, theme::muted().fade(shown));
                    right -= 20.0;
                }
                if !item.keys.is_empty() {
                    right -= text.draw(c, &item.keys, SMALL, (right, y - 0.5), Align::Right, theme::muted().fade(shown)) + 14.0;
                }
                text.draw_fit(c, &item.name, PLAIN, (area.x + left - PAD + 4.0, y - 0.5), right - area.x - left + PAD, ink);
            }
        });
        for (more, y, glyph) in [(self.above > 0.5, card.y + 9.0, "\u{E70E}"), (self.above < self.most_above() - 0.5, card.bottom() - 9.0, "\u{E70D}")] {
            if more {
                let bar = Rect::around(card.centre().0, y, card.w - 2.0, 16.0);
                c.fill(bar, 8.0, theme::raised().fade(seen));
                text.draw(c, glyph, Style::icon(8.0), bar.centre(), Align::Centre, theme::muted().fade(seen));
            }
        }
        moving
    }
}

impl Sheet {
    /// Opens the menu in an entry, unless it is open already. `enter` goes to its first entry.
    fn enter(&self, deep: usize, at: usize, enter: bool) {
        let is_open = self.model.borrow().levels.get(deep + 1).is_some_and(|level| level.of == at);
        if !is_open {
            close(&self.model, deep + 1);
            let mut model = self.model.borrow_mut();
            let Some(level) = model.levels.get_mut(deep) else { return };
            let Some((_, area)) = level.areas().find(|(i, _)| *i == at) else { return };
            let place = level.win.screen(area.x, area.y - PAD);
            let (win, scale) = (level.win, level.win.scale());
            let from = Rect::new(place.x as f32 - 2.0 * scale, place.y as f32, (area.w + 4.0) * scale, area.h * scale);
            // Taken out while it is found out, because that can run a message loop of its own.
            let more = std::mem::take(&mut level.items[at].more);
            drop(model);
            let mut items = match more {
                More::None => return,
                More::Items(items) => items,
                More::Later(find) => find(),
            };
            tidy(&mut items);
            let copy: Vec<Item> = items.iter().map(Item::twin).collect();
            if let Some(level) = self.model.borrow_mut().levels.get_mut(deep) {
                level.items[at].more = More::Items(copy);
            }
            if items.is_empty() {
                return;
            }
            open(&self.model, items, from, at);
            win.redraw();
        }
        if enter {
            if let Some(level) = self.model.borrow_mut().levels.get_mut(deep + 1) {
                level.over = None;
                level.over = level.next(false);
                level.win.redraw();
            }
        }
    }

    fn pick(&self, deep: usize, at: usize) {
        let mut model = self.model.borrow_mut();
        let Some(item) = model.levels.get(deep).and_then(|level| level.items.get(at)) else { return };
        if !item.is_free() {
            return;
        }
        if item.opens() {
            drop(model);
            return self.enter(deep, at, false);
        }
        model.picked = Some(item.id);
    }

    fn moved(&self, win: Win, x: f32, y: f32) {
        let mut model = self.model.borrow_mut();
        let child = model.levels.get(self.deep + 1).map(|level| level.of);
        let Some(level) = model.levels.get_mut(self.deep) else { return };
        // Windows also says so when only the window has come under the mouse.
        let (px, py) = std::mem::replace(&mut level.mouse, (x, y));
        let over = level.at(x, y);
        if (px, py) == (x, y) || level.over == over {
            return;
        }
        level.over = over;
        let towards = child.is_some() && x > px && (y - py).abs() < (x - px) * 2.5;
        model.waits = over.map(|at| (self.deep, at));
        win.timer(HOVER, if towards { DETOUR } else { REST }, 0);
        // The entries that led here stay lit.
        let above: Vec<(usize, usize)> = model.levels.iter().skip(1).take(self.deep).map(|level| level.of).enumerate().collect();
        for (deep, of) in above {
            model.levels[deep].over = Some(of);
            model.levels[deep].win.redraw();
        }
    }

    fn rested(&self) {
        let Some((deep, at)) = self.model.borrow_mut().waits.take() else { return };
        let (still, opens) = self.model.borrow().levels.get(deep).map_or((false, false), |level| (level.over == Some(at), level.items[at].opens()));
        if still && opens {
            self.enter(deep, at, false);
        } else if still {
            close(&self.model, deep + 1);
        }
    }

    fn key(&self, key: VIRTUAL_KEY) {
        let mut model = self.model.borrow_mut();
        let Some(level) = model.levels.last_mut() else { return };
        let over = level.over;
        level.win.redraw();
        let deep = model.levels.len() - 1;
        let level = &mut model.levels[deep];
        match key {
            VK_DOWN | VK_UP => {
                if let Some(next) = level.next(key == VK_UP) {
                    level.go(next);
                }
            }
            VK_HOME | VK_END => {
                level.over = None;
                if let Some(next) = level.next(key == VK_END) {
                    level.go(next);
                }
            }
            VK_RIGHT => {
                if let Some(at) = over.filter(|at| level.items[*at].opens()) {
                    drop(model);
                    self.enter(deep, at, true);
                }
            }
            VK_LEFT if deep > 0 => {
                drop(model);
                close(&self.model, deep);
            }
            VK_ESCAPE | VK_MENU | VK_F10 => {
                drop(model);
                close(&self.model, if key == VK_ESCAPE { deep } else { 0 });
            }
            VK_RETURN | VK_SPACE => {
                let Some(at) = over else { return };
                let opens = level.items[at].opens();
                drop(model);
                if opens { self.enter(deep, at, true) } else { self.pick(deep, at) }
            }
            _ => {}
        }
    }

    /// Letters go to the entry that is marked with them, or else to the next that begins with them.
    fn letter(&self, c: char) {
        let c = c.to_lowercase().next().unwrap_or(c);
        let mut model = self.model.borrow_mut();
        let deep = model.levels.len().saturating_sub(1);
        let Some(level) = model.levels.last_mut() else { return };
        let marked: Vec<usize> = (0..level.items.len()).filter(|i| level.items[*i].is_free() && level.items[*i].letter == Some(c)).collect();
        if let [only] = marked[..] {
            level.go(only);
            let opens = level.items[only].opens();
            drop(model);
            return if opens { self.enter(deep, only, true) } else { self.pick(deep, only) };
        }
        let count = level.items.len();
        let start = level.over.map_or(0, |over| over + 1);
        let begins = |i: &usize| level.items[*i].is_free() && level.items[*i].name.to_lowercase().starts_with(c);
        if let Some(next) = (0..count).map(|step| (start + step) % count).find(begins) {
            level.go(next);
            level.win.redraw();
        }
    }
}

impl Item {
    /// The same entry once more, as far as it can be had twice.
    fn twin(&self) -> Self {
        let more = match &self.more {
            More::Items(items) => More::Items(items.iter().map(Item::twin).collect()),
            _ => More::None,
        };
        Self { id: self.id, name: self.name.clone(), keys: self.keys.clone(), letter: self.letter, mark: self.mark, off: self.off, picture: self.picture.clone(), glyph: self.glyph, more }
    }
}

impl View for Sheet {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => self.moved(win, x, y),
            Event::Leave => {
                let mut model = self.model.borrow_mut();
                let child = model.levels.get(self.deep + 1).map(|level| level.of);
                if let Some(level) = model.levels.get_mut(self.deep) {
                    level.over = child;
                }
                model.waits = None;
            }
            Event::Timer(HOVER) => {
                win.stop_timer(HOVER);
                self.rested();
            }
            Event::Down(..) | Event::Double(..) => self.model.borrow_mut().pressed = true,
            Event::Up(Button::Left | Button::Right, x, y) => {
                let model = self.model.borrow();
                let at = model.levels.get(self.deep).filter(|_| model.pressed).and_then(|level| level.at(x, y));
                drop(model);
                at.into_iter().for_each(|at| self.pick(self.deep, at));
            }
            Event::Wheel(by) => {
                if let Some(level) = self.model.borrow_mut().levels.get_mut(self.deep) {
                    level.scroll(-by * HIGH * 2.0);
                }
            }
            Event::Key(key) => self.key(VIRTUAL_KEY(key)),
            Event::Char(c) if !c.is_control() && c != ' ' => self.letter(c),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        let mut model = self.model.borrow_mut();
        let child = model.levels.get(self.deep + 1).map(|level| level.of);
        let Some(level) = model.levels.get_mut(self.deep) else { return false };
        TEXT.with_borrow_mut(|text| level.draw(c, text, child, dt))
    }
}

/// Draws a menu, and the one in its entry `inside`, for a look at it without a window.
pub fn picture(mut items: Vec<Item>, over: Option<&str>, inside: Option<&str>) -> Canvas {
    tidy(&mut items);
    let find = |name: Option<&str>| items.iter().position(|item| Some(item.name.as_str()) == name);
    let (over, inside) = (find(over), find(inside));
    let nowhere = Win { hwnd: HWND::default() };
    let level = |items: Vec<Item>, over| Level { size: measure(&items), items, win: nowhere, above: 0.0, over, of: 0, up: false, open: Spring::at(1.0), mouse: (0.0, 0.0) };
    let mut first = level(items, over);
    let mut second = inside.and_then(|at| match std::mem::take(&mut first.items[at].more) {
        More::Items(mut items) => {
            tidy(&mut items);
            first.items[at].more = More::Items(Vec::new());
            Some((level(items, None), first.areas().nth(at)?.1.y - MARGIN - PAD))
        }
        _ => None,
    });
    let wide = first.size.0 + MARGIN * 2.0 + second.as_ref().map_or(0.0, |(level, _)| level.size.0);
    let high = (first.size.1 + MARGIN * 2.0).max(second.as_ref().map_or(0.0, |(level, y)| y + level.size.1 + MARGIN * 2.0));
    let mut whole = Canvas::new(wide as i32, high as i32);
    whole.clear(theme::page());
    let mut lay = |level: &mut Level, x: f32, y: f32, child| {
        let mut c = Canvas::new((level.size.0 + MARGIN * 2.0) as i32, (level.size.1 + MARGIN * 2.0) as i32);
        TEXT.with_borrow_mut(|text| level.draw(&mut c, text, child, 0.0));
        let (px, w, scale) = (c.pixels().to_vec(), c.real_size().0, c.scale);
        whole.pixels_over(&px, w, (x * scale) as i32, (y * scale) as i32, 1.0);
    };
    lay(&mut first, 0.0, 0.0, inside);
    if let Some((level, y)) = &mut second {
        lay(level, first.size.0 - 4.0, *y, None);
    }
    whole
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<Item> {
        vec![Item::new(1, "First"), Item::line(), Item::new(2, "Second").off(true), Item::read(3, "Thi&rd\tCtrl+T"), Item::new(0, "More").with(vec![Item::new(4, "Inside")])]
    }

    fn level(items: Vec<Item>) -> Level {
        Level { size: measure(&items), items, win: Win { hwnd: HWND::default() }, above: 0.0, over: None, of: 0, up: false, open: Spring::at(1.0), mouse: (0.0, 0.0) }
    }

    #[test]
    fn names_are_read_as_windows_writes_them() {
        let item = Item::read(1, "Save && c&lose\tAlt+F4");
        assert_eq!((item.name.as_str(), item.keys.as_str(), item.letter), ("Save & close", "Alt+F4", Some('l')));
    }

    #[test]
    fn lines_only_stand_between_entries() {
        let mut all = vec![Item::line(), Item::new(1, "A"), Item::line(), Item::line(), Item::new(2, "B"), Item::line()];
        tidy(&mut all);
        assert_eq!(all.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(), ["A", "", "B"]);
    }

    #[test]
    fn the_keyboard_skips_what_cannot_be_picked() {
        let mut level = level(items());
        let mut way = Vec::new();
        for _ in 0..4 {
            level.over = level.next(false);
            way.push(level.over.unwrap());
        }
        assert_eq!(way, [0, 3, 4, 0]);
        assert_eq!(level.next(true), Some(4));
    }

    #[test]
    fn a_long_menu_scrolls_to_what_is_chosen() {
        let mut level = level((1..60).map(|i| Item::new(i, format!("Entry {i}"))).collect());
        level.size.1 = 300.0;
        level.go(58);
        assert!((level.above - level.most_above()).abs() < 1.0);
        level.go(0);
        assert_eq!(level.above, 0.0);
    }

    #[test]
    fn every_entry_is_where_it_is_drawn() {
        let level = level(items());
        let spots: Vec<Option<usize>> = level.areas().map(|(_, area)| level.at(area.centre().0, area.centre().1)).collect();
        assert_eq!(spots, [Some(0), None, None, Some(3), Some(4)]);
        assert_eq!(level.at(2.0, 2.0), None);
    }

    /// Does one thing after another while a menu is open.
    struct Script(Vec<(u32, Box<dyn FnOnce()>)>);

    impl View for Script {
        fn event(&mut self, win: Win, event: Event) {
            if let Event::Timer(_) = event {
                let (_, step) = self.0.remove(0);
                step();
                match self.0.first() {
                    Some((wait, _)) => win.timer(1, *wait, 0),
                    None => win.stop_timer(1),
                }
            }
        }

        fn frame(&mut self, _: Win, _: &mut Canvas, _: f32) -> bool {
            false
        }
    }

    fn opened() -> Vec<Win> {
        OPEN.with_borrow(|open| open.iter().map(|hwnd| Win { hwnd: *hwnd }).collect())
    }

    /// What the script does with the mouse: entry `at` of a menu as `items` makes it.
    fn over(deep: usize, items: fn() -> Vec<Item>, at: usize, click: bool) -> Box<dyn FnOnce()> {
        Box::new(move || {
            let (x, y) = level(items()).areas().nth(at).unwrap().1.centre();
            let win = opened()[deep];
            win.tell(Event::Move(x, y));
            if click {
                win.tell(Event::Down(Button::Left, x, y));
                win.tell(Event::Up(Button::Left, x, y));
            }
        })
    }

    fn run(script: Vec<(u32, Box<dyn FnOnce()>)>) -> Option<u32> {
        crate::window::init();
        let first = script[0].0;
        let owner = Win::overlay("menu test", WS_EX_NOACTIVATE, Box::new(Script(script))).unwrap();
        owner.timer(1, first, 0);
        let picked = show(owner, POINT { x: 300, y: 300 }, items());
        owner.close();
        assert!(opened().is_empty());
        picked
    }

    #[test]
    fn the_mouse_opens_and_picks() {
        use windows::Win32::System::StationsAndDesktops::*;
        unsafe {
            let desktop = CreateDesktopW(windows::core::w!("ksuite menu test"), None, None, DESKTOP_CONTROL_FLAGS(0), 0x1000_0000, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
        }
        fn inside() -> Vec<Item> {
            vec![Item::new(4, "Inside")]
        }
        let count = |wanted: usize| -> Box<dyn FnOnce()> { Box::new(move || assert_eq!(opened().len(), wanted)) };
        let key = |key: VIRTUAL_KEY| -> Box<dyn FnOnce()> { Box::new(move || opened()[0].tell(Event::Key(key.0))) };
        assert_eq!(run(vec![(50, over(0, items, 3, true))]), Some(3), "a click picks");
        assert_eq!(run(vec![(50, over(0, items, 4, false)), (400, count(2)), (10, over(1, inside, 0, true))]), Some(4), "resting on an entry opens it");
        assert_eq!(run(vec![(50, over(0, items, 4, false)), (400, count(2)), (10, over(0, items, 0, false)), (500, count(1)), (10, key(VK_ESCAPE))]), None, "going elsewhere closes it");
        assert_eq!(run(vec![(50, over(0, items, 2, true)), (50, count(1)), (10, key(VK_ESCAPE))]), None, "what is off stays");
        assert_eq!(run(vec![(50, key(VK_UP)), (10, key(VK_RIGHT)), (50, count(2)), (10, key(VK_LEFT)), (50, count(1)), (10, key(VK_RETURN)), (50, count(2)), (10, key(VK_RETURN))]), Some(4), "the keyboard goes in and out");
        assert_eq!(run(vec![(50, Box::new(|| opened()[0].tell(Event::Char('r'))))]), Some(3), "a letter picks");
    }
}
