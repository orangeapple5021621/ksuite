//! The still picture over all screens, in which the user marks what they want of it.

use crate::bar::{self, Bar, Press};
use crate::grab::{both, has, is_empty, moved, together, Desk, Screen, Shot};
use crate::native;
use crate::shape::{cut_out, round_off};
use crate::wishes::Wishes;
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::w;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Area,
    Free,
    Screen,
    Text,
    Colour,
    Film,
}

#[derive(PartialEq, Debug)]
pub enum Taken {
    Nothing,
    Picture(Shot),
    Text(Shot),
    Colour(u32),
    /// Where on the screen.
    Film(RECT),
    /// Not yet, but in so many seconds.
    Later(Mode, u32),
    /// The folder with all pictures.
    Folder,
}

/// How dark it is where nothing is marked, out of 256.
const DIM: f32 = 132.0;
/// A hand that shakes this much while it clicks draws no area yet.
const SHAKE: i32 = 4;
const LOUPE: f32 = 132.0;
/// Room for the white line around it.
const FRAME: f32 = 2.0;
/// So many pixels of the screen are seen across the loupe.
const SEEN: i32 = 11;

/// What was chosen in the bar, for all screens that have one of their own.
pub type Agreed = Rc<RefCell<(Mode, Wishes)>>;

pub struct Choose {
    desk: Desk,
    windows: Vec<(HWND, RECT)>,
    pub wishes: Wishes,
    mode: Mode,
    agreed: Agreed,
    /// There is another one on each of the other screens.
    is_shared: bool,
    at: POINT,
    from: Option<POINT>,
    drags: bool,
    /// What is marked, and how it glides there.
    aim: RECT,
    edges: [Spring; 4],
    trail: Vec<POINT>,
    dark: Spring,
    bar: Bar,
    text: Text,
    /// The things that lay over the picture in the last frame.
    before: Vec<(RECT, u64)>,
    touched: Option<Rect>,
    was_active: bool,
    done: Option<Box<dyn FnOnce(Taken)>>,
}

impl Choose {
    /// `done` has to close the window.
    pub fn new(desk: Desk, windows: Vec<(HWND, RECT)>, agreed: Agreed, is_shared: bool, done: impl FnOnce(Taken) + 'static) -> Self {
        let (mode, wishes) = agreed.borrow().clone();
        let windows = windows.into_iter().map(|(window, area)| (window, desk.inside(area))).collect();
        Self {
            desk,
            windows,
            wishes,
            mode,
            agreed,
            is_shared,
            at: POINT::default(),
            from: None,
            drags: false,
            aim: RECT::default(),
            edges: Default::default(),
            trail: Vec::new(),
            dark: Spring::default(),
            bar: Bar::default(),
            text: Text::new(),
            before: Vec::new(),
            touched: None,
            was_active: false,
            done: Some(Box::new(done)),
        }
    }

    /// Opens over all screens.
    pub fn open(mut self) -> windows::core::Result<Win> {
        let whole = moved(self.whole(), self.desk.x, self.desk.y);
        if let Some(at) = native::pointer() {
            self.follow(POINT { x: at.x - self.desk.x, y: at.y - self.desk.y });
        }
        self.dark.to = 1.0;
        let win = Win::sheet("ksnip choose", WS_EX_TOPMOST, whole, Box::new(self))?;
        win.sign(w!("ksnip choose"));
        win.show(SW_SHOW);
        win.focus();
        Ok(win)
    }

    fn whole(&self) -> RECT {
        RECT { left: 0, top: 0, right: self.desk.shot.w, bottom: self.desk.shot.h }
    }

    fn screen(&self) -> &Screen {
        self.desk.screens.iter().find(|screen| has(screen.area, self.at)).unwrap_or(&self.desk.screens[0])
    }

    /// The window under the pointer, or else the whole screen.
    fn under(&self) -> (Option<HWND>, RECT) {
        let window = self.windows.iter().find(|(_, area)| has(*area, self.at));
        match window.map(|(window, area)| (*window, both(*area, self.whole()))).filter(|(_, area)| !is_empty(*area)) {
            Some((window, area)) => (Some(window), area),
            None => (None, self.screen().area),
        }
    }

