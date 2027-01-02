//! The window, with a page for each of its four uses.

use crate::{look, tune};
use kit::clock::{self, Alarm, Clock, Timer, HOUR, MINUTE, SECOND};
use kit::motion::Scroll;
use kit::places::{self, There};
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Color, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
use std::time::SystemTime;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
const TICK: usize = 1;
/// The moment that something rings.
const RING: usize = 2;
const HEADER: f32 = 48.0;
const TABS: f32 = 40.0;
const EDGE: f32 = 16.0;
const GAP: f32 = 8.0;
const SMALL: Style = Style::ui(12.5, 450);
const NAME: Style = Style::ui(14.0, 600);
/// In minutes.
const PRESETS: [u64; 8] = [1, 3, 5, 10, 15, 20, 30, 60];
const SNOOZES: [u16; 6] = [0, 5, 10, 15, 20, 30];
const LONGEST: usize = 80;
/// How many cities are listed while one is looked for.
const FOUND: usize = 40;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Alarms,
    Timers,
    Stopwatch,
    World,
}

pub const PAGES: [(Page, &str, &str); 4] =
    [(Page::Alarms, "Alarms", "\u{EA8F}"), (Page::Timers, "Timers", "\u{E916}"), (Page::Stopwatch, "Stopwatch", "\u{E823}"), (Page::World, "World", "\u{E774}")];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Page(Page),
    Add,
    Alarm(usize),
    Switch(usize),
    Part(usize),
    Step(usize, bool),
    Day(usize),
    Name,
    Tune,
    Hear,
    Snooze,
    Delete,
    Cancel,
    Save,
    Preset(usize),
    Start,
    Toggle(usize),
    More(usize),
    Reset(usize),
    Drop(usize),
    Go,
    Lap,
    Clear,
    Copy,
    Search,
    Found(usize),
    Leave(usize),
}

/// An alarm while it is changed.
struct Edit {
    /// Which one it was, or a new one.
    at: Option<usize>,
    alarm: Alarm,
}

pub struct View {
    page: Page,
    clock: Clock,
    /// The state of the file that `clock` is from.
    read: Option<SystemTime>,
    edit: Option<Edit>,
    /// Hours, minutes and seconds of the next timer.
    length: [u32; 3],
    /// The part of a time that is typed, with its digits so far.
    typed: Option<(usize, String)>,
    name: Input,
    is_naming: bool,
    /// Looking for a city.
    search: Option<Input>,
    there: Vec<(String, There)>,
    playing: Option<tune::Playing>,
    /// What was rung for already, so it is not asked for twice.
    rung: u64,
    scroll: Scroll,
    /// How much of the list is out of sight.
    most: f32,
    /// The list while it is drawn: nothing outside can be clicked.
    list: Option<Rect>,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

fn page_file() -> std::path::PathBuf {
    kit::settings::folder().join("clock page.txt")
}

impl View {
    /// Opens with a page, or with the one it was left with.
    pub fn new(page: Option<Page>) -> Self {
        let kept = || std::fs::read_to_string(page_file()).ok().and_then(|name| PAGES.iter().find(|(_, own, _)| *own == name).map(|(page, ..)| *page));
        Self {
            page: page.or_else(kept).unwrap_or(Page::Alarms),
            clock: Clock::default(),
            read: None,
            edit: None,
            length: [0, 5, 0],
            typed: None,
            name: Input::default(),
            is_naming: false,
            search: None,
            there: Vec::new(),
            playing: None,
            rung: 0,
            scroll: Scroll::default(),
            most: 0.0,
            list: None,
            maximised: false,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        }
    }

    fn go(&mut self, page: Page) {
        if page == self.page && self.edit.is_none() && self.search.is_none() {
            return;
        }
        self.page = page;
        (self.edit, self.search, self.typed, self.playing, self.is_naming) = (None, None, None, None, false);
        self.name.clear();
        self.scroll = Scroll::default();
        self.look_abroad();
        if !cfg!(test) {
            let _ = std::fs::write(page_file(), PAGES.iter().find(|(own, ..)| *own == page).map_or("", |(_, name, _)| name));
        }
    }

    fn look_abroad(&mut self) {
        let places: Vec<String> = match &self.search {
            Some(words) => places::find(words.text()).into_iter().take(FOUND).map(String::from).collect(),
            None => self.clock.places.clone(),
        };
        self.there = places.into_iter().filter_map(|city| Some((city.clone(), places::in_zone(places::zone_of(&city)?)?))).collect();
    }

    /// Takes in what the ringing card has changed.
    fn catch_up(&mut self) {
        let now = std::fs::metadata(clock::file()).and_then(|file| file.modified()).ok();
        if now != self.read {
            self.read = now;
            self.clock = Clock::read();
            self.look_abroad();
        }
    }

    fn change<T>(&mut self, how: impl FnOnce(&mut Clock) -> T) -> T {
        // Tests must not touch what the user has set.
        let answer = if cfg!(test) { how(&mut self.clock) } else { clock::change(how) };
        if !cfg!(test) {
            self.catch_up();
        }
        answer
    }

    /// How often there is something new to see.
    fn pace(&self) -> u32 {
        match self.page {
            Page::Stopwatch if self.clock.watch.since.is_some() => 33,
            Page::Timers if self.clock.timers.iter().any(|timer| timer.ends.is_some()) => 100,
            _ => 1000,
        }
    }

    /// Sets the timers of the window for what comes next.
    fn wind(&mut self, win: Win) {
        win.timer(TICK, self.pace(), 0);
        match self.clock.next() {
            Some(next) if next > self.rung => {
                let rest = next.saturating_sub(clock::now());
                // Longer waits are counted again before they end, as they stand still while the PC sleeps.
                win.timer(RING, rest.clamp(10, HOUR) as u32, 0);
            }
            _ => win.stop_timer(RING),
        }
    }

    fn ring(&mut self) {
        let Some(next) = self.clock.next().filter(|next| *next <= clock::now() && *next > self.rung) else { return };
        self.rung = next;
        if let Ok(own) = std::env::current_exe() {
            let _ = kit::begin(std::process::Command::new(own).arg("--ring"));
        }
    }

