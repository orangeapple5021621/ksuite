//! The window: the page on the left, and everything there is to choose on the right.

use crate::printer::{chosen, Abilities, Choices, Size};
use crate::work::Kind;
use crate::worker::{self, Ask, Job, Told};
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Input, Rect, Spring, Style, Text, View, Win};
use kpick::files::Wish;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const SIDE: f32 = 320.0;
const HEADER: f32 = 48.0;
const ROW: f32 = 46.0;
const PLAIN: Style = Style::ui(13.0, 400);
const TOLD: u32 = WM_APP + 71;
const GONE: usize = 1;
/// Papers that people have at home, by their numbers in Windows.
const USUAL: [i16; 9] = [9, 1, 5, 8, 11, 3, 7, 27, 20];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Before,
    After,
    Printer,
    Fewer,
    More,
    Pages,
    Paper,
    Upright,
    Sideways,
    Colour,
    BothSides,
    Size,
    Numbers,
    Cancel,
    Print,
}

struct Seen {
    page: usize,
    w: i32,
    h: i32,
    px: Vec<u32>,
}

enum State {
    /// Waits for the printer to say what it can.
    Asking,
    Ready,
    Printing(f32),
    Done,
}

pub struct Sheet {
    name: String,
    kind: Kind,
    ask: Option<(Sender<Ask>, Receiver<Told>)>,
    printers: Option<Vec<String>>,
    /// Windows' print service.
    is_off: bool,
    can: Abilities,
    choices: Choices,
    pages: Input,
    types: bool,
    is_sideways: bool,
    count: usize,
    page: usize,
    seen: Option<Seen>,
    /// The page before, while the new one comes in.
    past: Option<Seen>,
    comes: Spring,
    state: State,
    problem: String,
    room: (i32, i32),
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    knobs: HashMap<Hot, Spring>,
    text: Text,
    folder: Option<PathBuf>,
}

impl Sheet {
    pub fn open(job: Job, kind: Kind, printer: String) -> Result<Win> {
        // Nobody would find a PDF again among the temporary files.
        let folder = job.files.first().filter(|file| !file.starts_with(std::env::temp_dir())).cloned();
        let mut sheet = Self::new(job.title.clone(), kind, folder);
        sheet.choices.printer = printer;
        let win = Win::framed("Print", 880, 640, Box::new(sheet))?;
        win.show(SW_SHOWNORMAL);
        win.focus();
        let window = win.hwnd.0 as isize;
        let begun = worker::start(job, move || Win { hwnd: HWND(window as *mut _) }.post(TOLD, 0, 0));
        STARTED.with(|started| *started.borrow_mut() = Some(begun));
        win.tell(Event::User(TOLD, 0, 0));
        Ok(win)
    }

    fn new(name: String, kind: Kind, folder: Option<PathBuf>) -> Self {
        Self {
            name,
            kind,
            ask: None,
            printers: None,
            is_off: false,
            can: Abilities::default(),
            choices: Choices::default(),
            pages: Input::new("", 0),
            types: false,
            is_sideways: false,
            count: 0,
            page: 0,
            seen: None,
            past: None,
            comes: Spring::at(1.0),
            state: State::Asking,
            problem: String::new(),
            room: (0, 0),
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            knobs: HashMap::new(),
            text: Text::new(),
            folder,
        }
    }

    fn say(&self, ask: Ask) {
        if let Some((send, _)) = &self.ask {
            let _ = send.send(ask);
        }
    }

    /// Has the page drawn again as things are now.
    fn look(&self) {
        if self.room.0 > 0 && self.printers.as_ref().is_some_and(|all| !all.is_empty()) {
            self.say(Ask::Show { choices: self.choices.clone(), page: self.page, room: self.room });
        }
    }

    fn change(&mut self, how: impl FnOnce(&mut Choices)) {
        how(&mut self.choices);
        self.problem.clear();
        self.look();
    }