    /// The pointer is somewhere else now.
    fn follow(&mut self, to: POINT) {
        let by = (to.x - self.at.x, to.y - self.at.y);
        self.at = to;
        if self.from.is_some() && key_down(VK_SPACE) {
            self.from = self.from.map(|from| POINT { x: from.x + by.0, y: from.y + by.1 });
        }
        if let Some(from) = self.from.filter(|_| self.is_dragging()) {
            self.drags |= (to.x - from.x).abs().max((to.y - from.y).abs()) >= SHAKE;
            if self.mode == Mode::Free && self.trail.last() != Some(&to) {
                self.trail.push(to);
            }
        }
        self.mark();
    }

    /// True for what is chosen by drawing around it.
    fn is_dragging(&self) -> bool {
        !matches!(self.mode, Mode::Screen | Mode::Colour)
    }

    fn mark(&mut self) {
        let aim = match (self.mode, self.from.filter(|_| self.drags)) {
            (Mode::Colour | Mode::Free, _) => RECT::default(),
            (Mode::Screen, _) => self.screen().area,
            (_, Some(from)) => both(between(from, self.at, is_square()), self.whole()),
            // Around the text itself is the only thing that makes sense there.
            (Mode::Text, None) => RECT::default(),
            _ => self.under().1,
        };
        let jumps = self.drags || is_empty(self.aim) || is_empty(aim);
        for (edge, to) in self.edges.iter_mut().zip([aim.left, aim.top, aim.right, aim.bottom]) {
            edge.to = to as f32;
            if jumps {
                edge.jump(to as f32);
            }
        }
        self.aim = aim;
    }

    fn go(&mut self, mode: Mode) {
        self.mode = mode;
        self.let_go();
    }

    fn let_go(&mut self) {
        (self.from, self.drags) = (None, false);
        self.trail.clear();
        self.mark();
    }

    /// The pointer went to another screen.
    fn leave(&mut self) {
        self.bar.point(None);
        self.aim = RECT::default();
        self.edges.iter_mut().for_each(|edge| edge.jump(0.0));
    }

    fn end(&mut self, win: Win, taken: Taken) {
        if let Some(done) = self.done.take() {
            win.hide();
            self.wishes.keep();
            kit::window::later(move || done(taken));
        }
    }

    /// The button was let go, or Enter was pressed.
    fn take(&mut self, win: Win) {
        if !matches!(self.mode, Mode::Colour | Mode::Film) && self.wishes.delay > 0 {
            return self.end(win, Taken::Later(self.mode, self.wishes.delay));
        }
        let window = if self.drags || self.mode == Mode::Screen { None } else { self.under().0 };
        let taken = match self.mode {
            Mode::Colour => Taken::Colour(self.desk.shot.at(self.at.x, self.at.y)),
            Mode::Free => match cut_out(&self.desk.shot, &self.trail) {
                Some(shot) => Taken::Picture(shot),
                None => return self.let_go(),
            },
            _ if is_empty(self.aim) => return self.let_go(),
            Mode::Film => Taken::Film(moved(self.aim, self.desk.x, self.desk.y)),
            Mode::Text => Taken::Text(self.desk.shot.cut(self.aim)),
            _ => {
                let mut shot = self.desk.shot.cut(self.aim);
                if let Some(window) = window {
                    round_off(&mut shot, native::grab::corners(window) * self.screen().scale);
                }
                Taken::Picture(shot)
            }
        };
        self.end(win, taken);
    }

    fn press(&mut self, win: Win, press: Press) {
        match press {
            // With a single screen there is nothing to choose.
            Press::Mode(Mode::Screen) if self.desk.screens.len() == 1 => {
                self.go(Mode::Screen);
                self.take(win);
            }
            Press::Mode(mode) => self.go(mode),
            Press::Delay => self.wishes.delay = bar::next_delay(self.wishes.delay),
            Press::Sound => self.wishes.sound ^= true,
            Press::Microphone => self.wishes.microphone ^= true,
            Press::Folder => self.end(win, Taken::Folder),
            Press::Close => self.end(win, Taken::Nothing),
        }
    }