    fn edit(&mut self, at: Option<usize>) {
        let now = clock::now();
        let alarm = at.and_then(|at| self.clock.alarms.get(at).cloned()).unwrap_or_else(|| {
            let soon = clock::local(now + HOUR);
            Alarm { minute: soon.wHour * 60, days: 0, is_on: true, name: String::new(), tune: 0, snooze: 10, since: now, again: None }
        });
        self.name = Input::new(&alarm.name, 0);
        (self.typed, self.is_naming) = (at.is_none().then(|| (0, String::new())), false);
        self.edit = Some(Edit { at, alarm });
        self.scroll = Scroll::default();
    }

    fn save(&mut self) {
        let Some(Edit { at, alarm }) = self.edit.take() else { return };
        let alarm = Alarm { name: self.name.text().trim().into(), is_on: true, since: clock::now(), again: None, ..alarm };
        self.change(|clock| {
            match at.and_then(|at| clock.alarms.get_mut(at)) {
                Some(own) => *own = alarm,
                None => clock.alarms.push(alarm),
            }
            clock.alarms.sort_by_key(|alarm| alarm.minute);
        });
        self.end_edit();
    }

    fn end_edit(&mut self) {
        (self.edit, self.typed, self.playing, self.is_naming) = (None, None, None, false);
        self.name.clear();
    }

    fn start(&mut self, length: u64) {
        if length == 0 {
            return;
        }
        let mut timer = Timer { name: self.name.text().trim().into(), ..Timer::new(length) };
        timer.start(clock::now());
        self.change(|clock| clock.timers.insert(0, timer));
        (self.typed, self.is_naming) = (None, false);
        self.name.clear();
    }

    fn typed_length(&self) -> u64 {
        let [hours, minutes, seconds] = self.length.map(u64::from);
        hours * HOUR + minutes * MINUTE + seconds * SECOND
    }

    /// The parts of the time on this page: what each is now, and the most it may be.
    fn part(&self, part: usize) -> (u32, u32, u32) {
        match &self.edit {
            None => (self.length[part], 0, if part == 0 { 99 } else { 59 }),
            Some(edit) => {
                let (hour, minute) = (edit.alarm.minute as u32 / 60, edit.alarm.minute as u32 % 60);
                match part {
                    0 if look::has_half_days() => ((hour + 11) % 12 + 1, 1, 12),
                    0 => (hour, 0, 23),
                    1 => (minute, 0, 59),
                    _ => (hour / 12, 0, 1),
                }
            }
        }
    }

    fn set_part(&mut self, part: usize, value: u32) {
        let Some(edit) = &mut self.edit else { return self.length[part] = value };
        let (hour, minute) = (edit.alarm.minute as u32 / 60, edit.alarm.minute as u32 % 60);
        edit.alarm.minute = match part {
            0 if look::has_half_days() => (value % 12 + hour / 12 * 12) * 60 + minute,
            0 => value * 60 + minute,
            1 => hour * 60 + value,
            _ => (hour % 12 + value * 12) * 60 + minute,
        } as u16;
    }

    fn step(&mut self, part: usize, by: i32) {
        let (value, least, most) = self.part(part);
        let count = (most - least + 1) as i32;
        self.set_part(part, ((value as i32 - least as i32 + by).rem_euclid(count) + least as i32) as u32);
    }

    fn parts(&self) -> usize {
        if self.edit.is_none() || look::has_half_days() { 3 } else { 2 }
    }

    fn type_digit(&mut self, digit: char) {
        let Some((part, mut digits)) = self.typed.take() else { return };
        digits.push(digit);
        let (_, least, most) = self.part(part);
        let value: u32 = digits.parse().unwrap_or(0);
        if value >= least && value <= most {
            self.set_part(part, value);
        }
        // Another digit would be too much, so it belongs to the next part.
        let is_full = digits.len() == 2 || value * 10 > most;
        self.typed = Some(if is_full && part + 1 < self.parts() { (part + 1, String::new()) } else if is_full { (part, String::new()) } else { (part, digits) });
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn pick(&self, win: Win, hot: Hot, items: Vec<Item>) -> Option<u32> {
        let area = self.hot.iter().find(|(_, own)| *own == hot)?.0;
        popup::show(win, win.screen(area.x, area.bottom() + 4.0), items)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        let now = clock::now();
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Page(page) => self.go(page),
            Hot::Add if self.page == Page::World => {
                self.search = Some(Input::default());
                self.scroll = Scroll::default();
                self.look_abroad();
            }
            Hot::Add => self.edit(None),
            Hot::Alarm(at) => self.edit(Some(at)),
            Hot::Switch(at) => self.change(|clock| {
                if let Some(alarm) = clock.alarms.get_mut(at) {
                    let is_on = !(alarm.is_on || alarm.again.is_some());
                    (alarm.is_on, alarm.since, alarm.again) = (is_on, now, None);
                }
            }),
            Hot::Part(2) if self.edit.is_some() => self.step(2, 1),
            Hot::Part(part) => (self.typed, self.is_naming) = (Some((part, String::new())), false),
            Hot::Step(part, up) => self.step(part, if up { 1 } else { -1 }),
            Hot::Day(day) => {
                if let Some(edit) = &mut self.edit {
                    edit.alarm.days ^= 1 << day;
                }
            }
            Hot::Name => (self.typed, self.is_naming) = (None, true),
            Hot::Tune => {
                let Some(now) = self.edit.as_ref().map(|edit| edit.alarm.tune) else { return };
                let items = tune::NAMES.iter().zip(1..).map(|(name, id)| Item::new(id, *name).mark(Mark::Dot, id as usize == now + 1)).collect();
                if let (Some(id), Some(edit)) = (self.pick(win, hot, items), &mut self.edit) {
                    edit.alarm.tune = id as usize - 1;
                    self.playing = Some(tune::play(id as usize - 1, true));
                }
            }
            Hot::Hear => self.playing = self.edit.as_ref().map(|edit| tune::play(edit.alarm.tune, true)),
            Hot::Snooze => {
                let Some(now) = self.edit.as_ref().map(|edit| edit.alarm.snooze) else { return };
                let items = SNOOZES.iter().zip(1..).map(|(minutes, id)| Item::new(id, snooze_name(*minutes)).mark(Mark::Dot, *minutes == now)).collect();
                if let (Some(id), Some(edit)) = (self.pick(win, hot, items), &mut self.edit) {
                    edit.alarm.snooze = SNOOZES[id as usize - 1];
                }
            }
            Hot::Delete => {
                if let Some(at) = self.edit.as_ref().and_then(|edit| edit.at) {
                    self.change(|clock| (at < clock.alarms.len()).then(|| clock.alarms.remove(at)));
                }
                self.end_edit();
            }
            Hot::Cancel if self.search.is_some() => self.end_search(),
            Hot::Cancel => self.end_edit(),
            Hot::Save => self.save(),
            Hot::Preset(which) => self.start(PRESETS[which] * MINUTE),
            Hot::Start => self.start(self.typed_length()),
            Hot::Toggle(at) => self.with_timer(at, |timer| if timer.ends.is_some() { timer.pause(now) } else { timer.start(now) }),
            Hot::More(at) => self.with_timer(at, |timer| match &mut timer.ends {
                Some(ends) => *ends += MINUTE,
                None => timer.left += MINUTE,
            }),
            Hot::Reset(at) => self.with_timer(at, Timer::reset),
            Hot::Drop(at) => {
                self.change(|clock| (at < clock.timers.len()).then(|| clock.timers.remove(at)));
            }
            Hot::Go => self.change(|clock| {
                let watch = &mut clock.watch;
                (watch.before, watch.since) = (watch.shows(now), if watch.since.is_some() { None } else { Some(now) });
            }),
            Hot::Lap => self.change(|clock| clock.watch.laps.push(clock.watch.shows(now))),
            Hot::Clear => self.change(|clock| clock.watch = Default::default()),
            Hot::Copy => {
                let lines: Vec<String> = self.laps().iter().enumerate().map(|(i, (lap, total))| format!("{}\t{}\t{}", i + 1, look::run(*lap), look::run(*total))).collect();
                kit::input::copy(&lines.join("\r\n"));
            }
            Hot::Found(at) => {
                if let Some((city, _)) = self.there.get(at).cloned() {
                    self.change(|clock| if !clock.places.contains(&city) { clock.places.push(city) });
                }
                self.end_search();
            }
            Hot::Leave(at) => {
                self.change(|clock| (at < clock.places.len()).then(|| clock.places.remove(at)));
            }
            Hot::Search => {}
        }
        self.wind(win);
    }

