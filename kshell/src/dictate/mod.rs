//! Win+H without Explorer: a small bar that listens and writes what is said into the window in front.

mod ear;
mod words;

use crate::insert::{caret, press, stroke, takes_text, type_text};
use ear::{Ear, Heard, Order, Source, Trouble};
use kit::window::{pointer, screen_at};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::HSTRING;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TITLE: &str = "kshell dictate";
const NEWS: u32 = WM_APP + 1;
/// A second Win+H closes the bar.
const LEAVE: u32 = WM_APP + 2;
const TICK: usize = 1;
const SHADE: f32 = 26.0;
const PILL: (f32, f32) = (520.0, 52.0);
const WORDS: Style = Style::ui(14.0, 500);
const LABEL: Style = Style::ui(13.0, 600);
const START: f32 = 58.0;
/// Nobody should be heard for longer because the bar was forgotten.
const PATIENCE: Duration = Duration::from_secs(60);
const HINT: &str = "Speak. Say \u{201C}comma\u{201D}, \u{201C}period\u{201D}, \u{201C}new line\u{201D} or \u{201C}scratch that\u{201D}";

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Opening,
    Listens,
    Rests,
    Fails(Trouble),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Microphone,
    Settings,
    Close,
}

struct Dictate {
    source: Source,
    ear: Option<Ear>,
    state: State,
    line: String,
    is_guess: bool,
    flow: words::Flow,
    /// The window that was written into last.
    front: HWND,
    /// How many letters came last, and how the text stood before them.
    written: Option<(usize, words::Flow)>,
    /// Words that found no window yet.
    waits: Vec<(String, u8)>,
    last: Instant,
    text: Text,
    seen: Spring,
    loud: Spring,
    over: Option<Spot>,
    held: Option<Spot>,
}

pub fn show(film: Option<&str>) {
    if let Ok(open) = unsafe { FindWindowW(None, &HSTRING::from(TITLE)) } {
        return Win { hwnd: open }.post(LEAVE, 0, 0);
    }
    kit::window::init();
    kit::settings::Settings::load();
    let source = film.map_or(Source::Microphone, |path| Source::File(PathBuf::from(path)));
    let Ok(win) = Win::overlay(TITLE, WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(Dictate::new(source))) else { return };
    place(win);
    win.show(SW_SHOWNA);
    win.post(NEWS, 1, 0);
    win.timer(TICK, 500, 100);
    kit::window::run();
}

/// At the upper edge, where it covers little, unless the text goes on just there.
fn place(win: Win) {
    let caret = caret(unsafe { GetForegroundWindow() });
    let (area, scale) = screen_at(caret.unwrap_or_else(pointer), true);
    let (w, h) = (PILL.0 + SHADE * 2.0, PILL.1 + SHADE * 2.0);
    let is_in_the_way = caret.is_some_and(|at| at.y as f32 / scale < area.y + h);
    let y = if is_in_the_way { area.bottom() - h + SHADE - 16.0 } else { area.y - SHADE + 10.0 };
    win.lay(Rect::new((area.x + (area.w - w) / 2.0).round(), y.round(), w, h), scale);
}

impl Dictate {
    fn new(source: Source) -> Self {
        Self {
            source,
            ear: None,
            state: State::Opening,
            line: String::new(),
            is_guess: false,
            flow: Default::default(),
            front: HWND::default(),
            written: None,
            waits: Vec::new(),
            last: Instant::now(),
            text: Text::new(),
            seen: Spring { to: 1.0, ..Default::default() },
            loud: Spring::default(),
            over: None,
            held: None,
        }
    }

    fn listen(&mut self, win: Win) {
        self.ear = Some(Ear::open(self.source.clone(), win, NEWS));
        (self.state, self.last) = (State::Opening, Instant::now());
        self.line.clear();
    }