    fn nudge(&mut self, x: i32, y: i32) {
        let to = POINT { x: (self.at.x + x).clamp(0, self.desk.shot.w - 1), y: (self.at.y + y).clamp(0, self.desk.shot.h - 1) };
        if !native::move_pointer(POINT { x: to.x + self.desk.x, y: to.y + self.desk.y }) {
            self.follow(to);
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let step = if key_down(VK_SHIFT) { 10 } else { 1 };
        match key {
            VK_ESCAPE if self.from.is_some() => self.let_go(),
            VK_ESCAPE => self.end(win, Taken::Nothing),
            VK_LEFT => self.nudge(-step, 0),
            VK_RIGHT => self.nudge(step, 0),
            VK_UP => self.nudge(0, -step),
            VK_DOWN => self.nudge(0, step),
            VK_RETURN if self.from.is_none() && self.mode != Mode::Free => self.take(win),
            VK_A if key_down(VK_CONTROL) => {
                let all = Taken::Picture(self.desk.shot.clone());
                self.end(win, all);
            }
            _ if self.from.is_none() && !key_down(VK_CONTROL) => {
                if let Some(press) = bar::key(key, self.mode) {
                    self.press(win, press);
                }
            }
            _ => {}
        }
    }

    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                self.follow(POINT { x: x as i32, y: y as i32 });
                self.bar.point(if self.from.is_none() { self.on_bar(x, y) } else { None });
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.follow(POINT { x: x as i32, y: y as i32 });
                match self.on_bar(x, y) {
                    Some(at) => {
                        if let Some(press) = self.bar.press(at, self.mode) {
                            self.press(win, press);
                        }
                    }
                    None if !self.bar_place().has(x, y) => {
                        self.from = Some(self.at);
                        self.trail.push(self.at);
                        win.capture(true);
                    }
                    None => {}
                }
            }
            Event::Up(Button::Left, x, y) if self.from.is_some() => {
                self.follow(POINT { x: x as i32, y: y as i32 });
                win.capture(false);
                self.take(win);
            }
            Event::Down(Button::Right, ..) if self.from.is_some() => self.let_go(),
            Event::Up(Button::Right, ..) if !self.drags => self.end(win, Taken::Nothing),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Active(true) => self.was_active = true,
            // The keys may have gone to another screen.
            Event::Active(false) if self.was_active && !self.is_shared => self.end(win, Taken::Nothing),
            Event::Leave if self.is_shared && self.from.is_none() => self.leave(),
            Event::Close | Event::User(WM_COPYDATA, ..) => self.end(win, Taken::Nothing),
            _ => {}
        }
        win.redraw();
    }
}

/// Shift draws squares. Tests run while somebody types.
fn is_square() -> bool {
    !cfg!(test) && key_down(VK_SHIFT)
}

fn between(a: POINT, b: POINT, square: bool) -> RECT {
    let (mut w, mut h) = (b.x - a.x, b.y - a.y);
    if square {
        let long = w.abs().max(h.abs());
        (w, h) = (if w < 0 { -long } else { long }, if h < 0 { -long } else { long });
    }
    let (x, y) = (a.x + w, a.y + h);
    RECT { left: a.x.min(x), top: a.y.min(y), right: a.x.max(x), bottom: a.y.max(y) }
}

fn rect(area: RECT) -> Rect {
    Rect::new(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32)
}

fn real(area: Rect) -> RECT {
    RECT { left: area.x.floor() as i32, top: area.y.floor() as i32, right: area.right().ceil() as i32, bottom: area.bottom().ceil() as i32 }
}

fn grown(area: RECT, by: i32) -> RECT {
    if is_empty(area) { area } else { RECT { left: area.left - by, top: area.top - by, right: area.right + by, bottom: area.bottom + by } }
}

/// Every channel at so many parts of 256.
fn dimmed(to: &mut [u32], from: &[u32], light: u32) {
    for (to, p) in to.iter_mut().zip(from) {
        *to = 0xFF00_0000 | ((p & 0xFF_00FF) * light >> 8) & 0xFF_00FF | ((p & 0xFF00) * light >> 8) & 0xFF00;
    }
}

/// What lies over the picture.
#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Marked,
    Trail,
    Size,
    Loupe,
    Bar,
}

impl Choose {
    /// Where the bar takes a click, in real pixels.
    fn bar_place(&self) -> Rect {
        let (screen, at) = (self.screen(), self.bar.place(self.mode, self.screen_width()));
        let scale = screen.scale;
        Rect::new(screen.area.left as f32 + at.x * scale, screen.area.top as f32 + at.y * scale, at.w * scale, at.h * scale)
    }