    fn with_timer(&mut self, at: usize, how: impl FnOnce(&mut Timer)) {
        self.change(|clock| clock.timers.get_mut(at).map(how));
    }

    fn end_search(&mut self) {
        self.search = None;
        self.scroll = Scroll::default();
        self.look_abroad();
    }

    /// How long each lap took and when it ended, with the one that runs as the last.
    fn laps(&self) -> Vec<(u64, u64)> {
        let watch = &self.clock.watch;
        if watch.laps.is_empty() {
            return Vec::new();
        }
        let ends = watch.laps.iter().copied().chain([watch.shows(clock::now())]);
        let starts = [0].into_iter().chain(watch.laps.iter().copied());
        starts.zip(ends).map(|(start, end)| (end.saturating_sub(start), end)).collect()
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let ctrl = key_down(VK_CONTROL);
        let page = PAGES.iter().position(|(page, ..)| *page == self.page).unwrap_or(0);
        match key {
            _ if ctrl && (VK_1.0..=VK_4.0).contains(&key.0) => self.go(PAGES[(key.0 - VK_1.0) as usize].0),
            VK_TAB if ctrl => self.go(PAGES[(page + if key_down(VK_SHIFT) { 3 } else { 1 }) % 4].0),
            VK_N if ctrl && matches!(self.page, Page::Alarms | Page::World) => self.press(win, Hot::Add),
            VK_ESCAPE if self.edit.is_some() || self.search.is_some() => self.press(win, Hot::Cancel),
            VK_ESCAPE => (self.typed, self.is_naming) = (None, false),
            VK_RETURN if self.edit.is_some() => self.press(win, Hot::Save),
            VK_RETURN if self.search.is_some() => self.press(win, Hot::Found(0)),
            VK_RETURN if self.page == Page::Timers => self.press(win, Hot::Start),
            VK_RETURN | VK_SPACE if self.page == Page::Stopwatch => self.press(win, Hot::Go),
            VK_L if self.page == Page::Stopwatch && self.clock.watch.since.is_some() => self.press(win, Hot::Lap),
            VK_R if self.page == Page::Stopwatch && self.clock.watch.since.is_none() => self.press(win, Hot::Clear),
            VK_TAB if self.edit.is_some() || self.page == Page::Timers => {
                let at = if self.is_naming { self.parts() } else { self.typed.as_ref().map_or(self.parts(), |(part, _)| *part) };
                let next = (at + if key_down(VK_SHIFT) { self.parts() } else { 1 }) % (self.parts() + 1);
                self.is_naming = next == self.parts();
                self.typed = (!self.is_naming).then(|| (next, String::new()));
            }
            VK_UP | VK_DOWN if self.typed.is_some() => {
                let part = self.typed.as_ref().map_or(0, |(part, _)| *part);
                self.step(part, if key == VK_UP { 1 } else { -1 });
                self.typed = Some((part, String::new()));
            }
            VK_LEFT | VK_RIGHT if self.typed.is_some() => {
                let part = self.typed.as_ref().map_or(0, |(part, _)| *part);
                let next = if key == VK_LEFT { part.saturating_sub(1) } else { (part + 1).min(self.parts() - 1) };
                self.typed = Some((next, String::new()));
            }
            _ => self.field_key(key),
        }
    }

    fn field_key(&mut self, key: VIRTUAL_KEY) {
        if let Some(search) = &mut self.search {
            search.key(key.0);
            self.scroll = Scroll::default();
            self.look_abroad();
        } else if self.is_naming {
            self.name.key(key.0);
        }
    }