    fn rest(&mut self, why: &str) {
        (self.ear, self.state, self.is_guess) = (None, State::Rests, false);
        self.line = why.to_string();
        self.loud.to = 0.0;
        self.waits.clear();
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Ready(_) => self.state = State::Listens,
            Heard::Level(level) => self.loud.to = level,
            Heard::Guess(words) => {
                (self.line, self.is_guess, self.last) = (words, true, Instant::now());
            }
            Heard::Phrase(words, marks) => {
                self.last = Instant::now();
                self.waits.push((words, marks));
                self.write();
            }
            Heard::Order(Order::Stop) => self.rest("Stopped listening"),
            Heard::Order(Order::TakeBack) => self.take_back(),
            Heard::Unclear if self.is_guess => (self.line, self.is_guess) = ("That was not clear. Say it again?".into(), false),
            Heard::Unclear => {}
            Heard::Over => self.rest("The recording is over"),
            Heard::Failed(trouble) => {
                self.rest("");
                self.state = State::Fails(trouble);
            }
        }
    }

    fn write(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        if self.waits.is_empty() {
            return;
        }
        if !takes_text(front) {
            (self.line, self.is_guess) = ("Click where it should be written".into(), false);
            return;
        }
        if front != self.front {
            (self.flow, self.front) = (Default::default(), front);
        }
        self.line.clear();
        self.is_guess = false;
        for (words, marks) in std::mem::take(&mut self.waits) {
            let before = self.flow.clone();
            let words = self.flow.next(&words, marks);
            type_lines(&words);
            self.line.push_str(&words);
            self.written = Some((words.chars().count(), before));
        }
        self.line = self.line.trim().to_string();
    }

    /// Only in the window that got the words, and only once.
    fn take_back(&mut self) {
        self.is_guess = false;
        let Some((letters, before)) = self.written.take().filter(|_| self.front == unsafe { GetForegroundWindow() }) else {
            self.line = "There is nothing to take back here".into();
            return;
        };
        self.flow = before;
        let back = |_| [stroke(VK_BACK, 0, KEYBD_EVENT_FLAGS(0)), stroke(VK_BACK, 0, KEYEVENTF_KEYUP)];
        press(&(0..letters).flat_map(back).collect::<Vec<_>>());
        self.line = "Taken back".into();
    }

    fn tick(&mut self) {
        if self.state != State::Listens {
            return;
        }
        // While the PC is locked no window is in front.
        if unsafe { GetForegroundWindow() }.is_invalid() && self.last.elapsed() > Duration::from_secs(3) {
            return self.rest("Stopped listening");
        }
        if self.last.elapsed() > PATIENCE {
            return self.rest("Nobody spoke for a while, so it stopped listening");
        }
        self.write();
    }

    fn pill() -> Rect {
        Rect::new(SHADE, SHADE, PILL.0, PILL.1)
    }

    fn spots(&self) -> Vec<(Rect, Spot)> {
        let pill = Self::pill();
        let y = pill.centre().1;
        let mut spots = vec![(Rect::around(pill.x + 30.0, y, 38.0, 38.0), Spot::Microphone), (Rect::around(pill.right() - 27.0, y, 34.0, 34.0), Spot::Close)];
        if self.settings().is_some() {
            spots.push((Rect::new(pill.right() - 138.0, y - 16.0, 88.0, 32.0), Spot::Settings));
        }
        spots
    }

    fn at(&self, x: f32, y: f32) -> Option<Spot> {
        self.spots().into_iter().find(|(place, _)| place.has(x, y)).map(|(_, spot)| spot)
    }

    /// The page of the settings that helps.
    fn settings(&self) -> Option<&'static str> {
        match self.state {
            State::Fails(Trouble::NoMicrophone) => Some("ms-settings:sound"),
            State::Fails(Trouble::Shut) => Some("ms-settings:privacy-microphone"),
            State::Fails(Trouble::NoLanguage) => Some("ms-settings:regionlanguage"),
            _ => None,
        }
    }

    fn words(&self) -> &str {
        match self.state {
            State::Opening => "One moment\u{2026}",
            State::Fails(Trouble::NoMicrophone) => "There is no microphone",
            State::Fails(Trouble::Shut) => "Programs may not use the microphone",
            State::Fails(Trouble::NoLanguage) => "Windows has no speech recognition here yet",
            State::Fails(Trouble::Other) => "The speech recognition of Windows does not start",
            State::Listens if self.line.is_empty() => HINT,
            _ => &self.line,
        }
    }

    fn click(&mut self, win: Win, spot: Spot) {
        match spot {
            Spot::Close => win.close(),
            Spot::Settings => {
                if let Some(page) = self.settings() {
                    crate::spawn(&["--open", page, "open"]);
                }
                win.close();
            }
            Spot::Microphone if self.ear.is_some() => self.rest("Not listening. Click the microphone to go on"),
            Spot::Microphone => self.listen(win),
        }
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let (pill, round) = (Self::pill(), PILL.1 / 2.0);
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, round, 14.0, rgba(0x000000, 80).fade(seen));
        c.fill(pill, round, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, round, 1.0, theme::shade(26).fade(seen));
        let (is_on, spots) = (self.state == State::Listens, self.spots());
        for (place, spot) in &spots {
            let is_over = self.over == Some(*spot);
            let (x, y) = place.centre();
            match spot {
                Spot::Microphone => {
                    let ring = place.w - 8.0 + 14.0 * self.loud.x.clamp(0.0, 1.0);
                    if is_on {
                        c.fill(Rect::around(x, y, ring, ring), ring / 2.0, theme::accent().fade(0.3 * seen));
                    }
                    let ground = if is_on { theme::accent() } else { theme::shade(if is_over { 40 } else { 26 }) };
                    c.fill(Rect::around(x, y, 32.0, 32.0), 16.0, ground.fade(seen));
                    let ink = if is_on { theme::WHITE } else { theme::ink() };
                    self.text.draw(c, "\u{E720}", Style::icon(15.0), (x, y), Align::Centre, ink.fade(seen));
                }
                Spot::Close => {
                    if is_over {
                        c.fill(*place, 17.0, theme::shade(26).fade(seen));
                    }
                    self.text.draw(c, "\u{E711}", Style::icon(12.0), (x, y), Align::Centre, theme::muted().fade(seen));
                }
                Spot::Settings => {
                    c.fill(*place, 16.0, theme::accent().fade(if is_over { seen } else { 0.9 * seen }));
                    self.text.draw(c, "Settings", LABEL, (x, y), Align::Centre, theme::WHITE.fade(seen));
                }
            }
        }
        let end = spots.iter().filter(|(_, spot)| *spot != Spot::Microphone).map(|(place, _)| place.x).fold(pill.right(), f32::min);
        let words = self.words().replace('\n', " ");
        let shown = words::tail(&words, end - pill.x - START - 10.0, |part| self.text.width(part, WORDS));
        let is_quiet = self.is_guess || (is_on && self.line.is_empty()) || self.state == State::Opening;
        let ink = if is_quiet { theme::muted() } else { theme::ink() };
        self.text.draw(c, &shown, WORDS, (pill.x + START, pill.centre().1 - 0.5), Align::Left, ink.fade(seen));
    }
}

