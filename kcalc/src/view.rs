//! The window: what is typed at the top, and below it the keys, or what the mode shows instead of them.

use crate::dates::{days_in, Date, MONTHS};
use crate::graph::Graph;
use crate::math::{self, Angle, Known, Trouble};
use crate::number::Number;
use crate::units::{self, Fetched, FETCHED, KINDS};
use crate::whole::{self, Base, BASES, WIDTHS};
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Color, Event, Hit, Input, Rect, Spring, Style, Text, View, Win};
use std::collections::HashMap;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HEADER: f32 = 48.0;
const EDGE: f32 = 12.0;
const GAP: f32 = 4.0;
/// From this width on, what was worked out before has a place of its own.
const WIDE: f32 = 640.0;
const SIDE: f32 = 280.0;
const PAST: f32 = 58.0;
const KEPT: usize = 200;
const PLAIN: Style = Style::ui(13.0, 400);
const RATES: u32 = WM_APP + 81;
const LONGEST: usize = 2000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    Standard,
    Scientific,
    Programmer,
    Graph,
    Converter,
    Dates,
}

pub const MODES: [(Mode, &str, &str); 6] = [
    (Mode::Standard, "Standard", "\u{E8EF}"),
    (Mode::Scientific, "Scientific", "\u{F196}"),
    (Mode::Programmer, "Programmer", "\u{E943}"),
    (Mode::Graph, "Graph", "\u{E9D2}"),
    (Mode::Converter, "Converter", "\u{E8AB}"),
    (Mode::Dates, "Dates", "\u{E787}"),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Mode,
    History,
    Forget,
    Line,
    Result,
    Key(&'static str),
    Base(usize),
    Past(usize),
    Kind,
    Unit(usize),
    /// The date it belongs to, and whether it is its month, day or year.
    Part(usize, usize),
    Step(usize, usize, bool),
    Adds(bool),
    Plot,
}

const STANDARD: &[&[&str]] = &[
    &["MC", "MR", "M+", "M\u{2212}"],
    &["AC", "(", ")", "\u{232B}"],
    &["1/x", "x\u{B2}", "\u{221A}", "\u{F7}"],
    &["7", "8", "9", "\u{D7}"],
    &["4", "5", "6", "\u{2212}"],
    &["1", "2", "3", "+"],
    &["%", "0", ".", "="],
];
const SCIENTIFIC: &[&[&str]] = &[
    &["Deg", "MC", "MR", "M+", "M\u{2212}"],
    &["2nd", "sin", "cos", "tan", "\u{232B}"],
    &["x\u{B2}", "\u{3C0}", "e", "n!", "AC"],
    &["\u{221A}", "(", ")", "mod", "\u{F7}"],
    &["x^y", "7", "8", "9", "\u{D7}"],
    &["10^x", "4", "5", "6", "\u{2212}"],
    &["log", "1", "2", "3", "+"],
    &["ln", "%", "0", ".", "="],
];
/// What `2nd` turns the keys into.
const SECOND: [(&str, &str); 8] = [
    ("sin", "sin\u{207B}\u{B9}"), ("cos", "cos\u{207B}\u{B9}"), ("tan", "tan\u{207B}\u{B9}"), ("x\u{B2}", "x\u{B3}"), ("\u{221A}", "\u{221B}"), ("10^x", "2^x"), ("log", "log2"), ("ln", "e^x"),
];
const PROGRAMMER: &[&[&str]] = &[
    &["AND", "OR", "XOR", "NOT", "\u{232B}"],
    &["A", "<<", ">>", "mod", "AC"],
    &["B", "(", ")", "Size", "\u{F7}"],
    &["C", "7", "8", "9", "\u{D7}"],
    &["D", "4", "5", "6", "\u{2212}"],
    &["E", "1", "2", "3", "+"],
    &["F", "MR", "0", "M+", "="],
];
const AMOUNT: &[&[&str]] = &[&["AC", "Swap", "\u{232B}"], &["7", "8", "9"], &["4", "5", "6"], &["1", "2", "3"], &["\u{2212}", "0", "."]];

struct Past {
    line: String,
    result: String,
    /// The result as it is typed.
    again: String,
}

struct Days {
    dates: [Date; 2],
    /// Something is added to the first date, instead of counting to the second.
    adds: bool,
    /// Years, months and days.
    by: [i32; 3],
    typed: Option<(usize, usize, String)>,
}

pub struct Calc {
    mode: Mode,
    line: Input,
    /// What the line came from, right after `=`. The next number then starts a new line.
    before: Option<String>,
    problem: Option<Trouble>,
    known: Known,
    /// The same for whole numbers.
    whole: i64,
    memory: Number,
    history: Vec<Past>,
    shows_history: bool,
    second: bool,
    base: Base,
    width: u32,
    kind: usize,
    units: [usize; 2],
    days: Days,
    graph: Graph,
    stays_on_top: bool,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    mouse: (f32, f32),
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    scroll: f32,
    text: Text,
    win: Option<Win>,
}

impl Calc {
    pub fn new(mode: Mode) -> Self {
        let today = Date::today();
        Self {
            mode,
            line: Input::default(),
            before: None,
            problem: None,
            known: Known { angle: Angle::Degrees, answer: 0i128.into(), x: None },
            whole: 0,
            memory: 0i128.into(),
            history: Vec::new(),
            shows_history: false,
            second: false,
            base: Base::Dec,
            width: 64,
            kind: 0,
            units: [KINDS[0].usual.0, KINDS[0].usual.1],
            days: Days { dates: [today; 2], adds: false, by: [0; 3], typed: None },
            graph: Graph::default(),
            stays_on_top: false,
            maximised: false,
            over: None,
            held: None,
            mouse: (0.0, 0.0),
            hot: Vec::new(),
            glow: HashMap::new(),
            scroll: 0.0,
            text: Text::new(),
            win: None,
        }
    }

    pub fn use_angle(&mut self, angle: Angle) {
        self.known.angle = angle;
    }

    fn keys(&self) -> &'static [&'static [&'static str]] {
        match self.mode {
            Mode::Standard => STANDARD,
            Mode::Scientific => SCIENTIFIC,
            Mode::Programmer => PROGRAMMER,
            Mode::Converter => AMOUNT,
            Mode::Graph | Mode::Dates => &[],
        }
    }

    /// What a key stands for right now.
    fn shown(&self, key: &'static str) -> &'static str {
        match key {
            "Deg" => match self.known.angle {
                Angle::Degrees => "Deg",
                Angle::Radians => "Rad",
                Angle::Gradians => "Grad",
            },
            "Size" => WIDTHS.iter().find(|(width, _)| *width == self.width).map_or("", |(_, name)| name),
            _ if self.second => SECOND.iter().find(|(first, _)| *first == key).map_or(key, |(_, second)| second),
            _ => key,
        }
    }

    fn is_off(&self, key: &str) -> bool {
        let digit = key.chars().next().filter(|c| key.len() == 1 && c.is_ascii_hexdigit());
        self.mode == Mode::Programmer && digit.is_some_and(|digit| !digit.is_digit(self.base.count()))
    }

    fn change_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        let was_graph = self.mode == Mode::Graph;
        self.mode = mode;
        self.problem = None;
        self.before = None;
        self.shows_history = false;
        // The rest of a number system or a curve means nothing elsewhere.
        if was_graph || matches!(mode, Mode::Programmer | Mode::Graph | Mode::Converter) || self.line.text().chars().any(|c| c.is_ascii_uppercase()) {
            self.line.clear();
        }
        crate::remember(self.mode, self.known.angle);
    }

    fn known(&self) -> Known {
        Known { x: None, ..self.known }
    }

    /// The result of the line as it is shown and as it is typed, with its value.
    fn result(&self) -> Result<(String, String, Number), Trouble> {
        if self.mode == Mode::Programmer {
            let value = whole::work_out(self.line.text(), self.base, self.width, self.whole)?;
            let text = whole::text(value, self.base, self.width);
            return Ok((text.clone(), text.replace([',', ' '], ""), (value as i128).into()));
        }
        let value = math::work_out(self.line.text(), self.known())?;
        let text = value.text();
        let typed = text.replace(',', "");
        // A rounded number would go on with its error.
        let is_same = math::work_out(&typed, self.known()).is_ok_and(|again| again.near == value.near);
        Ok((text, if is_same { typed } else { "Ans".into() }, value))
    }

    fn finish(&mut self) {
        if self.line.is_empty() || !matches!(self.mode, Mode::Standard | Mode::Scientific | Mode::Programmer) {
            return;
        }
        if let Some(before) = self.before.take() {
            let step = last_step(&before, self.mode == Mode::Programmer).map(String::from);
            let (Some(step), Some(past)) = (step, self.history.first()) else { return self.before = Some(before) };
            let line = past.again.clone() + &step;
            self.set_line(&line);
        }
        match self.result() {
            Ok((result, again, value)) => {
                let line = self.line.text().to_string();
                self.known.answer = value;
                self.whole = value.whole.map_or(0, |whole| whole as i64);
                self.set_line(&result.replace([',', ' '], ""));
                self.history.insert(0, Past { line: line.clone(), result, again });
                self.history.truncate(KEPT);
                self.before = Some(line);
                self.problem = None;
            }
            Err(trouble) => self.problem = Some(trouble),
        }
    }

    /// For other programs, which only know the minus of the keyboard.
    fn copy(text: &str) {
        kit::input::copy(&text.replace(',', "").replace('\u{2212}', "-"));
    }

    fn set_line(&mut self, text: &str) {
        self.line = Input::new(text, text.len());
        self.line.go(text.len(), false);
    }

    fn insert(&mut self, piece: &str) {
        let continues = piece.trim_start().chars().next().is_some_and(|c| "+\u{2212}\u{D7}\u{F7}^%!\u{B2}\u{B3}<>EmAOX".contains(c)) && !matches!(piece, "A" | "E" if self.mode == Mode::Programmer);
        if self.before.take().is_some() {
            match self.history.first() {
                Some(past) if continues => {
                    let again = past.again.clone();
                    self.set_line(&again);
                }
                _ if !continues => self.line.clear(),
                _ => {}
            }
        }
        if self.line.text().len() + piece.len() > LONGEST {
            return;
        }
        let ends_with_digit = self.line.text()[..self.line.selection().0].ends_with(|c: char| c.is_ascii_digit() || c == '.');
        if piece.len() > 1 && piece.starts_with(|c: char| c.is_ascii_digit()) && ends_with_digit && piece.ends_with('^') {
            self.line.insert("\u{D7}");
        }
        self.line.insert(piece);
        self.problem = None;
    }

    fn press_key(&mut self, key: &'static str) {
        let piece = match key {
            "=" => return self.finish(),
            "AC" => return self.clear(),
            "\u{232B}" => {
                self.before = None;
                self.problem = None;
                self.line.key(VK_BACK.0);
                return;
            }
            "2nd" => return self.second ^= true,
            "Deg" | "Rad" | "Grad" => {
                self.known.angle = match self.known.angle {
                    Angle::Degrees => Angle::Radians,
                    Angle::Radians => Angle::Gradians,
                    Angle::Gradians => Angle::Degrees,
                };
                return crate::remember(self.mode, self.known.angle);
            }
            "64 bit" | "32 bit" | "16 bit" | "8 bit" => {
                let at = WIDTHS.iter().position(|(width, _)| *width == self.width).unwrap_or(0);
                self.width = WIDTHS[(at + 1) % WIDTHS.len()].0;
                (self.before, self.problem) = (None, None);
                self.whole = whole::fit(self.whole, self.width);
                return;
            }
            "Swap" => return self.units.swap(0, 1),
            "MC" => return self.memory = 0i128.into(),
            "M+" | "M\u{2212}" => {
                if let Ok((.., value)) = self.result() {
                    self.memory = if key == "M+" { self.memory.plus(value) } else { self.memory.minus(value) };
                }
                return;
            }
            "MR" if self.mode == Mode::Programmer => {
                let value = whole::fit(self.memory.whole.unwrap_or(0) as i64, self.width);
                return self.insert(&whole::text(value, self.base, self.width).replace([',', ' '], ""));
            }
            "MR" => return self.insert(&self.memory.text().replace(',', "")),
            "1/x" => {
                let line = if self.line.is_empty() { "1\u{F7}(".into() } else { format!("1\u{F7}({})", self.line.text()) };
                (self.before, self.problem) = (None, None);
                return self.set_line(&line);
            }
            "x\u{B2}" => "\u{B2}",
            "x\u{B3}" => "\u{B3}",
            "x^y" => "^",
            "10^x" => "10^",
            "2^x" => "2^",
            "e^x" => "e^",
            "n!" => "!",
            "mod" => " mod ",
            "AND" => " AND ",
            "OR" => " OR ",
            "XOR" => " XOR ",
            "NOT" => "NOT ",
            "\u{221A}" | "\u{221B}" | "sin" | "cos" | "tan" | "sin\u{207B}\u{B9}" | "cos\u{207B}\u{B9}" | "tan\u{207B}\u{B9}" | "log" | "log2" | "ln" => return self.insert(&format!("{key}(")),
            _ => key,
        };
        self.insert(piece);
    }

    fn clear(&mut self) {
        self.line.clear();
        (self.before, self.problem) = (None, None);
        self.days.typed = None;
    }

    /// Letters and signs from the keyboard.
    fn typed(&mut self, c: char) {
        if self.mode == Mode::Dates {
            return self.type_date(c);
        }
        let is_programmer = self.mode == Mode::Programmer;
        let follows_digit = self.line.text()[..self.line.caret()].ends_with(|c: char| c.is_ascii_digit() || c == ')');
        match c {
            '=' => self.finish(),
            '*' => self.insert("\u{D7}"),
            '/' | ':' => self.insert("\u{F7}"),
            '-' => self.insert("\u{2212}"),
            ',' => self.insert("."),
            '@' => self.insert("\u{221A}("),
            // Not on any keyboard, but in what is pasted.
            '\u{D7}' | '\u{F7}' | '\u{2212}' | '\u{221A}' | '\u{3C0}' | '\u{B2}' | '\u{B3}' => self.insert(&c.to_string()),
            '&' if is_programmer => self.insert(" AND "),
            '|' if is_programmer => self.insert(" OR "),
            '^' if is_programmer => self.insert(" XOR "),
            '~' if is_programmer => self.insert("NOT "),
            '%' if is_programmer => self.insert(" mod "),
            '<' if is_programmer => self.insert("<<"),
            '>' if is_programmer => self.insert(">>"),
            _ if is_programmer => {
                let c = c.to_ascii_uppercase();
                if c.is_digit(self.base.count()) || "()+".contains(c) {
                    self.insert(&c.to_string());
                }
            }
            'x' | 'X' if follows_digit && self.mode != Mode::Graph => self.insert("\u{D7}"),
            _ if c.is_ascii_alphanumeric() || ".()+%!^;".contains(c) => {
                self.insert(&c.to_string());
                let (text, caret) = (self.line.text().to_string(), self.line.caret());
                if text[..caret].ends_with("pi") {
                    self.line.go(caret - 2, true);
                    self.line.insert("\u{3C0}");
                }
            }
            _ => {}
        }
    }

    fn type_date(&mut self, c: char) {
        let Some((date, part, typed)) = self.days.typed.as_mut().filter(|_| c.is_ascii_digit()) else { return };
        let most = [2, 2, 4][*part];
        if typed.len() >= most {
            typed.clear();
        }
        typed.push(c);
        let (date, part, value) = (*date, *part, typed.parse().unwrap_or(0));
        if date == 2 {
            return self.days.by[part] = value;
        }
        let day = &mut self.days.dates[date];
        match part {
            0 if (1..=12).contains(&value) => day.month = value,
            1 if value > 0 => day.day = value,
            2 if value > 0 => day.year = value,
            _ => {}
        }
        day.day = day.day.min(days_in(day.year, day.month));
    }

    fn step(&mut self, date: usize, part: usize, by: i32) {
        self.days.typed = None;
        if date == 2 {
            self.days.by[part] = (self.days.by[part] + by).clamp(-9999, 9999);
            return;
        }
        let (years, months, days) = [(0, by, 0), (0, 0, by), (by, 0, 0)][part];
        self.days.dates[date] = self.days.dates[date].moved(years, months, days);
    }

    fn change_base(&mut self, base: Base) {
        let value = self.result().map(|(.., value)| value.whole.unwrap_or(0) as i64);
        let is_empty = self.line.is_empty();
        self.base = base;
        self.before = None;
        if let (Ok(value), false) = (value, is_empty) {
            let text = whole::text(value, base, self.width).replace([',', ' '], "");
            self.set_line(&text);
        } else {
            self.line.clear();
        }
        self.problem = None;
    }

    /// How many kinds of measures there are, with money at the end.
    fn kind_name(&self) -> (&'static str, &'static str) {
        KINDS.get(self.kind).map_or(("Currency", "\u{E8C7}"), |kind| (kind.name, kind.glyph))
    }

    fn unit_names(&self) -> Vec<(String, String)> {
        match KINDS.get(self.kind) {
            Some(kind) => kind.units.iter().map(|(name, sign, ..)| (name.to_string(), sign.to_string())).collect(),
            None => match &*FETCHED.lock().unwrap() {
                Fetched::There(rates) => rates.all.iter().map(|(sign, name, _)| (name.clone(), sign.clone())).collect(),
                _ => Vec::new(),
            },
        }
    }

    fn converted(&self) -> Option<String> {
        let value = if self.line.is_empty() { 0.0 } else { math::work_out(self.line.text(), self.known()).ok()?.near };
        let [from, to] = self.units;
        if let Some(kind) = KINDS.get(self.kind) {
            // Factors have fewer digits than a number can.
            let value = units::convert(kind, value, from, to);
            return Some(Number::from(format!("{value:.11e}").parse().unwrap_or(value)).text());
        }
        let Fetched::There(rates) = &*FETCHED.lock().unwrap() else { return None };
        let value = value / rates.all.get(from)?.2 * rates.all.get(to)?.2;
        let parts = if value.abs() < 1.0 { 1e6 } else { 100.0 };
        Some(Number::from((value * parts).round() / parts).text())
    }

    fn choose_kind(&mut self, kind: usize) {
        self.kind = kind;
        self.units = KINDS.get(kind).map_or([0, 1], |kind| [kind.usual.0, kind.usual.1]);
        self.fetch_rates();
    }

    fn fetch_rates(&self) {
        if let Some(win) = self.win.filter(|_| self.kind >= KINDS.len()) {
            let window = win.hwnd.0 as isize;
            units::fetch(move || Win { hwnd: HWND(window as *mut _) }.post(RATES, 0, 0));
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn area(&self, hot: Hot) -> Rect {
        self.hot.iter().find(|(_, own)| *own == hot).map_or(Rect::default(), |(area, _)| *area)
    }

    fn pick(&self, win: Win, hot: Hot, items: Vec<Item>) -> Option<u32> {
        let area = self.area(hot);
        kit::window::modal(|| popup::show(win, win.screen(area.x, area.bottom() + 2.0), items))
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::History => (self.shows_history, self.scroll) = (!self.shows_history, 0.0),
            Hot::Forget => self.history.clear(),
            Hot::Key(key) => self.press_key(self.shown(key)),
            Hot::Base(at) => self.change_base(BASES[at].0),
            Hot::Result => {
                let text = match self.mode {
                    Mode::Converter => self.converted(),
                    Mode::Dates => Some(self.days_text().0),
                    _ => self.result().ok().map(|(text, ..)| text),
                };
                if let Some(text) = text {
                    Self::copy(&text);
                }
            }
            Hot::Past(at) => {
                let Some(past) = self.history.get(at) else { return };
                let line = past.line.clone();
                self.set_line(&line);
                (self.before, self.problem, self.shows_history) = (None, None, false);
            }
            Hot::Mode => {
                let mut items: Vec<Item> = MODES.iter().zip(1..).map(|((mode, name, glyph), id)| Item::new(id, *name).glyph(glyph).mark(Mark::Dot, *mode == self.mode)).collect();
                items.extend([Item::line(), Item::new(99, "Stay on top").glyph("\u{E840}").mark(Mark::Tick, self.stays_on_top)]);
                match self.pick(win, hot, items) {
                    Some(99) => {
                        self.stays_on_top ^= true;
                        let place = if self.stays_on_top { HWND_TOPMOST } else { HWND_NOTOPMOST };
                        let _ = unsafe { SetWindowPos(win.hwnd, Some(place), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
                    }
                    Some(id) => self.change_mode(MODES[id as usize - 1].0),
                    None => {}
                }
            }
            Hot::Kind => {
                let names = KINDS.iter().map(|kind| (kind.name, kind.glyph)).chain([("Currency", "\u{E8C7}")]);
                let items = names.zip(1..).map(|((name, glyph), id)| Item::new(id, name).glyph(glyph).mark(Mark::Dot, id as usize == self.kind + 1)).collect();
                if let Some(id) = self.pick(win, hot, items) {
                    self.choose_kind(id as usize - 1);
                }
            }
            Hot::Unit(at) => {
                let items = self.unit_names().iter().zip(1..).map(|((name, sign), id)| Item::new(id, name.as_str()).keys(sign.as_str()).mark(Mark::Dot, id as usize == self.units[at] + 1)).collect();
                match self.pick(win, hot, items) {
                    // The same twice is never meant.
                    Some(id) if id as usize - 1 == self.units[1 - at] => self.units.swap(0, 1),
                    Some(id) => self.units[at] = id as usize - 1,
                    None => {}
                }
            }
            Hot::Part(date, part) => self.days.typed = Some((date, part, String::new())),
            Hot::Step(date, part, up) => self.step(date, part, if up { 1 } else { -1 }),
            Hot::Adds(adds) => (self.days.adds, self.days.typed) = (adds, None),
            Hot::Line | Hot::Plot => {}
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let ctrl = key_down(VK_CONTROL);
        match key {
            VK_ESCAPE if self.shows_history => self.shows_history = false,
            VK_ESCAPE => self.clear(),
            VK_RETURN => self.finish(),
            _ if (VK_1.0..=VK_6.0).contains(&key.0) && ctrl => self.change_mode(MODES[(key.0 - VK_1.0) as usize].0),
            VK_H if ctrl => self.press(win, Hot::History),
            VK_C if ctrl && self.line.selection().0 == self.line.selection().1 => self.press(win, Hot::Result),
            VK_V if ctrl => {
                if let Some(text) = kit::input::paste() {
                    let line = text.lines().next().unwrap_or_default().trim().replace(',', "");
                    line.chars().take(LONGEST).for_each(|c| if c == ' ' { self.line.insert("") } else { self.typed(c) });
                }
            }
            VK_UP | VK_DOWN if self.mode == Mode::Dates => {
                if let Some((date, part, _)) = self.days.typed.take() {
                    self.step(date, part, if key == VK_UP { 1 } else { -1 });
                    self.days.typed = Some((date, part, String::new()));
                }
            }
            VK_TAB if self.mode == Mode::Dates => {
                let (date, part) = self.days.typed.take().map_or((0, 2), |(date, part, _)| (date, part));
                let second = if self.days.adds { 2 } else { 1 };
                let next = if part < 2 { (date, part + 1) } else if date == 0 { (second, 0) } else { (0, 0) };
                self.days.typed = Some((next.0, next.1, String::new()));
            }
            VK_UP if self.line.is_empty() && !self.history.is_empty() => self.press(win, Hot::Past(0)),
            _ => {
                if self.before.is_some() && matches!(key, VK_BACK | VK_DELETE | VK_LEFT | VK_RIGHT | VK_HOME | VK_END) {
                    self.before = None;
                }
                self.line.key(key.0);
                self.problem = None;
            }
        }
    }
}

impl View for Calc {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(crate::START, ..) => {
                self.win = Some(win);
                self.fetch_rates();
            }
            Event::Move(x, y) => {
                if self.held == Some(Hot::Plot) {
                    self.graph.drag(x - self.mouse.0, y - self.mouse.1);
                }
                self.mouse = (x, y);
                self.over = self.at(x, y);
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.mouse = (x, y);
                self.held = self.at(x, y);
                win.capture(self.held == Some(Hot::Plot));
                if self.held == Some(Hot::Line) {
                    self.click_line(x);
                } else if self.held.is_none() {
                    self.days.typed = None;
                }
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Wheel(by) => match self.over {
                Some(Hot::Plot) => self.graph.zoom(self.mouse, by),
                Some(Hot::Part(date, part) | Hot::Step(date, part, _)) => self.step(date, part, if by > 0.0 { 1 } else { -1 }),
                _ => {
                    let most = (self.history.len() as f32 * PAST - 200.0).max(0.0);
                    self.scroll = (self.scroll - by * 60.0).clamp(0.0, most);
                }
            },
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(c) if !c.is_control() => self.typed(c),
            Event::Resized => self.maximised = win.maximised(),
            Event::Close => kit::window::quit(),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        if self.over == Some(Hot::Line) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (320, 500)
    }
}

impl Calc {
    fn glow(&self, hot: Hot) -> f32 {
        self.glow.get(&hot).map_or(0.0, |glow| glow.x)
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow(hot)));
        self.hot.push((area, hot));
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, false);
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        c.clear(theme::page());
        self.hot.clear();
        let keeps_history = matches!(self.mode, Mode::Standard | Mode::Scientific | Mode::Programmer);
        let is_wide = w >= WIDE && keeps_history;
        self.draw_header(c, w, keeps_history && !is_wide);
        let main = Rect::new(EDGE, HEADER, w - 2.0 * EDGE - if is_wide { SIDE } else { 0.0 }, h - HEADER - EDGE);
        match self.mode {
            Mode::Dates => self.draw_dates(c, main),
            Mode::Graph => self.draw_graph(c, main),
            Mode::Converter => self.draw_converter(c, main),
            _ => {
                let top = self.draw_line(c, main);
                let rest = Rect { y: top, h: main.bottom() - top, ..main };
                if self.shows_history && !is_wide {
                    self.draw_history(c, rest);
                } else {
                    self.draw_keys(c, rest);
                }
            }
        }
        if is_wide {
            self.draw_history(c, Rect::new(main.right() + EDGE, HEADER, SIDE - EDGE, main.h));
        }
        moving
    }

    fn draw_header(&mut self, c: &mut Canvas, w: f32, has_history: bool) {
        let y = HEADER / 2.0;
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, if self.maximised { "\u{E923}" } else { "\u{E922}" }), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            self.icon(c, Rect::around(w - 26.0 - i as f32 * 34.0, y, 32.0, 32.0), glyph, 10.5, hot);
        }
        if has_history {
            self.icon(c, Rect::around(w - 134.0, y, 32.0, 32.0), "\u{E81C}", 14.0, Hot::History);
        }
        let (_, name, _) = MODES.iter().find(|(mode, ..)| *mode == self.mode).unwrap_or(&MODES[0]);
        let title = Style::ui(15.0, 600);
        let wide = self.text.width(name, title);
        self.hover(c, Rect::new(EDGE - 2.0, y - 16.0, wide + 38.0, 32.0), 9.0, Hot::Mode);
        self.text.draw(c, name, title, (EDGE + 8.0, y), Align::Left, theme::ink());
        self.text.draw(c, "\u{E70D}", Style::icon(9.0), (EDGE + wide + 21.0, y + 1.0), Align::Centre, theme::muted());
    }

    fn icon(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot) {
        self.hover(c, area, 9.0, hot);
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::ink());
    }

    /// The largest letters that fit, the way the line is drawn and clicked.
    fn line_style(&mut self, room: f32) -> Style {
        let text = self.line.text().to_string();
        let sizes = if self.mode == Mode::Graph { [18.0; 4] } else { [38.0, 30.0, 24.0, 19.0] };
        let styles = sizes.map(|size| Style::ui(size, if size > 20.0 { 500 } else { 400 }));
        styles.into_iter().find(|style| self.text.width(&text, *style) < room - 4.0).unwrap_or(styles[3])
    }

    fn click_line(&mut self, x: f32) {
        let area = self.area(Hot::Line).inset(10.0);
        let style = self.line_style(area.w);
        let left = self.line_left(area, style);
        self.line.click(&mut self.text, style, left, x);
        self.before = None;
    }

    fn line_left(&mut self, area: Rect, style: Style) -> f32 {
        let (line, caret) = (self.line.text().to_string(), self.line.caret());
        let (wide, before) = (self.text.width(&line, style), self.text.width(&line[..caret], style));
        if self.mode == Mode::Graph {
            return area.x + 26.0;
        }
        if wide <= area.w { area.right() - wide } else { (area.right() - wide).max(area.x - before + 8.0).min(area.x) }
    }

    /// The field itself, in one line of `area`.
    fn draw_field(&mut self, c: &mut Canvas, area: Rect, color: Color) {
        let style = self.line_style(area.w);
        let left = self.line_left(area, style);
        let line = self.line.text().to_string();
        let tall = (area.h * 0.7).min(42.0);
        let y = area.centre().1;
        let ((from, to), caret) = (self.line.selection(), self.line.caret());
        let at = |text: &mut Text, end: usize| left + text.width(&line[..end], style);
        let (from, to, caret) = (at(&mut self.text, from), at(&mut self.text, to), at(&mut self.text, caret));
        let is_result = self.before.is_some();
        let text = &mut self.text;
        c.clipped(area.inset(-2.0), |c| {
            if from < to {
                c.fill(Rect::new(from, y - tall / 2.0, to - from, tall), 4.0, theme::tint(0.3));
            }
            text.draw(c, if line.is_empty() { "" } else { &line }, style, (left, y), Align::Left, color);
            if !is_result {
                c.fill(Rect::new(caret, y - tall / 2.0, 1.5, tall), 0.0, theme::accent());
            }
        });
    }

    fn draw_line(&mut self, c: &mut Canvas, main: Rect) -> f32 {
        let is_programmer = self.mode == Mode::Programmer;
        let tall = (main.h * 0.24).clamp(96.0, 190.0);
        let area = Rect { h: tall, ..main };
        let inner = area.inset(10.0);
        self.hot.push((area, Hot::Line));
        let above = self.before.clone().map(|line| format!("{line} =")).unwrap_or_default();
        self.draw_right(c, &above, PLAIN, (inner.right(), area.y + 14.0), inner.w, theme::muted());
        let field = Rect::new(inner.x, area.bottom() - 80.0, inner.w, 52.0);
        self.draw_field(c, field, theme::ink());
        let below = (inner.right(), area.bottom() - 14.0);
        let is_plain = self.line.text().chars().all(|c| c.is_ascii_digit() || c == '.');
        if let Some(problem) = self.problem {
            self.draw_right(c, problem.words(), PLAIN, below, inner.w, theme::danger());
        } else if self.before.is_none() && !is_plain {
            let shown = self.result().map_or_else(|trouble| if trouble == Trouble::Unfinished { String::new() } else { trouble.words().into() }, |(text, ..)| format!("= {text}"));
            self.draw_right(c, &shown, Style::ui(16.0, 500), below, inner.w, theme::muted());
        }
        if self.memory.near != 0.0 {
            let memory = format!("M  {}", self.memory.text());
            self.text.draw_fit(c, &memory, Style::ui(11.5, 600), (inner.x, area.y + 14.0), inner.w * 0.4, theme::accent());
        }
        if !is_programmer {
            return area.bottom() + GAP;
        }
        let value = self.result().map(|(.., value)| value.whole.unwrap_or(0) as i64).unwrap_or(0);
        for (i, (base, name)) in BASES.iter().enumerate() {
            let row = Rect::new(main.x, area.bottom() + i as f32 * 27.0, main.w, 27.0);
            let is_on = *base == self.base;
            self.hover(c, row, 7.0, Hot::Base(i));
            if is_on {
                c.fill(Rect::new(row.x, row.y + 6.0, 3.0, row.h - 12.0), 1.5, theme::accent());
            }
            let y = row.centre().1;
            self.text.draw(c, name, Style::ui(12.0, if is_on { 700 } else { 500 }), (row.x + 12.0, y), Align::Left, if is_on { theme::ink() } else { theme::muted() });
            // The last digits are the ones that change.
            let text = whole::text(value, *base, self.width);
            let style = Style::ui(12.5, 400);
            let room = row.w - 66.0;
            if self.text.width(&text, style) <= room {
                self.text.draw(c, &text, style, (row.x + 56.0, y), Align::Left, theme::ink());
            } else {
                let small = Style::ui(9.0, 400);
                let half = text.char_indices().filter(|(_, c)| *c == ' ').map(|(at, _)| at).min_by_key(|at| at.abs_diff(text.len() / 2)).unwrap_or(0);
                self.text.draw_fit(c, &text[..half], small, (row.x + 56.0, y - 6.0), room, theme::ink());
                self.text.draw_fit(c, text[half..].trim(), small, (row.x + 56.0, y + 6.0), room, theme::ink());
            }
        }
        area.bottom() + 4.0 * 27.0 + 8.0
    }

    /// Ends at `x`, with dots at its beginning if there is no room for all of it.
    fn draw_right(&mut self, c: &mut Canvas, text: &str, style: Style, (x, y): (f32, f32), room: f32, color: Color) {
        let mut shown = text.to_string();
        while self.text.width(&shown, style) > room && shown.chars().count() > 4 {
            shown = format!("\u{2026}{}", shown.chars().skip(4).collect::<String>());
        }
        self.text.draw(c, &shown, style, (x, y), Align::Right, color);
    }

    fn draw_keys(&mut self, c: &mut Canvas, area: Rect) {
        let rows = self.keys();
        let is_first_low = matches!(self.mode, Mode::Standard | Mode::Scientific);
        let low = if is_first_low { 34.0 } else { 0.0 };
        let count = rows.len() as f32 - is_first_low as u8 as f32;
        let tall = (area.h - low) / count;
        let mut y = area.y;
        for (i, row) in rows.iter().enumerate() {
            let h = if i == 0 && is_first_low { low } else { tall };
            let w = area.w / row.len() as f32;
            for (k, key) in row.iter().enumerate() {
                self.draw_key(c, Rect::new(area.x + k as f32 * w, y, w, h).inset(GAP / 2.0), key, h == low);
            }
            y += h;
        }
    }

    fn draw_key(&mut self, c: &mut Canvas, area: Rect, key: &'static str, is_quiet: bool) {
        let shown = self.shown(key);
        let hot = Hot::Key(key);
        let is_digit = key.len() == 1 && key.chars().all(|c| c.is_ascii_digit() || c == '.');
        let is_held = self.held == Some(hot) && self.over == Some(hot);
        let area = if is_held { area.inset(1.0) } else { area };
        let is_on = key == "2nd" && self.second;
        let is_off = self.is_off(key) || matches!(key, "MC" | "MR") && self.memory.near == 0.0;
        let (back, ink) = match key {
            "=" => (theme::accent(), theme::WHITE),
            _ if is_on => (theme::tint(0.25), theme::ink()),
            _ if is_quiet => (theme::card().fade(0.0), theme::muted()),
            _ if is_digit => (theme::card(), theme::ink()),
            _ => (theme::shade(9), theme::ink()),
        };
        c.fill(area, 9.0, back);
        let ink = if is_off { theme::faint() } else { ink };
        if !is_off {
            self.hover(c, area, 9.0, hot);
        }
        let (glyph, middle) = (matches!(shown, "\u{232B}" | "Swap"), area.centre());
        let is_sign = matches!(key, "+" | "\u{2212}" | "\u{D7}" | "\u{F7}" | "=");
        let size = if is_quiet { 12.0 } else if is_sign { 22.0 } else if is_digit { 18.0 } else if shown.chars().count() > 3 { 13.0 } else { 16.0 };
        match shown {
            _ if glyph => _ = self.text.draw(c, if shown == "Swap" { "\u{E8CB}" } else { "\u{E750}" }, Style::icon(15.0), middle, Align::Centre, ink),
            // The font has no raised x and y of its own that look right.
            "x^y" | "10^x" | "2^x" | "e^x" => {
                let (base, power) = shown.split_once('^').unwrap_or((shown, ""));
                let (large, small) = (Style::ui(16.0, 400), Style::ui(11.0, 400));
                let (wide, narrow) = (self.text.width(base, large), self.text.width(power, small));
                let left = middle.0 - (wide + narrow + 1.0) / 2.0;
                self.text.draw(c, base, large, (left, middle.1), Align::Left, ink);
                self.text.draw(c, power, small, (left + wide + 1.0, middle.1 - 6.0), Align::Left, ink);
            }
            _ => _ = self.text.draw(c, shown, Style::ui(size, if is_digit { 600 } else { 400 }), middle, Align::Centre, ink),
        }
    }

    fn draw_history(&mut self, c: &mut Canvas, area: Rect) {
        self.text.draw(c, "History", Style::ui(14.0, 600), (area.x + 10.0, area.y + 18.0), Align::Left, theme::ink());
        if self.history.is_empty() {
            self.text.draw(c, "Nothing worked out yet", PLAIN, (area.x + 10.0, area.y + 50.0), Align::Left, theme::muted());
            return;
        }
        self.icon(c, Rect::around(area.right() - 18.0, area.y + 18.0, 32.0, 32.0), "\u{E74D}", 13.0, Hot::Forget);
        let list = Rect { y: area.y + 40.0, h: area.h - 40.0, ..area };
        let first = (self.scroll / PAST) as usize;
        let shown: Vec<(usize, String, String)> = self.history.iter().enumerate().skip(first).take((list.h / PAST) as usize + 2).map(|(i, past)| (i, past.line.clone(), past.result.clone())).collect();
        for (i, line, result) in shown {
            let row = Rect::new(list.x, list.y + i as f32 * PAST - self.scroll, list.w, PAST);
            let top = row.y.max(list.y);
            let seen = Rect { y: top, h: (row.bottom().min(list.bottom()) - top).max(0.0), ..row };
            if seen.h < 1.0 {
                continue;
            }
            self.hover(c, seen, 9.0, Hot::Past(i));
            let this = &mut *self;
            c.clipped(seen, |c| {
                this.draw_right(c, &format!("{line} ="), PLAIN, (row.right() - 10.0, row.y + 18.0), row.w - 20.0, theme::muted());
                this.draw_right(c, &result, Style::ui(18.0, 600), (row.right() - 10.0, row.y + 39.0), row.w - 20.0, theme::ink());
            });
        }
    }

    fn draw_converter(&mut self, c: &mut Canvas, main: Rect) {
        let (name, glyph) = self.kind_name();
        let style = Style::ui(13.5, 500);
        let wide = self.text.width(name, style);
        let kind = Rect::new(main.x, main.y + 2.0, wide + 66.0, 34.0);
        c.fill(kind, 10.0, theme::card());
        self.hover(c, kind, 10.0, Hot::Kind);
        self.text.draw(c, glyph, Style::icon(14.0), (kind.x + 18.0, kind.centre().1), Align::Centre, theme::accent());
        self.text.draw(c, name, style, (kind.x + 34.0, kind.centre().1), Align::Left, theme::ink());
        self.text.draw(c, "\u{E70D}", Style::icon(9.0), (kind.right() - 16.0, kind.centre().1 + 1.0), Align::Centre, theme::muted());
        let about = match (&*FETCHED.lock().unwrap(), self.kind < KINDS.len()) {
            (_, true) => String::new(),
            (Fetched::There(rates), _) => format!("Rates of the European Central Bank from {}", rates.day),
            (Fetched::Failed, _) => "The rates could not be fetched. Choose Currency again to try once more".into(),
            _ => "Fetching today's rates\u{2026}".into(),
        };
        let names = self.unit_names();
        let result = self.converted();
        let tall = ((main.h - 50.0) * 0.17).clamp(70.0, 110.0);
        let mut y = main.y + 44.0;
        for at in 0..2 {
            let card = Rect::new(main.x, y, main.w, tall);
            c.fill(card, 12.0, theme::card());
            let (unit, sign) = names.get(self.units[at]).cloned().unwrap_or_default();
            let label = Style::ui(12.5, 500);
            let wide = self.text.width(&unit, label);
            if !unit.is_empty() {
                let head = Rect::new(card.x + 6.0, card.y + 5.0, wide + 32.0, 26.0);
                self.hover(c, head, 8.0, Hot::Unit(at));
                self.text.draw(c, &unit, label, (head.x + 8.0, head.centre().1), Align::Left, theme::muted());
                self.text.draw(c, "\u{E70D}", Style::icon(8.0), (head.right() - 12.0, head.centre().1 + 1.0), Align::Centre, theme::muted());
            }
            self.text.draw(c, &sign, label, (card.right() - 14.0, card.y + 18.0), Align::Right, theme::faint());
            let line = Rect::new(card.x + 14.0, card.y + 30.0, card.w - 28.0, tall - 34.0);
            if at == 0 {
                self.hot.insert(0, (line.inset(-10.0), Hot::Line));
                self.draw_field(c, line, theme::ink());
            } else if let Some(result) = &result {
                let sizes = [38.0, 30.0, 24.0, 19.0].map(|size| Style::ui(size, 500));
                let style = sizes.into_iter().find(|style| self.text.width(result, *style) < line.w).unwrap_or(sizes[3]);
                self.draw_right(c, result, style, (line.right(), line.centre().1), line.w, theme::accent());
                self.hot.insert(0, (card, Hot::Result));
            }
            y += tall + 6.0;
        }
        if !about.is_empty() {
            self.text.draw_fit(c, &about, Style::ui(11.5, 400), (main.x + 4.0, y + 8.0), main.w - 8.0, theme::muted());
            y += 20.0;
        }
        self.draw_keys(c, Rect { y: y + 2.0, h: main.bottom() - y - 2.0, ..main });
    }

    /// The result in large letters, and the same in other words.
    fn days_text(&self) -> (String, String) {
        let [first, second] = self.days.dates;
        if self.days.adds {
            let [years, months, days] = self.days.by;
            let there = first.moved(years, months, days);
            let away = there.number() - first.number();
            return (there.text(), format!("{} days {}", away.abs(), if away < 0 { "before" } else { "after" }));
        }
        let days = (second.number() - first.number()).abs();
        let count = |count: i32, name: &str| (count > 0).then(|| format!("{count} {name}{}", if count == 1 { "" } else { "s" }));
        let (years, months, rest) = first.until(second);
        let parts: Vec<String> = [count(years, "year"), count(months, "month"), count(rest / 7, "week"), count(rest % 7, "day")].into_iter().flatten().collect();
        let all = count(days, "day").unwrap_or("The same day".into());
        let other = parts.join(", ");
        if other == all { (all, String::new()) } else { (all, other) }
    }

    fn draw_dates(&mut self, c: &mut Canvas, main: Rect) {
        let half = main.w / 2.0;
        for (i, (adds, name)) in [(false, "Between two dates"), (true, "Add or take away")].into_iter().enumerate() {
            let tab = Rect::new(main.x + i as f32 * half, main.y + 2.0, half, 34.0).inset(2.0);
            c.fill(tab, 9.0, if self.days.adds == adds { theme::tint(0.22) } else { theme::card() });
            self.hover(c, tab, 9.0, Hot::Adds(adds));
            self.text.draw(c, name, Style::ui(12.5, 500), tab.centre(), Align::Centre, theme::ink());
        }
        let second = if self.days.adds { 2 } else { 1 };
        let mut y = main.y + 46.0;
        for (date, title) in [(0, if self.days.adds { "Starting from" } else { "From" }), (second, if self.days.adds { "Add" } else { "To" })] {
            let card = Rect::new(main.x, y, main.w, 128.0);
            c.fill(card, 12.0, theme::card());
            self.text.draw(c, title, Style::ui(12.5, 600), (card.x + 14.0, card.y + 18.0), Align::Left, theme::muted());
            if date < 2 {
                self.draw_right(c, self.days.dates[date].weekday(), PLAIN, (card.right() - 14.0, card.y + 18.0), 120.0, theme::muted());
            }
            for part in 0..3 {
                self.draw_part(c, Rect::new(card.x + 8.0 + part as f32 * (card.w - 16.0) / 3.0, card.y + 32.0, (card.w - 16.0) / 3.0, 90.0), date, part);
            }
            y += 136.0;
        }
        let (result, other) = self.days_text();
        let area = Rect::new(main.x, y + 6.0, main.w, 84.0);
        self.hover(c, area, 12.0, Hot::Result);
        let sizes = [30.0, 24.0, 19.0, 16.0].map(|size| Style::ui(size, 600));
        let style = sizes.into_iter().find(|style| self.text.width(&result, *style) < area.w - 20.0).unwrap_or(sizes[3]);
        self.text.draw(c, &result, style, (area.centre().0, area.y + 28.0), Align::Centre, theme::accent());
        self.text.draw(c, &other, PLAIN, (area.centre().0, area.y + 62.0), Align::Centre, theme::muted());
    }

    fn draw_part(&mut self, c: &mut Canvas, area: Rect, date: usize, part: usize) {
        let (x, _) = area.centre();
        let (value, name) = if date == 2 {
            (self.days.by[part].to_string().replace('-', "\u{2212}"), ["Years", "Months", "Days"][part])
        } else {
            let day = self.days.dates[date];
            ([MONTHS[day.month as usize - 1].to_string(), day.day.to_string(), day.year.to_string()][part].clone(), "")
        };
        let is_typed = self.days.typed.as_ref().is_some_and(|(own, at, _)| (*own, *at) == (date, part));
        let field = Rect::around(x, area.y + 45.0, area.w - 8.0, 36.0);
        if is_typed {
            c.fill(field, 9.0, theme::tint(0.18));
        }
        self.hover(c, field, 9.0, Hot::Part(date, part));
        let style = Style::ui(if value.len() > 7 { 15.0 } else { 19.0 }, 600);
        self.text.draw(c, &value, style, (x, field.centre().1 - if name.is_empty() { 0.0 } else { 5.0 }), Align::Centre, theme::ink());
        self.text.draw(c, name, Style::ui(10.5, 400), (x, field.centre().1 + 11.0), Align::Centre, theme::muted());
        for (up, y, glyph) in [(true, area.y + 12.0, "\u{E70E}"), (false, area.y + 78.0, "\u{E70D}")] {
            let button = Rect::around(x, y, 44.0, 22.0);
            self.hover(c, button, 8.0, Hot::Step(date, part, up));
            self.text.draw(c, glyph, Style::icon(10.0), button.centre(), Align::Centre, theme::muted());
        }
    }

    fn draw_graph(&mut self, c: &mut Canvas, main: Rect) {
        let field = Rect::new(main.x, main.y + 2.0, main.w, 42.0);
        c.fill(field, 10.0, theme::card());
        self.hot.push((field, Hot::Line));
        self.text.draw(c, "y =", Style::ui(15.0, 500), (field.x + 10.0, field.centre().1), Align::Left, theme::muted());
        if self.line.is_empty() {
            self.text.draw_fit(c, "x^2 \u{2212} 3; sin(x)", Style::ui(15.0, 400), (field.x + 42.0, field.centre().1), field.w - 60.0, theme::faint());
        }
        self.draw_field(c, field.inset(10.0), theme::ink());
        let plot = Rect { y: field.bottom() + 8.0, h: main.bottom() - field.bottom() - 8.0, ..main };
        c.fill(plot, 12.0, theme::card());
        self.hot.push((plot, Hot::Plot));
        let line = self.line.text().replace("sin\u{207B}\u{B9}", "asin");
        let pointer = (self.over == Some(Hot::Plot)).then_some(self.mouse);
        self.graph.draw(c, &mut self.text, plot, &line, self.known.answer, pointer);
    }
}