    fn screen_width(&self) -> f32 {
        let screen = self.screen();
        (screen.area.right - screen.area.left) as f32 / screen.scale
    }

    fn on_bar(&self, x: f32, y: f32) -> Option<usize> {
        let (screen, wide) = (self.screen(), self.screen_width());
        self.bar.at(self.mode, wide, (x - screen.area.left as f32) / screen.scale, (y - screen.area.top as f32) / screen.scale)
    }

    fn marked(&self) -> RECT {
        let [left, top, right, bottom] = self.edges.map(|edge| edge.x.round() as i32);
        both(RECT { left, top, right, bottom }, self.whole())
    }

    fn size_sign(&mut self) -> Option<(Rect, String)> {
        let (area, scale) = (self.marked(), self.screen().scale);
        if is_empty(area) || self.mode == Mode::Colour {
            return None;
        }
        let words = format!("{} \u{00D7} {}", self.aim.right - self.aim.left, self.aim.bottom - self.aim.top);
        let (w, h) = kit::scale::at(scale, || (self.text.width(&words, SIZE) + 20.0, 24.0));
        let (w, h, gap) = (w * scale, h * scale, 8.0 * scale);
        let limits = rect(self.screen().area);
        // Below it, or in its corner where there is no room.
        let y = if area.bottom as f32 + gap + h < limits.bottom() { area.bottom as f32 + gap } else { area.bottom as f32 - gap - h };
        let x = (area.right as f32 - w).max(limits.x + gap).min(limits.right() - gap - w);
        Some((Rect::new(x.round(), y.round(), w, h), words))
    }

    fn loupe(&self) -> Rect {
        let (screen, scale) = (rect(self.screen().area), self.screen().scale);
        let (w, h, gap) = (((LOUPE + 2.0 * FRAME) * scale).ceil(), ((LOUPE + 34.0 + FRAME) * scale).ceil(), 20.0 * scale);
        let (x, y) = (self.at.x as f32, self.at.y as f32);
        let across = if x + gap + w < screen.right() { x + gap } else { x - gap - w };
        let down = if y + gap + h < screen.bottom() { y + gap } else { y - gap - h };
        Rect::new(across.round(), down.round(), w, h)
    }

    /// Everything there is to see, where it is, and a number that changes with how it looks.
    fn pieces(&mut self) -> Vec<(Piece, RECT, u64)> {
        let mut all = Vec::with_capacity(5);
        let line = (2.0 * self.screen().scale).ceil() as i32 + 2;
        let marked = self.marked();
        if !is_empty(marked) {
            all.push((Piece::Marked, grown(marked, line), 0));
        }
        if self.mode == Mode::Free && self.trail.len() > 1 {
            let around = self.trail.iter().fold(RECT::default(), |all, at| together(all, RECT { left: at.x, top: at.y, right: at.x + 1, bottom: at.y + 1 }));
            all.push((Piece::Trail, grown(around, line * 2), self.trail.len() as u64));
        }
        if let Some((place, words)) = self.size_sign() {
            all.push((Piece::Size, real(place), words.bytes().fold(7, |sum, byte| sum * 31 + byte as u64)));
        }
        if self.mode == Mode::Colour {
            all.push((Piece::Loupe, real(self.loupe()), (self.at.x as u64) << 32 | self.at.y as u64));
        }
        let (screen, wide) = (self.screen(), self.screen_width());
        let (within, look) = self.bar.touched(self.mode, wide, &self.wishes);
        let scale = screen.scale;
        let bar = Rect::new(screen.area.left as f32 + within.x * scale, screen.area.top as f32 + within.y * scale, within.w * scale, within.h * scale);
        all.push((Piece::Bar, both(real(bar), self.whole()), look));
        all
    }