    fn letter(&mut self, c: char) {
        if let Some(search) = &mut self.search {
            search.char(c);
            self.scroll = Scroll::default();
            self.look_abroad();
        } else if self.is_naming && self.name.text().len() < LONGEST {
            self.name.char(c);
        } else if self.typed.is_some() {
            let half = self.edit.is_some() && self.parts() == 3;
            match c.to_ascii_lowercase() {
                'a' if half => self.set_part(2, 0),
                'p' if half => self.set_part(2, 1),
                ':' | '.' | ' ' => {
                    let next = self.typed.as_ref().map_or(0, |(part, _)| (part + 1).min(self.parts() - 1));
                    self.typed = Some((next, String::new()));
                }
                c if c.is_ascii_digit() => self.type_digit(c),
                _ => {}
            }
        } else if self.page == Page::Timers && c.is_ascii_digit() {
            self.typed = Some((1, String::new()));
            self.type_digit(c);
        }
    }
}

fn snooze_name(minutes: u16) -> String {
    if minutes == 0 { "Off".into() } else { format!("{minutes} minutes") }
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                self.catch_up();
                self.wind(win);
            }
            Event::User(WM_COPYDATA, ..) => {
                while let Some(word) = win.handed() {
                    if let Some(page) = crate::page(&word) {
                        self.go(page);
                    }
                }
                win.focus();
            }
            Event::Timer(TICK) => {
                self.catch_up();
                self.wind(win);
                if win.minimised() {
                    return;
                }
                if self.page == Page::World && clock::local(clock::now()).wSecond == 0 {
                    self.look_abroad();
                }
            }
            Event::Timer(RING) => {
                self.ring();
                self.wind(win);
                return;
            }
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if self.held.is_none() {
                    (self.typed, self.is_naming) = (None, false);
                }
                let field = self.hot.iter().find(|(_, hot)| matches!(hot, Hot::Name | Hot::Search) && Some(*hot) == self.held).map(|(area, _)| *area);
                if let Some(area) = field {
                    let input = self.search.as_mut().unwrap_or(&mut self.name);
                    input.click(&mut self.text, NAME, area.x + if self.held == Some(Hot::Search) { 38.0 } else { 14.0 }, x);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Wheel(by) => match self.over {
                Some(Hot::Part(part) | Hot::Step(part, _)) => self.step(part, if by > 0.0 { 1 } else { -1 }),
                _ => self.scroll.wheel(-by * 80.0, self.most),
            },
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(c) if !c.is_control() => self.letter(c),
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
        if matches!(self.over, Some(Hot::Name | Hot::Search)) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (380, 520)
    }
}