/// A new line comes with Shift, since Enter alone would send a message off.
fn type_lines(text: &str) {
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            let down = KEYBD_EVENT_FLAGS(0);
            press(&[stroke(VK_SHIFT, 0, down), stroke(VK_RETURN, 0, down), stroke(VK_RETURN, 0, KEYEVENTF_KEYUP), stroke(VK_SHIFT, 0, KEYEVENTF_KEYUP)]);
        }
        type_text(line);
    }
}

impl View for Dictate {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, 1, _) => self.listen(win),
            Event::User(NEWS, ..) => {
                while let Some(heard) = self.ear.as_ref().and_then(|ear| ear.news.try_recv().ok()) {
                    self.hear(heard);
                }
            }
            Event::User(LEAVE, ..) | Event::Close => {
                self.ear = None;
                return kit::window::quit();
            }
            Event::User(WM_DISPLAYCHANGE, ..) => place(win),
            Event::Timer(TICK) => self.tick(),
            Event::Move(x, y) if self.over == self.at(x, y) => return,
            Event::Move(x, y) => self.over = self.at(x, y),
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(spot) = self.held.take().filter(|spot| self.at(x, y) == Some(*spot)) {
                    self.click(win, spot);
                }
            }
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.26, 0.9) | self.loud.step(dt, 0.12, 1.0);
        self.draw(canvas);
        moving
    }
}

/// `--shot-dictate`
pub fn shot(scene: &str, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut bar = Dictate::new(Source::Microphone);
    bar.seen.jump(1.0);
    match scene {
        "speaks" => {
            bar.state = State::Listens;
            bar.loud.jump(0.7);
            bar.hear(Heard::Guess("the new version of the program is ready and it works a lot better than the old one".into()));
        }
        "wrote" => (bar.state, bar.line) = (State::Listens, "What should I do about it?".into()),
        "listens" => bar.state = State::Listens,
        "rests" => bar.rest("Not listening. Click the microphone to go on"),
        "deaf" => bar.state = State::Fails(Trouble::NoMicrophone),
        "shut" => bar.state = State::Fails(Trouble::Shut),
        "strange" => bar.state = State::Fails(Trouble::NoLanguage),
        _ => {}
    }
    let mut canvas = Canvas::new((PILL.0 + SHADE * 2.0) as i32, (PILL.1 + SHADE * 2.0) as i32);
    bar.draw(&mut canvas);
    canvas.save(path)
}