    fn paint(&mut self, c: &mut Canvas, part: RECT, pieces: &[(Piece, RECT, u64)]) {
        let part = both(part, self.whole());
        if is_empty(part) {
            return;
        }
        let light = 256 - (self.dark.x.clamp(0.0, 1.0) * (256.0 - DIM)) as u32;
        let bright = both(self.marked(), part);
        let columns = part.left as usize..part.right as usize;
        for y in part.top..part.bottom {
            let (from, to) = (self.desk.shot.row(y), c.line(y));
            dimmed(&mut to[columns.clone()], &from[columns.clone()], light);
            if (bright.top..bright.bottom).contains(&y) {
                let lit = bright.left as usize..bright.right as usize;
                to[lit.clone()].copy_from_slice(&from[lit]);
            }
        }
        c.clipped(rect(part), |c| {
            for (piece, area, _) in pieces.iter().filter(|(_, area, _)| !is_empty(both(*area, part))) {
                match piece {
                    Piece::Marked => self.draw_edge(c),
                    Piece::Trail => crate::shape::line(c, &self.trail, 2.0 * self.screen().scale, theme::accent()),
                    Piece::Size => self.draw_size(c),
                    Piece::Loupe => self.draw_loupe(c, rect(*area)),
                    Piece::Bar => {
                        let (corner, scale, wide) = (self.screen().area, self.screen().scale, self.screen_width());
                        let corner = (corner.left as f32 / scale, corner.top as f32 / scale);
                        let (mode, bar, text, wishes) = (self.mode, &mut self.bar, &mut self.text, &self.wishes);
                        c.scaled(scale, |c| bar.draw(c, text, corner, wide, mode, wishes));
                    }
                }
            }
        });
    }

    fn draw_edge(&self, c: &mut Canvas) {
        let (area, scale) = (rect(self.marked()), self.screen().scale);
        let wide = (2.0 * scale).round().max(1.0);
        let seen = self.dark.x.clamp(0.0, 1.0);
        c.stroke(area.inset(-wide - 1.0), 0.0, 1.0, rgba(0x000000, 60).fade(seen));
        c.stroke(area.inset(-wide), 0.0, wide, if self.mode == Mode::Film { theme::danger() } else { theme::accent() }.fade(seen));
    }

    fn draw_size(&mut self, c: &mut Canvas) {
        let Some((place, words)) = self.size_sign() else { return };
        let (scale, seen) = (self.screen().scale, self.dark.x.clamp(0.0, 1.0));
        let text = &mut self.text;
        c.scaled(scale, |c| {
            let place = Rect::new(place.x / scale, place.y / scale, place.w / scale, place.h / scale);
            c.fill(place, 7.0, rgba(0x16171A, 214).fade(seen));
            let (x, y) = place.centre();
            text.draw(c, &words, SIZE, (x, y - 0.5), Align::Centre, theme::WHITE.fade(seen));
        });
    }

    fn draw_loupe(&mut self, c: &mut Canvas, place: Rect) {
        let (scale, seen) = (self.screen().scale, self.dark.x.clamp(0.0, 1.0));
        let colour = self.desk.shot.at(self.at.x, self.at.y);
        let long = (LOUPE * scale / SEEN as f32).round();
        let side = long * SEEN as f32;
        let glass = Rect::new((place.x + (place.w - side) / 2.0).round(), (place.y + FRAME * scale).round(), side, side);
        for (row, y) in (-SEEN / 2..=SEEN / 2).enumerate() {
            for (column, x) in (-SEEN / 2..=SEEN / 2).enumerate() {
                let p = self.desk.shot.at(self.at.x + x, self.at.y + y);
                c.fill(Rect::new(glass.x + column as f32 * long, glass.y + row as f32 * long, long, long), 0.0, rgb(p & 0xFF_FFFF).fade(seen));
            }
        }
        c.stroke(glass.inset(-1.0), 0.0, 2.0, theme::WHITE.fade(seen));
        let middle = Rect::around(glass.centre().0, glass.centre().1, long, long);
        c.stroke(middle.inset(-2.0), 0.0, 1.0, rgba(0, 150).fade(seen));
        c.stroke(middle.inset(-1.0), 0.0, 1.0, theme::WHITE.fade(seen));
        let text = &mut self.text;
        c.scaled(scale, |c| {
            let sign = Rect::new(glass.x / scale, glass.bottom() / scale + 6.0, side / scale, 24.0);
            c.fill(sign, 7.0, rgba(0x16171A, 224).fade(seen));
            c.fill(Rect::new(sign.x + 8.0, sign.y + 6.0, 12.0, 12.0), 3.0, rgb(colour & 0xFF_FFFF).fade(seen));
            text.draw(c, &hex(colour), SIZE, (sign.x + 28.0, sign.centre().1 - 0.5), Align::Left, theme::WHITE.fade(seen));
        });
    }
}