/// The pages.
impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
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
        self.draw_header(c, w);
        // In a wide window the page stays in the middle, where it can be taken in at a glance.
        let wide = (w - 2.0 * EDGE).min(620.0);
        let main = Rect::new((w - wide) / 2.0, HEADER + TABS + 14.0, wide, h - HEADER - TABS - 14.0);
        match self.page {
            Page::Alarms if self.edit.is_some() => self.draw_edit(c, main),
            Page::Alarms => self.draw_alarms(c, main),
            Page::Timers => self.draw_timers(c, main),
            Page::Stopwatch => self.draw_watch(c, main),
            Page::World if self.search.is_some() => self.draw_search(c, main),
            Page::World => self.draw_world(c, main),
        }
        moving || self.scroll.is_past(self.most)
    }

    fn draw_header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, if self.maximised { "\u{E923}" } else { "\u{E922}" }), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            self.icon(c, Rect::around(w - 26.0 - i as f32 * 34.0, y, 32.0, 32.0), glyph, 10.5, hot, theme::ink());
        }
        self.text.draw(c, "Clock", Style::ui(15.0, 600), (EDGE + 2.0, y), Align::Left, theme::ink());
        let room = (w - 2.0 * EDGE).min(620.0);
        let (left, wide) = ((w - room) / 2.0, room / 4.0);
        c.fill(Rect::new(left, HEADER, room, TABS), 12.0, theme::card());
        for (i, (page, name, glyph)) in PAGES.into_iter().enumerate() {
            let tab = Rect::new(left + i as f32 * wide, HEADER, wide, TABS).inset(3.0);
            let is_open = page == self.page;
            if is_open {
                c.fill(tab, 9.0, theme::tint(0.2));
            }
            self.hover(c, tab, 9.0, Hot::Page(page));
            let style = Style::ui(12.5, if is_open { 600 } else { 500 });
            let all = self.text.width(name, style) + 21.0;
            let (x, y) = (tab.centre().0 - all / 2.0, tab.centre().1);
            let ink = if is_open { theme::accent() } else { theme::muted() };
            self.text.draw(c, glyph, Style::icon(13.5), (x + 7.0, y), Align::Centre, ink);
            self.text.draw(c, name, style, (x + 21.0, y), Align::Left, if is_open { theme::ink() } else { theme::muted() });
        }
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.can_press(area, hot);
    }

    fn can_press(&mut self, area: Rect, hot: Hot) {
        let area = self.list.map_or(area, |list| {
            let top = area.y.max(list.y);
            Rect { y: top, h: area.bottom().min(list.bottom()) - top, ..area }
        });
        if area.h > 1.0 {
            self.hot.push((area, hot));
        }
    }

    fn icon(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot, ink: Color) {
        self.hover(c, area, area.h.min(area.w) / 2.0 - if area.h > 34.0 { 0.0 } else { 7.0 }, hot);
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, ink);
    }

    fn pill(&mut self, c: &mut Canvas, area: Rect, name: &str, is_main: bool, hot: Hot) {
        let (fill, ink) = if is_main { (theme::accent(), theme::WHITE) } else { (theme::card(), theme::ink()) };
        c.fill(area, area.h / 2.0, fill);
        self.hover(c, area, area.h / 2.0, hot);
        self.text.draw(c, name, Style::ui(13.5, 600), area.centre(), Align::Centre, ink);
    }

    /// The line above a list, with the button that adds to it.
    fn draw_top(&mut self, c: &mut Canvas, main: Rect, words: &str, add: &str) {
        let y = main.y + 17.0;
        let wide = self.text.width(add, Style::ui(13.5, 600)) + 32.0;
        self.text.draw_fit(c, words, SMALL, (main.x + 4.0, y), main.w - wide - 16.0, theme::muted());
        self.pill(c, Rect::new(main.right() - wide, main.y, wide, 34.0), add, true, Hot::Add);
    }

    /// Draws a list that scrolls below `top`; `row` draws one of `count` rows.
    fn draw_list(&mut self, c: &mut Canvas, main: Rect, top: f32, count: usize, tall: f32, mut row: impl FnMut(&mut Self, &mut Canvas, Rect, usize)) {
        let list = Rect::new(main.x, top, main.w, main.bottom() - top);
        self.most = (count as f32 * (tall + GAP) + EDGE - GAP - list.h).max(0.0);
        self.list = Some(list);
        let down = self.scroll.x();
        c.clipped(list, |c| {
            for i in 0..count {
                let area = Rect::new(list.x, list.y + i as f32 * (tall + GAP) - down, list.w, tall);
                if area.bottom() > list.y && area.y < list.bottom() {
                    row(self, c, area, i);
                }
            }
        });
        self.list = None;
    }

    fn draw_empty(&mut self, c: &mut Canvas, main: Rect, glyph: &str, title: &str, about: &str) {
        let (x, y) = main.centre();
        self.text.draw(c, glyph, Style::icon(38.0), (x, y - 60.0), Align::Centre, theme::faint());
        self.text.draw(c, title, Style::ui(16.0, 600), (x, y - 12.0), Align::Centre, theme::ink());
        self.text.draw(c, about, SMALL, (x, y + 12.0), Align::Centre, theme::muted());
        self.most = 0.0;
    }

    fn draw_alarms(&mut self, c: &mut Canvas, main: Rect) {
        let (now, count) = (clock::now(), self.clock.alarms.len());
        let next = self.clock.alarms.iter().filter_map(Alarm::next).min();
        let words = next.map_or(if count > 0 { "All alarms are off".into() } else { String::new() }, |next| format!("Rings {}", look::until(next.saturating_sub(now))));
        self.draw_top(c, main, &words, "New alarm");
        if count == 0 {
            return self.draw_empty(c, main, "\u{EA8F}", "No alarms yet", "They also ring when this window is closed. The PC has to be awake");
        }
        self.draw_list(c, main, main.y + 46.0, count, 80.0, |this, c, card, i| {
            let alarm = this.clock.alarms[i].clone();
            let is_on = alarm.is_on || alarm.again.is_some();
            c.fill(card, 14.0, theme::card());
            this.hover(c, card, 14.0, Hot::Alarm(i));
            let ink = if is_on { theme::ink() } else { theme::faint() };
            let time = clock::time(alarm.minute / 60, alarm.minute % 60, look::has_half_days());
            this.text.draw(c, &time, Style::ui(30.0, 600), (card.x + 18.0, card.y + 30.0), Align::Left, ink);
            let days = alarm.again.map_or_else(|| look::days(&alarm, now), |again| format!("Snoozed until {}", look::time_of(again)));
            let about = if alarm.name.is_empty() { days } else { format!("{}  \u{B7}  {days}", alarm.name) };
            this.text.draw_fit(c, &about, SMALL, (card.x + 19.0, card.y + 59.0), card.w - 100.0, if is_on { theme::muted() } else { theme::faint() });
            this.draw_switch(c, (card.right() - 40.0, card.centre().1), is_on, Hot::Switch(i));
        });
    }

    fn draw_switch(&mut self, c: &mut Canvas, (x, y): (f32, f32), is_on: bool, hot: Hot) {
        let track = Rect::around(x, y, 44.0, 24.0);
        c.fill(track, 12.0, if is_on { theme::accent() } else { theme::shade(46) });
        c.fill(Rect::around(if is_on { x + 10.0 } else { x - 10.0 }, y, 18.0, 18.0), 9.0, theme::WHITE);
        self.can_press(track.inset(-8.0), hot);
    }

    /// One part of a time, with a way to count it up and down.
    fn draw_part(&mut self, c: &mut Canvas, (x, y): (f32, f32), part: usize, value: &str, label: &str) {
        let field = Rect::around(x, y, 84.0, 64.0);
        let is_typed = self.typed.as_ref().is_some_and(|(own, _)| *own == part);
        c.fill(field, 14.0, if is_typed { theme::tint(0.2) } else { theme::page() });
        self.hover(c, field, 14.0, Hot::Part(part));
        let lift = if label.is_empty() { 0.0 } else { 6.0 };
        self.draw_digits(c, value, Style::ui(if value.len() > 2 { 24.0 } else { 34.0 }, 600), (x, y - lift), if is_typed { theme::accent() } else { theme::ink() });
        self.text.draw(c, label, Style::ui(10.5, 450), (x, y + 21.0), Align::Centre, theme::muted());
        for (up, y, glyph) in [(true, y - 46.0, "\u{E70E}"), (false, y + 46.0, "\u{E70D}")] {
            let button = Rect::around(x, y, 52.0, 22.0);
            self.hover(c, button, 8.0, Hot::Step(part, up));
            self.text.draw(c, glyph, Style::icon(10.0), button.centre(), Align::Centre, theme::muted());
        }
    }

    /// Digits that all take the same room, so a running time stands still.
    fn draw_digits(&mut self, c: &mut Canvas, digits: &str, style: Style, (x, y): (f32, f32), ink: Color) -> f32 {
        let cell = self.text.width("0", style);
        let wide = |this: &mut Self, letter: &str| if letter.chars().all(|c| c.is_ascii_digit()) { cell } else { this.text.width(letter, style) + cell * 0.12 };
        let letters: Vec<String> = digits.chars().map(String::from).collect();
        let widths: Vec<f32> = letters.iter().map(|letter| wide(self, letter)).collect();
        let all: f32 = widths.iter().sum();
        let mut left = x - all / 2.0;
        for (letter, wide) in letters.iter().zip(widths) {
            self.text.draw(c, letter, style, (left + wide / 2.0, y), Align::Centre, ink);
            left += wide;
        }
        all
    }

    fn draw_field(&mut self, c: &mut Canvas, area: Rect, hint: &str) {
        c.fill(area, 11.0, if self.page == Page::Timers { theme::page() } else { theme::card() });
        if self.is_naming {
            c.stroke(area, 11.0, 1.5, theme::accent());
        }
        self.can_press(area, Hot::Name);
        let inner = Rect { x: area.x + 14.0, w: area.w - 28.0, ..area };
        if self.name.is_empty() {
            self.text.draw(c, hint, NAME, (inner.x, inner.centre().1 - 0.5), Align::Left, theme::faint());
        }
        if self.is_naming {
            self.name.draw(c, &mut self.text, NAME, inner, theme::ink());
        } else {
            let name = self.name.text().to_string();
            self.text.draw_fit(c, &name, NAME, (inner.x, inner.centre().1 - 0.5), inner.w, theme::ink());
        }
    }

    fn draw_edit(&mut self, c: &mut Canvas, main: Rect) {
        let Some(Edit { at, alarm }) = &self.edit else { return };
        let (is_old, alarm) = (at.is_some(), alarm.clone());
        self.most = 0.0;
        let card = Rect::new(main.x, main.y, main.w, 134.0);
        c.fill(card, 14.0, theme::card());
        let (x, y) = card.centre();
        let half = look::has_half_days();
        let apart = 104.0;
        let first = x - if half { apart } else { apart / 2.0 };
        for part in 0..self.parts() {
            let (value, ..) = self.part(part);
            let value = if part == 2 { ["AM", "PM"][value as usize].to_string() } else if part == 0 && half { value.to_string() } else { format!("{value:02}") };
            self.draw_part(c, (first + part as f32 * apart, y), part, &value, "");
        }
        self.text.draw(c, ":", Style::ui(30.0, 600), (first + apart / 2.0, y - 2.0), Align::Centre, theme::muted());

        let top = card.bottom() + 12.0;
        let wide = main.w / 7.0;
        for day in 0..7 {
            let chip = Rect::new(main.x + day as f32 * wide, top, wide, 38.0).inset(2.0);
            let is_on = alarm.days >> day & 1 == 1;
            c.fill(chip, 11.0, if is_on { theme::accent() } else { theme::card() });
            self.hover(c, chip, 11.0, Hot::Day(day));
            self.text.draw(c, &look::day_name(day)[..3], Style::ui(12.5, 600), chip.centre(), Align::Centre, if is_on { theme::WHITE } else { theme::muted() });
        }
        let since = Alarm { is_on: true, since: clock::now(), again: None, ..alarm.clone() };
        let when = since.next().map(|next| format!("{}, rings {}", look::days(&since, since.since), look::until(next - since.since))).unwrap_or_default();
        self.text.draw_fit(c, &when, SMALL, (main.x + 4.0, top + 55.0), main.w - 8.0, theme::muted());

        let mut y = top + 74.0;
        self.draw_field(c, Rect::new(main.x, y, main.w, 42.0), "Name");
        y += 50.0;
        for (hot, name, value) in [(Hot::Tune, "Sound", tune::NAMES[alarm.tune % tune::NAMES.len()].to_string()), (Hot::Snooze, "Snooze", snooze_name(alarm.snooze))] {
            let row = Rect::new(main.x, y, main.w, 42.0);
            c.fill(row, 11.0, theme::card());
            self.hover(c, row, 11.0, hot);
            let middle = row.centre().1;
            self.text.draw(c, name, NAME, (row.x + 14.0, middle), Align::Left, theme::ink());
            self.text.draw(c, "\u{E70D}", Style::icon(9.0), (row.right() - 18.0, middle + 1.0), Align::Centre, theme::muted());
            let wide = self.text.draw(c, &value, Style::ui(13.5, 450), (row.right() - 34.0, middle), Align::Right, theme::muted());
            if hot == Hot::Tune {
                self.icon(c, Rect::around(row.right() - 56.0 - wide, middle, 30.0, 30.0), "\u{E768}", 12.0, Hot::Hear, theme::accent());
            }
            y += 50.0;
        }
        y += 6.0;
        self.pill(c, Rect::new(main.right() - 100.0, y, 100.0, 38.0), "Save", true, Hot::Save);
        self.pill(c, Rect::new(main.right() - 208.0, y, 100.0, 38.0), "Cancel", false, Hot::Cancel);
        if is_old {
            self.icon(c, Rect::new(main.x, y, 38.0, 38.0), "\u{E74D}", 15.0, Hot::Delete, theme::danger());
        }
    }

    fn draw_timers(&mut self, c: &mut Canvas, main: Rect) {
        let card = Rect::new(main.x, main.y, main.w, 230.0);
        c.fill(card, 14.0, theme::card());
        let (x, y) = (card.centre().0, card.y + 67.0);
        for (part, label) in ["Hours", "Minutes", "Seconds"].into_iter().enumerate() {
            let value = format!("{:02}", self.length[part]);
            self.draw_part(c, (x + (part as f32 - 1.0) * 104.0, y), part, &value, label);
        }
        let row = Rect::new(card.x + 12.0, card.y + 136.0, card.w - 24.0, 38.0);
        let start = Rect::new(row.right() - 88.0, row.y, 88.0, row.h);
        let field = Rect { w: row.w - 96.0, ..row };
        self.draw_field(c, field, "Name, if you like");
        self.pill(c, start, "Start", self.typed_length() > 0, Hot::Start);
        let wide = row.w / PRESETS.len() as f32;
        for (i, minutes) in PRESETS.into_iter().enumerate() {
            let chip = Rect::new(row.x + i as f32 * wide, card.y + 184.0, wide, 36.0).inset(2.0);
            c.fill(chip, 10.0, theme::page());
            self.hover(c, chip, 10.0, Hot::Preset(i));
            let name = if minutes == 60 { "1 h".into() } else { format!("{minutes} m") };
            self.text.draw(c, &name, Style::ui(12.0, 600), chip.centre(), Align::Centre, theme::ink());
        }
        let now = clock::now();
        self.draw_list(c, main, card.bottom() + 12.0, self.clock.timers.len(), 84.0, |this, c, card, i| {
            let timer = this.clock.timers[i].clone();
            let (rest, runs) = (timer.rest(now), timer.ends.is_some());
            c.fill(card, 14.0, theme::card());
            let (x, y) = (card.x + 44.0, card.centre().1);
            let part = (rest as f32 / timer.length.max(rest).max(1) as f32).clamp(0.0, 1.0);
            c.ring(x, y, 27.0, 5.0, 1.0, theme::shade(24));
            c.ring(x, y, 27.0, 5.0, part, theme::accent());
            this.icon(c, Rect::around(x, y, 40.0, 40.0), if runs { "\u{E769}" } else { "\u{E768}" }, 15.0, Hot::Toggle(i), theme::ink());
            let words = look::rest(rest);
            let style = Style::ui(28.0, 600);
            let wide = this.text.width("0", style) * words.len() as f32;
            this.draw_digits(c, &words, style, (card.x + 84.0 + wide / 2.0 - 4.0, y - 10.0), if runs { theme::ink() } else { theme::muted() });
            let length = look::length(timer.length);
            let about = if timer.name.is_empty() { length } else { format!("{}  \u{B7}  {length}", timer.name) };
            this.text.draw_fit(c, &about, SMALL, (card.x + 85.0, y + 18.0), card.w - 210.0, theme::muted());
            let mut right = card.right() - 28.0;
            for (hot, glyph) in [(Hot::Drop(i), "\u{E74D}"), (Hot::Reset(i), "\u{E72C}")] {
                this.icon(c, Rect::around(right, y, 32.0, 32.0), glyph, 13.5, hot, theme::muted());
                right -= 34.0;
            }
            let more = Rect::around(right - 4.0, y, 40.0, 32.0);
            this.hover(c, more, 9.0, Hot::More(i));
            this.text.draw(c, "+1 m", Style::ui(12.0, 600), more.centre(), Align::Centre, theme::muted());
        });
    }

    fn draw_watch(&mut self, c: &mut Canvas, main: Rect) {
        let watch = self.clock.watch.clone();
        let (time, runs) = (watch.shows(clock::now()), watch.since.is_some());
        let laps = self.laps();
        // Without laps it stands in the middle, and makes room for them with the first one.
        let top = if laps.is_empty() { main.y + (main.h * 0.34).max(60.0) } else { main.y + 60.0 };
        let shown = look::run(time);
        let size = if shown.len() > 8 { 50.0 } else { 62.0 };
        self.draw_digits(c, &shown, Style::ui(size, 600), (main.centre().0, top), theme::ink());
        let y = top + 56.0;
        let middle = main.centre().0;
        let name = if runs { "Stop" } else if time > 0 { "Go on" } else { "Start" };
        if time == 0 {
            self.pill(c, Rect::new(middle - 65.0, y, 130.0, 42.0), name, true, Hot::Go);
        } else {
            self.pill(c, Rect::new(middle + 5.0, y, 120.0, 42.0), name, !runs, Hot::Go);
            let (hot, name) = if runs { (Hot::Lap, "Lap") } else { (Hot::Clear, "Reset") };
            self.pill(c, Rect::new(middle - 125.0, y, 120.0, 42.0), name, runs, hot);
        }
        if laps.is_empty() {
            self.most = 0.0;
            return;
        }
        let head = y + 66.0;
        let columns = [main.x + 16.0, main.centre().0 + 10.0, main.right() - 16.0];
        for (x, name, align) in [(columns[0], "Lap", Align::Left), (columns[1], "Time", Align::Centre), (columns[2], "Total", Align::Right)] {
            self.text.draw(c, name, Style::ui(11.5, 600), (x, head), align, theme::muted());
        }
        self.icon(c, Rect::around(main.x + 58.0, head, 26.0, 26.0), "\u{E8C8}", 12.0, Hot::Copy, theme::muted());
        // The one that runs is neither the best nor the worst yet.
        let done = laps[..laps.len() - 1].iter().map(|(lap, _)| *lap);
        let (best, worst) = (done.clone().min().unwrap_or(0), done.max().unwrap_or(0));
        let count = laps.len();
        self.draw_list(c, main, head + 18.0, count, 32.0, |this, c, row, i| {
            let at = count - 1 - i;
            let (lap, total) = laps[at];
            let is_told = at + 1 < count && best != worst;
            let ink = if is_told && lap == best { theme::accent() } else if is_told && lap == worst { theme::danger() } else { theme::ink() };
            c.fill(row, 9.0, theme::card());
            let y = row.centre().1;
            this.text.draw(c, &(at + 1).to_string(), Style::ui(13.0, 600), (columns[0], y), Align::Left, theme::muted());
            this.draw_digits(c, &look::run(lap), Style::ui(13.5, 600), (columns[1], y), ink);
            let wide = this.text.width("0", Style::ui(13.5, 450)) * 7.0;
            this.draw_digits(c, &look::run(total), Style::ui(13.5, 450), (columns[2] - wide / 2.0, y), theme::muted());
        });
    }

    fn draw_there(&mut self, c: &mut Canvas, card: Rect, at: usize, room: f32) {
        let (city, there) = self.there[at].clone();
        let (name, land) = city.split_once(", ").unwrap_or((&city, ""));
        let (left, y) = (card.x + 52.0, card.centre().1);
        let is_day = (6..19).contains(&there.hour);
        self.text.draw(c, if is_day { "\u{E706}" } else { "\u{E708}" }, Style::icon(17.0), (card.x + 28.0, y), Align::Centre, if is_day { theme::accent() } else { theme::muted() });
        let time = clock::time(there.hour, there.minute, look::has_half_days());
        let wide = self.text.draw(c, &time, Style::ui(24.0, 600), (card.right() - room, y), Align::Right, theme::ink());
        let rest = card.right() - room - wide - left - 12.0;
        self.text.draw_fit(c, name, Style::ui(14.5, 600), (left, y - 9.0), rest, theme::ink());
        let ahead = look::ahead(there.ahead);
        let about = [land, there.day_name(), &ahead].into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
        self.text.draw_fit(c, &about, SMALL, (left, y + 11.0), rest, theme::muted());
    }

    fn draw_world(&mut self, c: &mut Canvas, main: Rect) {
        let here = clock::local(clock::now());
        let card = Rect::new(main.x, main.y, main.w, 92.0);
        c.fill(card, 14.0, theme::tint(0.14));
        let time = clock::time(here.wHour, here.wMinute, look::has_half_days());
        self.text.draw(c, &time, Style::ui(38.0, 600), (card.x + 20.0, card.y + 38.0), Align::Left, theme::ink());
        let months = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        let date = format!("Here  \u{B7}  {}, {} {}", look::day_name((here.wDayOfWeek as usize + 6) % 7), here.wDay, months[(here.wMonth as usize).clamp(1, 12) - 1]);
        self.text.draw(c, &date, SMALL, (card.x + 21.0, card.y + 71.0), Align::Left, theme::muted());
        let rest = Rect { y: card.bottom() + 12.0, h: main.bottom() - card.bottom() - 12.0, ..main };
        let count = self.there.len();
        let words = match count {
            0 => String::new(),
            1 => "1 other place".into(),
            _ => format!("{count} other places"),
        };
        self.draw_top(c, rest, &words, "Add a place");
        if count == 0 {
            return self.draw_empty(c, rest, "\u{E774}", "What time is it elsewhere?", "Places are also shown under the calendar in the bar");
        }
        self.draw_list(c, main, rest.y + 46.0, count, 66.0, |this, c, card, i| {
            c.fill(card, 14.0, theme::card());
            this.draw_there(c, card, i, 50.0);
            this.icon(c, Rect::around(card.right() - 26.0, card.centre().1, 30.0, 30.0), "\u{E711}", 11.0, Hot::Leave(i), theme::faint());
        });
    }

    fn draw_search(&mut self, c: &mut Canvas, main: Rect) {
        let field = Rect::new(main.x, main.y, main.w - 96.0, 40.0);
        c.fill(field, 11.0, theme::card());
        c.stroke(field, 11.0, 1.5, theme::accent());
        self.can_press(field, Hot::Search);
        let y = field.centre().1;
        self.text.draw(c, "\u{E721}", Style::icon(13.0), (field.x + 20.0, y), Align::Centre, theme::muted());
        let inner = Rect { x: field.x + 38.0, w: field.w - 52.0, ..field };
        let Some(search) = &self.search else { return };
        if search.is_empty() {
            self.text.draw(c, "City or country", NAME, (inner.x, y - 0.5), Align::Left, theme::faint());
        }
        search.draw(c, &mut self.text, NAME, inner, theme::ink());
        self.pill(c, Rect::new(main.right() - 88.0, main.y + 1.0, 88.0, 38.0), "Cancel", false, Hot::Cancel);
        if self.there.is_empty() {
            let rest = Rect { y: main.y + 60.0, h: main.h - 60.0, ..main };
            return self.draw_empty(c, rest, "\u{E721}", "Not on the list", "Try a larger city in the same country");
        }
        self.draw_list(c, main, field.bottom() + 12.0, self.there.len(), 58.0, |this, c, card, i| {
            c.fill(card, 12.0, theme::card());
            this.hover(c, card, 12.0, Hot::Found(i));
            this.draw_there(c, card, i, 18.0);
        });
    }
}