    fn hear(&mut self, win: Win) {
        if self.ask.is_none() {
            self.ask = STARTED.with(|started| started.borrow_mut().take());
        }
        while let Some(word) = self.ask.as_ref().and_then(|(_, told)| told.try_recv().ok()) {
            match word {
                Told::Printers(all) => {
                    self.is_off = all.is_none();
                    let all = self.printers.insert(all.unwrap_or_default());
                    if all.is_empty() {
                        self.state = State::Ready;
                    }
                    self.look();
                }
                Told::Ready { can, sideways, count } => {
                    (self.can, self.is_sideways, self.count) = (can, sideways, count);
                    self.page = self.page.min(count.saturating_sub(1));
                    if matches!(self.state, State::Asking) {
                        self.state = State::Ready;
                    }
                }
                Told::Page { page, w, h, px } => {
                    let turns = self.seen.as_ref().is_some_and(|seen| seen.page != page);
                    let before = self.seen.replace(Seen { page, w, h, px });
                    if turns || before.is_none() {
                        self.past = before;
                        self.comes.jump(0.0);
                    }
                    self.comes.to = 1.0;
                }
                Told::Printing(at, all) => self.state = State::Printing((at as f32 + 0.5) / all.max(1) as f32),
                Told::Done => {
                    self.state = State::Done;
                    win.timer(GONE, 900, 100);
                }
                Told::Failed(problem) => {
                    self.problem = if problem.trim().is_empty() { "The printer did not take it".into() } else { problem.trim().trim_end_matches('.').into() };
                    self.state = State::Ready;
                }
            }
        }
    }

    fn turn(&mut self, by: isize) {
        let page = self.page.saturating_add_signed(by).min(self.count.saturating_sub(1));
        if page != self.page {
            self.page = page;
            self.look();
        }
    }

    fn is_ready(&self) -> bool {
        matches!(self.state, State::Ready) && self.count > 0 && chosen(&self.choices.pages, self.count).is_some()
    }

    fn print(&mut self, win: Win) {
        self.finish_typing();
        if !self.is_ready() {
            return;
        }
        let mut file = None;
        if let Some(kind) = self.can.makes {
            let pattern = format!("*.{kind}");
            let stem = self.name.rsplit_once('.').map_or(self.name.as_str(), |(stem, _)| stem);
            let wish = Wish { mode: "save", title: "Save as a file", near: self.folder.as_deref(), name: &format!("{stem}.{kind}"), types: &[(if kind == "pdf" { "PDF" } else { "XPS" }, &pattern)], kind: 1 };
            file = kit::window::modal(|| wish.ask(win.hwnd)).into_iter().next();
            if file.is_none() {
                return;
            }
        }
        self.problem.clear();
        self.state = State::Printing(0.0);
        self.say(Ask::Print { choices: self.choices.clone(), file });
    }