/// How the window looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mode = MODES.iter().find(|(_, name, _)| name.eq_ignore_ascii_case(kind)).map_or(Mode::Standard, |(mode, ..)| *mode);
    let mut view = Calc::new(mode);
    let lines: &[&str] = match mode {
        Mode::Programmer => &["1234 AND 255", "77<<3"],
        Mode::Graph => &["sin(x); x^2/4-2; 1/x"],
        Mode::Converter => &["26.2"],
        Mode::Dates => &[],
        _ => &["200+10%", "2^64", "\u{221A}(3\u{B2}+4\u{B2})\u{D7}2"],
    };
    for (i, line) in lines.iter().enumerate() {
        view.clear();
        view.set_line(line);
        if i + 1 < lines.len() {
            view.finish();
            view.before = None;
        }
    }
    view.shows_history = kind == "history";
    if kind == "done" {
        view.finish();
        view.memory = 42i128.into();
    }
    if mode == Mode::Converter {
        view.units = [8, 3];
    }
    view.days.dates = [Date { year: 2026, month: 12, day: 30 }, Date { year: 2028, month: 2, day: 14 }];
    let mut canvas = Canvas::with_margin(w, h, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

/// What another press of "=" does again: `+2` in `5+2`.
fn last_step(line: &str, is_programmer: bool) -> Option<&str> {
    let (mut deep, mut last, mut previous) = (0, None, None);
    for (at, c) in line.char_indices().filter(|(_, c)| *c != ' ') {
        match c {
            '(' => deep += 1,
            ')' => deep -= 1,
            '+' | '\u{2212}' | '\u{D7}' | '\u{F7}' if deep == 0 => {
                // A sign, not a step: after another one, in 2E+5, or at the start.
                let follows = previous.is_some_and(|p| !"+\u{2212}\u{D7}\u{F7}^".contains(p) && (is_programmer || p != 'E'));
                last = if follows { Some(at) } else { last };
            }
            _ => {}
        }
        previous = Some(c);
    }
    last.map(|at| &line[at..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_from_the_history_can_be_pasted() {
        assert_eq!(after(Mode::Standard, "2\u{D7}3\u{2212}4\u{F7}2=").line.text(), "4");
    }

    #[test]
    fn equals_repeats_the_last_step() {
        for (typed, result) in [("5+2===", "11"), ("2*3==", "18"), ("9-10==", "\u{2212}11"), ("5==", "5"), ("8/-2==", "2"), ("2*(1+2)==", "18"), ("2^3==", "8"), ("1E+5=+1==", "100002")] {
            assert_eq!(after(Mode::Standard, typed).line.text(), result, "{typed}");
        }
        assert_eq!(after(Mode::Programmer, "5+2==").line.text(), "9");
    }

    fn after(mode: Mode, typed: &str) -> Calc {
        let mut calc = Calc::new(mode);
        typed.chars().for_each(|c| calc.typed(c));
        calc
    }

    #[test]
    fn typing_goes_on_with_the_result() {
        let mut calc = after(Mode::Standard, "2*3=");
        assert_eq!((calc.line.text(), calc.before.as_deref()), ("6", Some("2\u{D7}3")));
        calc.typed('+');
        calc.typed('1');
        assert_eq!(calc.line.text(), "6+1");
        calc.typed('=');
        calc.typed('9');
        assert_eq!((calc.line.text(), calc.history.len()), ("9", 2));
        // Rounded, so the real value is taken along.
        let mut calc = after(Mode::Standard, "10/3=");
        assert_eq!(calc.line.text(), "3.33333333333333");
        "*3=".chars().for_each(|c| calc.typed(c));
        assert_eq!(calc.line.text(), "10");
        assert_eq!(after(Mode::Standard, "5/0=").problem, Some(Trouble::ByZero));
    }

    #[test]
    fn keys_write_what_they_say() {
        let mut calc = Calc::new(Mode::Scientific);
        for key in ["5", "10^x", "2", "+", "sin", "9", "0", ")", "="] {
            calc.press_key(key);
        }
        assert_eq!((calc.line.text(), calc.before.as_deref()), ("501", Some("5\u{D7}10^2+sin(90)")));
        calc.press_key("M+");
        calc.press_key("AC");
        calc.press_key("MR");
        assert_eq!(calc.line.text(), "501");
        calc.press_key("1/x");
        assert_eq!(calc.line.text(), "1\u{F7}(501)");
        assert_eq!(after(Mode::Scientific, "2pi").line.text(), "2\u{3C0}");
        assert_eq!(after(Mode::Standard, "3x4").line.text(), "3\u{D7}4");
        assert_eq!(after(Mode::Graph, "3x").line.text(), "3x");
    }

    #[test]
    fn every_key_does_something() {
        for (mode, ..) in MODES {
            let mut calc = Calc::new(mode);
            for second in [false, true] {
                calc.second = second && mode == Mode::Scientific;
                for key in calc.keys().iter().flat_map(|row| *row).copied() {
                    let shown = calc.shown(key);
                    if matches!(shown, "=" | "AC" | "\u{232B}" | "2nd" | "Swap" | "M+" | "M\u{2212}" | "MC") || shown.ends_with("bit") || ["Deg", "Rad", "Grad"].contains(&shown) {
                        continue;
                    }
                    calc.clear();
                    calc.press_key(shown);
                    assert!(!calc.line.is_empty(), "{shown}");
                }
            }
        }
    }

    #[test]
    fn bases_change_the_line() {
        let mut calc = after(Mode::Programmer, "255");
        calc.change_base(Base::Hex);
        assert_eq!(calc.line.text(), "FF");
        "&f=".chars().for_each(|c| calc.typed(c));
        assert_eq!((calc.line.text(), calc.whole), ("F", 15));
        calc.typed('a');
        assert_eq!(calc.line.text(), "A");
        calc.change_base(Base::Bin);
        assert_eq!(calc.line.text(), "1010");
        assert!(calc.is_off("2") && calc.is_off("A") && !calc.is_off("1") && !calc.is_off("AND"));
    }

    #[test]
    fn dates_are_typed_and_stepped() {
        let mut calc = Calc::new(Mode::Dates);
        calc.days.dates = [Date { year: 2026, month: 1, day: 31 }; 2];
        calc.days.typed = Some((1, 0, String::new()));
        calc.typed('2');
        assert_eq!(calc.days.dates[1], Date { year: 2026, month: 2, day: 28 });
        assert_eq!(calc.days_text(), ("28 days".into(), "1 month".into()));
        calc.step(1, 2, 1);
        assert_eq!(calc.days.dates[1].year, 2027);
        calc.days.adds = true;
        calc.days.by = [0, 1, 0];
        assert_eq!(calc.days_text().0, "Saturday, February 28, 2026");
    }
}