/// How the window looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let now = clock::now();
    let page = PAGES.iter().find(|(_, name, _)| kind.starts_with(&name.to_lowercase())).map_or(Page::Alarms, |(page, ..)| *page);
    let mut view = View::new(Some(page));
    let alarm = |minute, days, is_on, name: &str| Alarm { minute, days, is_on, name: name.into(), tune: 1, snooze: 10, since: now, again: None };
    if !kind.ends_with("empty") {
        view.clock.alarms = vec![alarm(7 * 60 + 15, look::WEEKDAYS, true, "Wake up"), alarm(9 * 60 + 30, look::WEEKEND, false, ""), alarm(18 * 60, 0b1_0101, true, "Football"), alarm(22 * 60 + 5, 0, true, "")];
        view.clock.timers = vec![Timer { name: "Pizza".into(), ends: Some(now + 431_000), ..Timer::new(720_000) }, Timer { left: 5_025_000, ..Timer::new(2 * HOUR) }];
        view.clock.watch = clock::Stopwatch { since: Some(now - 5_070), before: 180_000, laps: vec![61_230, 118_900, 180_000] };
        view.clock.places = ["New York, USA", "Tokyo, Japan", "London, United Kingdom", "Sydney, Australia"].map(String::from).to_vec();
    }
    match kind {
        "alarms edit" => view.edit(Some(0)),
        "alarms new" => view.edit(None),
        "world search" => view.search = Some(Input::new("san", 0)),
        _ => {}
    }
    view.look_abroad();
    let mut canvas = Canvas::with_margin(w, h, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    fn type_all(view: &mut View, text: &str) {
        text.chars().for_each(|c| view.letter(c));
    }

    #[test]
    fn digits_go_from_part_to_part() {
        let mut view = View::new(Some(Page::Timers));
        view.typed = Some((0, String::new()));
        type_all(&mut view, "012530");
        assert_eq!((view.length, view.typed_length()), ([1, 25, 30], 5_130_000));
        // Seven tens of minutes there are not, so it is seven minutes.
        view.typed = Some((1, String::new()));
        type_all(&mut view, "75");
        assert_eq!(view.length, [1, 7, 5]);
    }

    #[test]
    fn an_alarm_is_set_with_the_keys() {
        let mut view = View::new(Some(Page::Alarms));
        view.edit(None);
        if !look::has_half_days() {
            type_all(&mut view, "0645");
            view.edit.as_mut().unwrap().alarm.days = 1;
            view.is_naming = true;
            view.typed = None;
            type_all(&mut view, "Up");
            view.save();
            let alarm = &view.clock.alarms[0];
            assert_eq!((alarm.minute, alarm.days, alarm.name.as_str(), alarm.is_on), (405, 1, "Up", true));
        }
    }

    #[test]
    fn steps_go_around() {
        let mut view = View::new(Some(Page::Timers));
        view.step(1, -6);
        assert_eq!(view.length, [0, 59, 0]);
        view.step(0, -1);
        assert_eq!(view.length[0], 99);
    }

    #[test]
    fn laps_add_up() {
        let mut view = View::new(Some(Page::Stopwatch));
        view.clock.watch = clock::Stopwatch { since: None, before: 900, laps: vec![300, 500] };
        assert_eq!(view.laps(), [(300, 300), (200, 500), (400, 900)]);
        view.clock.watch.laps.clear();
        assert!(view.laps().is_empty());
    }
}