const SIZE: Style = Style::ui(12.0, 600);

pub fn hex(colour: u32) -> String {
    format!("#{:06X}", colour & 0xFF_FFFF)
}

impl View for Choose {
    fn event(&mut self, win: Win, event: Event) {
        let (mode, wishes) = self.agreed.borrow().clone();
        self.wishes = wishes;
        if mode != self.mode {
            self.go(mode);
        }
        self.event(win, event);
        self.agreed.replace((self.mode, self.wishes.clone()));
    }

    fn frame(&mut self, _: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let brightens = self.dark.step(dt, 0.2, 1.0);
        let glides = self.edges.iter_mut().fold(false, |moving, edge| edge.step(dt, 0.18, 0.95) | moving);
        self.bar.show(self.from.is_none());
        let slides = self.bar.step(dt, self.mode);
        let pieces = self.pieces();
        let now: Vec<_> = pieces.iter().map(|(_, area, look)| (*area, *look)).collect();
        let parts = if brightens || self.before.is_empty() { vec![self.whole()] } else { changed(&self.before, &now) };
        parts.iter().for_each(|part| self.paint(canvas, *part, &pieces));
        self.touched = Some(rect(parts.iter().fold(RECT::default(), |all, part| together(all, *part))));
        self.before = now;
        brightens || glides || slides
    }

    fn pointer(&self) -> Pointer {
        if self.from.is_none() && self.bar_place().has(self.at.x as f32, self.at.y as f32) { Pointer::Arrow } else { Pointer::Cross }
    }

    fn touched(&self) -> Option<Rect> {
        self.touched
    }
}

/// Where something came, went or changed.
fn changed(before: &[(RECT, u64)], now: &[(RECT, u64)]) -> Vec<RECT> {
    let mut parts: Vec<RECT> = Vec::new();
    let gone = before.iter().filter(|piece| !now.contains(piece));
    for (area, _) in gone.chain(now.iter().filter(|piece| !before.contains(piece))) {
        // What lies over each other is painted once.
        let mut area = *area;
        parts.retain(|part| {
            let apart = is_empty(both(*part, area));
            if !apart {
                area = together(*part, area);
            }
            apart
        });
        parts.push(area);
    }
    parts
}