    fn finish_typing(&mut self) {
        self.types = false;
        self.choices.pages = self.pages.text().trim().into();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    /// Lets the user pick from a list that opens under a row.
    fn pick(&self, win: Win, hot: Hot, items: Vec<Item>) -> Option<u32> {
        let row = self.hot.iter().find(|(_, own)| *own == hot)?.0;
        kit::window::modal(|| popup::show(win, win.screen(row.x + 100.0, row.bottom() - 4.0), items))
    }

    fn press(&mut self, win: Win, hot: Hot) {
        if hot != Hot::Pages {
            self.finish_typing();
        }
        match hot {
            Hot::Close | Hot::Cancel => win.ask_to_close(),
            Hot::Before => self.turn(-1),
            Hot::After => self.turn(1),
            Hot::Fewer => self.choices.copies = (self.choices.copies - 1).max(1),
            Hot::More => self.choices.copies = (self.choices.copies + 1).min(999),
            Hot::Pages => self.types = true,
            Hot::Upright => self.change(|choices| choices.sideways = Some(false)),
            Hot::Sideways => self.change(|choices| choices.sideways = Some(true)),
            Hot::Colour => self.change(|choices| choices.colour ^= true),
            Hot::BothSides => self.change(|choices| choices.both_sides ^= true),
            Hot::Numbers => self.change(|choices| choices.numbers ^= true),
            Hot::Print => self.print(win),
            Hot::Printer => {
                let all = self.printers.clone().unwrap_or_default();
                let items = all.iter().zip(1..).map(|(name, id)| Item::new(id, name).mark(Mark::Dot, *name == self.can.name)).collect();
                if let Some(name) = self.pick(win, hot, items).and_then(|id| all.into_iter().nth(id as usize - 1)) {
                    self.state = State::Asking;
                    self.change(|choices| (choices.printer, choices.paper) = (name, None));
                }
            }
            Hot::Paper => {
                let now = self.choices.paper.unwrap_or(self.can.paper);
                let item = |(number, name): &(i16, String)| Item::new(*number as u16 as u32 + 1, name).mark(Mark::Dot, *number == now);
                let known = |number: &i16| USUAL.iter().position(|usual| usual == number);
                let (mut usual, others): (Vec<_>, Vec<_>) = self.can.papers.iter().cloned().partition(|(number, _)| known(number).is_some() || *number == now);
                usual.sort_by_key(|(number, _)| known(number).unwrap_or(USUAL.len()));
                let mut items: Vec<Item> = usual.iter().map(item).collect();
                match others.len() {
                    0 => {}
                    1..=6 => items.extend(others.iter().map(item)),
                    _ => items.extend([Item::line(), Item::new(0, "More").with(others.iter().map(item).collect())]),
                }
                if let Some(id) = self.pick(win, hot, items).filter(|id| *id > 0) {
                    self.change(|choices| choices.paper = Some((id - 1) as u16 as i16));
                }
            }
            Hot::Size => {
                let items = SIZES.iter().zip(1..).map(|((size, name), id)| Item::new(id, *name).mark(Mark::Dot, *size == self.choices.size)).collect();
                if let Some(id) = self.pick(win, hot, items) {
                    self.change(|choices| choices.size = SIZES[id as usize - 1].0);
                }
            }
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        match key {
            VK_ESCAPE if self.types => self.finish_typing(),
            VK_ESCAPE => win.ask_to_close(),
            VK_RETURN if self.types => self.finish_typing(),
            VK_RETURN => self.print(win),
            _ if self.types => {
                self.pages.key(key.0);
                self.choices.pages = self.pages.text().into();
            }
            VK_LEFT | VK_UP | VK_PRIOR => self.turn(-1),
            VK_RIGHT | VK_DOWN | VK_NEXT => self.turn(1),
            VK_HOME => self.turn(isize::MIN / 2),
            VK_END => self.turn(isize::MAX / 2),
            VK_P if key_down(VK_CONTROL) => self.print(win),
            _ => {}
        }
    }
}

const SIZES: [(Size, &str); 3] = [(Size::Fit, "Fits on the page"), (Size::Fill, "Fills the page"), (Size::Real, "Real size")];

thread_local! {
    /// The window has to be there before the worker can call it.
    static STARTED: std::cell::RefCell<Option<(Sender<Ask>, Receiver<Told>)>> = const { std::cell::RefCell::new(None) };
}

impl View for Sheet {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => self.over = self.at(x, y),
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                match self.held {
                    None => self.finish_typing(),
                    Some(Hot::Pages) if self.types => {
                        let field = field_in(self.area(Hot::Pages));
                        self.pages.click(&mut self.text, PLAIN, field.x + 11.0, x);
                    }
                    _ => {}
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Wheel(by) => self.turn(if by > 0.0 { -1 } else { 1 }),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(c) if self.types && !c.is_control() => {
                self.pages.char(c);
                self.choices.pages = self.pages.text().into();
            }
            Event::User(TOLD, ..) => self.hear(win),
            Event::Timer(GONE) => win.ask_to_close(),
            Event::Close => kit::window::quit(),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if self.at(x, y).is_none() && y < HEADER { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        if self.types && self.over == Some(Hot::Pages) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (680, 560)
    }
}

fn field_in(row: Rect) -> Rect {
    Rect::new(row.right() - 170.0, row.centre().1 - 15.0, 170.0, 30.0)
}

impl Sheet {
    fn area(&self, hot: Hot) -> Rect {
        self.hot.iter().find(|(_, own)| *own == hot).map_or(Rect::default(), |(area, _)| *area)
    }

    fn glow(&self, hot: Hot) -> f32 {
        self.glow.get(&hot).map_or(0.0, |glow| glow.x)
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, self.comes.step(dt, 0.22, 1.0));
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        let set = [(Hot::Colour, self.choices.colour && self.can.colour), (Hot::BothSides, self.choices.both_sides), (Hot::Numbers, self.choices.numbers), (Hot::Sideways, self.is_sideways)];
        for (hot, on) in set {
            let to = on as u8 as f32;
            let knob = self.knobs.entry(hot).or_insert_with(|| Spring::at(to));
            knob.to = to;
            moving |= knob.step(dt, 0.25, 0.8);
        }
        c.clear(theme::pick(rgb(0xECEDF0), theme::page()));
        self.hot.clear();
        self.draw_page(c, Rect::new(0.0, 0.0, w - SIDE, h));
        c.fill(Rect::new(w - SIDE, 0.0, SIDE, h), 0.0, theme::card());
        c.fill(Rect::new(w - SIDE, 0.0, 1.0, h), 0.0, theme::line());
        self.draw_side(c, Rect::new(w - SIDE + 22.0, 0.0, SIDE - 44.0, h));
        moving
    }

    fn draw_page(&mut self, c: &mut Canvas, stage: Rect) {
        let scale = c.scale;
        let space = Rect::new(stage.x + 34.0, stage.y + 34.0, stage.w - 68.0, stage.h - 100.0);
        let room = ((space.w * scale) as i32, (space.h * scale) as i32);
        if room != self.room {
            self.room = room;
            self.look();
        }
        let (cx, cy) = space.centre();
        let shown = self.comes.x.clamp(0.0, 1.0);
        for (seen, opacity) in [(&self.past, 1.0 - shown), (&self.seen, shown)] {
            let Some(seen) = seen.as_ref().filter(|_| opacity > 0.0) else { continue };
            let (x, y) = ((cx * scale - seen.w as f32 / 2.0).round(), (cy * scale - seen.h as f32 / 2.0 + (1.0 - opacity) * 8.0 * scale).round());
            let area = Rect::new(x / scale, y / scale, seen.w as f32 / scale, seen.h as f32 / scale);
            c.shadow(Rect { y: area.y + 5.0, ..area }, 2.0, 18.0, theme::shadow(60).fade(opacity));
            c.pixels_over(&seen.px, seen.w, x as i32, y as i32, opacity);
        }
        let low = stage.bottom() - 32.0;
        let nobody = self.printers.as_ref().is_some_and(Vec::is_empty);
        let about = match (nobody, self.seen.is_some(), self.problem.is_empty()) {
            (true, ..) if self.is_off => "Printing is switched off. Start \u{201C}Print Spooler\u{201D} in Settings > Tools > Services.".into(),
            (true, ..) => "No printer on this PC. Settings > Devices adds one.".into(),
            (_, false, true) => "One moment".into(),
            (_, false, false) => self.problem.clone(),
            _ => format!("Page {} of {}", self.page + 1, self.count),
        };
        if self.seen.is_none() {
            let wide = self.text.width(&about, PLAIN);
            self.text.draw_fit(c, &about, PLAIN, (space.x.max(cx - wide / 2.0), cy), space.w, theme::muted());
            return;
        }
        self.text.draw(c, &about, PLAIN, (cx, low), Align::Centre, theme::muted());
        for (x, glyph, hot, can) in [(cx - 74.0, "\u{E76B}", Hot::Before, self.page > 0), (cx + 74.0, "\u{E76C}", Hot::After, self.page + 1 < self.count)] {
            if self.count > 1 {
                let area = Rect::around(x, low, 32.0, 32.0);
                c.fill(area, 16.0, theme::hover().fade(if can { self.glow(hot) } else { 0.0 }));
                self.text.draw(c, glyph, Style::icon(12.0), area.centre(), Align::Centre, if can { theme::ink() } else { theme::faint() });
                if can {
                    self.hot.push((area, hot));
                }
            }
        }
    }

    fn draw_side(&mut self, c: &mut Canvas, side: Rect) {
        self.text.draw(c, "Print", Style::ui(20.0, 600), (side.x, 38.0), Align::Left, theme::ink());
        let close = Rect::around(side.right() - 6.0, 26.0, 32.0, 32.0);
        c.fill(close, 9.0, theme::hover().fade(self.glow(Hot::Close)));
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());
        self.hot.push((close, Hot::Close));
        self.text.draw_fit(c, &self.name.clone(), PLAIN, (side.x, 62.0), side.w, theme::muted());

        let mut y = 86.0;
        let printer = self.can.name.clone();
        let paper = self.choices.paper.unwrap_or(self.can.paper);
        let paper = self.can.papers.iter().find(|(number, _)| *number == paper).map_or(String::new(), |(_, name)| name.clone());
        let size = SIZES.iter().find(|(size, _)| *size == self.choices.size).map_or("", |(_, name)| name);
        let rows = [
            (Hot::Printer, "Printer", true),
            (Hot::More, "Copies", self.can.makes.is_none()),
            (Hot::Pages, "Pages", self.count > 1),
            (Hot::Paper, "Paper", !self.can.papers.is_empty()),
            (Hot::Sideways, "Direction", true),
            (Hot::Size, "Size", self.kind == Kind::Pictures),
            (Hot::Colour, "Colour", self.can.colour),
            (Hot::BothSides, "Both sides of the paper", self.can.both_sides),
            (Hot::Numbers, "Name and page numbers", self.kind == Kind::Text),
        ];
        for (hot, name, _) in rows.into_iter().filter(|(.., is_there)| *is_there) {
            let row = Rect::new(side.x, y, side.w, ROW);
            let middle = row.centre().1;
            self.text.draw(c, name, PLAIN, (row.x, middle - 0.5), Align::Left, theme::ink());
            match hot {
                Hot::Printer => self.draw_pick(c, row, hot, &printer, 74.0),
                Hot::Paper => self.draw_pick(c, row, hot, &paper, 74.0),
                Hot::Size => self.draw_pick(c, row, hot, size, 74.0),
                Hot::Colour | Hot::BothSides | Hot::Numbers => self.draw_switch(c, row, hot),
                Hot::Sideways => self.draw_direction(c, row),
                Hot::Pages => self.draw_pages(c, row),
                _ => self.draw_copies(c, row),
            }
            y += ROW;
            c.fill(Rect::new(side.x, y, side.w, 1.0), 0.0, theme::line());
        }
        self.draw_end(c, side);
    }

    fn draw_pick(&mut self, c: &mut Canvas, row: Rect, hot: Hot, value: &str, name: f32) {
        let (right, y) = (row.right(), row.centre().1);
        self.hot.push((row, hot));
        let ink = theme::ink().towards(theme::accent(), self.glow(hot));
        self.text.draw(c, "\u{E70D}", Style::icon(10.0), (right - 6.0, y + 0.5), Align::Centre, theme::muted());
        let value = self.text.fit(value, PLAIN, row.w - name - 24.0);
        self.text.draw(c, &value, PLAIN, (right - 20.0, y - 0.5), Align::Right, ink);
    }

    fn draw_switch(&mut self, c: &mut Canvas, row: Rect, hot: Hot) {
        let (knob, speed) = self.knobs.get(&hot).map_or((0.0, 0.0), |knob| (knob.x, knob.v.abs() * 0.3));
        let track = Rect::new(row.right() - 38.0, row.centre().1 - 11.0, 38.0, 22.0);
        c.fill(track, 11.0, theme::shade(34));
        c.fill(track, 11.0, theme::accent().fade(knob.clamp(0.0, 1.0)));
        let wide = 18.0 + (if self.held == Some(hot) { 4.0 } else { 0.0 } + speed).min(5.0);
        let place = track.x + 2.0 + (34.0 - wide) * knob.clamp(-0.03, 1.03);
        c.fill(Rect::new(place, track.y + 2.0, wide, 18.0), 9.0, theme::WHITE);
        self.hot.push((row, hot));
    }

    fn draw_direction(&mut self, c: &mut Canvas, row: Rect) {
        let wide = 78.0;
        let frame = Rect::new(row.right() - wide * 2.0 - 4.0, row.centre().1 - 15.0, wide * 2.0 + 4.0, 30.0);
        let knob = self.knobs.get(&Hot::Sideways).map_or(0.0, |knob| knob.x);
        c.fill(frame, 10.0, theme::hover());
        let mark = Rect::new(frame.x + 2.0 + knob * wide, frame.y + 2.0, wide, 26.0);
        c.fill(mark, 8.0, theme::raised());
        c.stroke(mark, 8.0, 1.0, theme::line());
        for (i, (hot, name)) in [(Hot::Upright, "Upright"), (Hot::Sideways, "Sideways")].into_iter().enumerate() {
            let area = Rect::new(frame.x + 2.0 + i as f32 * wide, frame.y, wide, 30.0);
            let ink = if self.is_sideways == (hot == Hot::Sideways) { theme::ink() } else { theme::muted().towards(theme::ink(), self.glow(hot)) };
            self.text.draw(c, name, PLAIN, (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink);
            self.hot.push((area, hot));
        }
    }

    fn draw_copies(&mut self, c: &mut Canvas, row: Rect) {
        let y = row.centre().1;
        let copies = self.choices.copies;
        for (x, glyph, hot, can) in [(row.right() - 82.0, "\u{E738}", Hot::Fewer, copies > 1), (row.right() - 15.0, "\u{E710}", Hot::More, copies < 999)] {
            let area = Rect::around(x, y, 30.0, 30.0);
            c.fill(area, 9.0, theme::hover().towards(theme::press(), if can { self.glow(hot) } else { 0.0 }));
            self.text.draw(c, glyph, Style::icon(11.0), area.centre(), Align::Centre, if can { theme::ink() } else { theme::faint() });
            if can {
                self.hot.push((area, hot));
            }
        }
        self.text.draw(c, &copies.to_string(), Style::ui(13.0, 600), (row.right() - 48.5, y - 0.5), Align::Centre, theme::ink());
    }

    fn draw_pages(&mut self, c: &mut Canvas, row: Rect) {
        let y = row.centre().1;
        let is_right = chosen(self.pages.text(), self.count).is_some();
        self.hot.push((row, Hot::Pages));
        if !self.types {
            let (words, ink) = if self.pages.is_empty() { ("All".to_string(), theme::ink()) } else { (self.pages.text().to_string(), if is_right { theme::ink() } else { theme::danger() }) };
            self.text.draw(c, "\u{E70F}", Style::icon(11.0), (row.right() - 6.0, y), Align::Centre, theme::muted());
            let words = self.text.fit(&words, PLAIN, 170.0);
            self.text.draw(c, &words, PLAIN, (row.right() - 20.0, y - 0.5), Align::Right, ink);
            return;
        }
        let frame = field_in(row);
        c.fill(frame, 9.0, theme::raised());
        c.stroke(frame, 9.0, 1.5, if is_right { theme::accent() } else { theme::danger() });
        let inside = Rect::new(frame.x + 11.0, frame.y, frame.w - 22.0, frame.h);
        if self.pages.is_empty() {
            self.text.draw(c, "Such as 1-3, 5", PLAIN, (inside.x + 4.0, y - 0.5), Align::Left, theme::faint());
        }
        self.pages.draw(c, &mut self.text, PLAIN, inside, theme::ink());
    }

    fn draw_end(&mut self, c: &mut Canvas, side: Rect) {
        let y = side.bottom() - 58.0;
        if self.seen.is_some() && !self.problem.is_empty() {
            self.text.draw_fit(c, &self.problem.clone(), Style::ui(12.0, 500), (side.x, y - 20.0), side.w, theme::danger());
        }
        let half = (side.w - 10.0) / 2.0;
        let can = self.is_ready();
        let main = match (&self.state, self.can.makes) {
            (State::Done, None) => "On its way",
            (State::Done, _) => "Saved",
            (_, Some("pdf")) => "Save as PDF",
            (_, Some(_)) => "Save as file",
            _ => "Print",
        };
        let (cancel, print) = (Rect::new(side.x, y, half, 38.0), Rect::new(side.x + half + 10.0, y, half, 38.0));
        if let State::Printing(done) = self.state {
            let track = Rect::new(side.x, y + 16.0, side.w, 6.0);
            c.fill(track, 3.0, theme::shade(26));
            c.fill(Rect { w: (track.w * done).max(6.0), ..track }, 3.0, theme::accent());
            return;
        }
        c.fill(cancel, 11.0, theme::hover().towards(theme::press(), self.glow(Hot::Cancel)));
        self.text.draw(c, "Cancel", Style::ui(13.0, 600), (cancel.centre().0, cancel.centre().1 - 0.5), Align::Centre, theme::ink());
        self.hot.push((cancel, Hot::Cancel));
        let is_lit = can || matches!(self.state, State::Done);
        c.fill(print, 11.0, if is_lit { theme::accent().towards(theme::WHITE, self.glow(Hot::Print) * 0.12) } else { theme::hover() });
        self.text.draw(c, main, Style::ui(13.0, 600), (print.centre().0, print.centre().1 - 0.5), Align::Centre, if is_lit { theme::WHITE } else { theme::faint() });
        if can {
            self.hot.push((print, Hot::Print));
        }
    }
}

/// `--shot KIND W H SCALE OUT.bmp`: the window with a made-up printer.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = Sheet::new(if kind == "picture" { "Oranges.png" } else { "Shopping list.txt" }.into(), if kind == "picture" { Kind::Pictures } else { Kind::Text }, None);
    let papers = [(9, "A4"), (1, "Letter")].map(|(number, name)| (number, name.to_string())).into();
    view.can = Abilities { name: if kind == "file" { "Microsoft Print to PDF" } else { "Office printer" }.into(), papers, paper: 9, colour: true, both_sides: true, makes: (kind == "file").then_some("pdf") };
    (view.printers, view.count, view.state) = (Some(vec!["Office printer".into()]), if kind == "picture" { 1 } else { 4 }, State::Ready);
    if kind == "busy" {
        view.state = State::Printing(0.4);
    }
    let mut canvas = Canvas::with_margin(w, h, 0, scale);
    view.draw(&mut canvas, 1.0);
    let (across, down) = view.room;
    let (w, h) = if kind == "picture" { (across, (across as f32 / 1.414) as i32) } else { ((down as f32 / 1.414) as i32, down) };
    let mut page = Canvas::exact(w, h);
    page.clear(theme::WHITE);
    for row in 0..18 {
        let long = [0.7, 0.62, 0.74, 0.4][row % 4];
        page.fill(Rect::new(w as f32 * 0.12, h as f32 * (0.1 + row as f32 * 0.042), w as f32 * long, h as f32 * 0.012), 1.0, rgba(0x202124, 170));
    }
    view.is_sideways = kind == "picture";
    view.seen = Some(Seen { page: 0, w, h, px: page.pixels().to_vec() });
    view.draw(&mut canvas, 1.0);
    canvas
}