/// `--shot MODE W H OUT.bmp`: how it looks over a made-up screen.
pub fn picture(mode: Mode, w: i32, h: i32, scale: f32, drag: Option<(POINT, POINT)>, at: POINT) -> Canvas {
    let mut desk = Canvas::exact(w, h);
    desk.scaled(scale, crate::sample::desk);
    let shot = Shot { w, h, px: desk.pixels().to_vec() };
    let screens = vec![Screen { area: RECT { left: 0, top: 0, right: w, bottom: h }, scale }];
    let mut choose = Choose::new(Desk { x: 0, y: 0, shot, screens }, Vec::new(), Agreed::new((mode, Wishes::default()).into()), false, |_| ());
    choose.windows = crate::sample::windows(scale).into_iter().map(|area| (HWND::default(), area)).collect();
    choose.dark = Spring::at(1.0);
    choose.follow(at);
    if let Some((from, to)) = drag {
        choose.from = Some(from);
        choose.trail = crate::sample::loop_around(from, to);
        choose.follow(to);
    } else {
        let over = choose.on_bar(at.x as f32, at.y as f32);
        choose.bar.point(over);
    }
    let mut canvas = Canvas::exact(w, h);
    (0..90).for_each(|_| {
        choose.bar.show(choose.from.is_none());
        choose.bar.step(1.0 / 60.0, choose.mode);
    });
    let pieces = choose.pieces();
    choose.edges.iter_mut().for_each(|edge| edge.jump(edge.to));
    choose.paint(&mut canvas, choose.whole(), &pieces);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn area(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    const fn at(x: i32, y: i32) -> POINT {
        POINT { x, y }
    }

    fn sample(mode: Mode) -> Choose {
        let shot = Shot { w: 400, h: 300, px: (0..400 * 300).map(|i| 0xFF00_0000 | i).collect() };
        let screens = vec![Screen { area: area(0, 0, 200, 300), scale: 1.0 }, Screen { area: area(200, 0, 400, 300), scale: 1.5 }];
        let mut choose = Choose::new(Desk { x: -50, y: 20, shot, screens }, Vec::new(), Agreed::new((mode, Wishes::default()).into()), false, |_| ());
        choose.windows = vec![(HWND(8 as *mut _), area(20, 100, 120, 200)), (HWND(9 as *mut _), area(-40, 90, 160, 280))];
        choose
    }

    #[test]
    fn what_is_under_the_pointer_is_marked() {
        let mut choose = sample(Mode::Area);
        choose.follow(at(50, 150));
        assert_eq!(choose.aim, area(20, 100, 120, 200));
        choose.follow(at(150, 150));
        assert_eq!(choose.aim, area(0, 90, 160, 280));
        choose.follow(at(300, 10));
        assert_eq!(choose.aim, area(200, 0, 400, 300));
        choose.go(Mode::Text);
        assert!(is_empty(choose.aim));
        choose.go(Mode::Screen);
        choose.follow(at(10, 150));
        assert_eq!(choose.aim, area(0, 0, 200, 300));
    }

    #[test]
    fn an_area_is_drawn_from_any_corner() {
        let mut choose = sample(Mode::Area);
        choose.follow(at(100, 150));
        choose.from = Some(at(100, 150));
        choose.follow(at(102, 151));
        assert!(!choose.drags, "only a shaking hand");
        choose.follow(at(30, 250));
        assert_eq!(choose.aim, area(30, 150, 100, 250));
        choose.follow(at(900, -40));
        assert_eq!(choose.aim, area(100, 0, 400, 150));
        assert_eq!(between(at(10, 10), at(4, 40), true), area(-20, 10, 10, 40));
    }

    #[test]
    fn only_what_changes_is_painted() {
        let bar = (area(0, 0, 50, 10), 1);
        assert_eq!(changed(&[bar, (area(0, 100, 10, 110), 0)], &[bar, (area(5, 100, 20, 110), 0)]), [area(0, 100, 20, 110)]);
        assert!(changed(&[bar], &[bar]).is_empty());
        assert_eq!(changed(&[bar], &[(bar.0, 2)]), [bar.0]);
    }

    #[test]
    fn frames_drawn_in_parts_look_like_whole_ones() {
        let steps = [(at(50, 150), None), (at(150, 150), None), (at(150, 150), Some(at(150, 150))), (at(250, 220), Some(at(150, 150))), (at(170, 160), Some(at(150, 150))), (at(60, 80), None), (at(61, 83), None)];
        for mode in [Mode::Area, Mode::Free, Mode::Screen, Mode::Text, Mode::Colour, Mode::Film] {
            let mut choose = sample(mode);
            choose.dark = Spring::at(1.0);
            let mut canvas = Canvas::exact(400, 300);
            for (to, from) in steps {
                choose.from = from;
                match from {
                    Some(from) if choose.trail.is_empty() => choose.trail.push(from),
                    None => choose.let_go(),
                    _ => {}
                }
                choose.follow(to);
                for _ in 0..40 {
                    let win = Win { hwnd: HWND::default() };
                    View::frame(&mut choose, win, &mut canvas, 1.0 / 60.0);
                }
                let mut whole = Canvas::exact(400, 300);
                let pieces = choose.pieces();
                choose.paint(&mut whole, choose.whole(), &pieces);
                let wrong = canvas.pixels().iter().zip(whole.pixels()).filter(|(a, b)| a != b).count();
                assert_eq!(wrong, 0, "after going to {to:?} in {mode:?}");
            }
        }
    }

    #[test]
    fn colours_are_written_like_on_the_web() {
        assert_eq!((hex(0xFF12_ABEF), hex(0xFF00_000A)), ("#12ABEF".into(), "#00000A".into()));
        let (mut to, from) = ([0; 2], [0xFFFF_8040, 0xFF00_0001]);
        dimmed(&mut to, &from, 128);
        assert_eq!(to, [0xFF7F_4020, 0xFF00_0000]);
        dimmed(&mut to, &from, 256);
        assert_eq!(to, from);
    }
}
