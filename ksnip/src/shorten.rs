//! The window in which a film is played, cut shorter and turned into a GIF.

use crate::clip::{self, with_films, Clip};
use crate::grab::Shot;
use crate::player::{Bell, Player, ENDED, FAILED, SHOWN};
use crate::press::SECOND;
use crate::save;
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const HEADER: f32 = 48.0;
const FOOTER: f32 = 96.0;
const STRIP: f32 = 52.0;
const GRIP: f32 = 12.0;
const PLAYED: usize = 1;
const HUSH: usize = 2;
const THUMB: u32 = WM_APP + 61;
const TOLD: u32 = WM_APP + 62;
const MADE: u32 = WM_APP + 63;
const THUMBS: usize = 14;
/// Shorter than this is no film.
const LEAST: i64 = SECOND / 5;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Play,
    Begin,
    End,
    Strip,
    Gif,
    Save,
    Copy,
    Folder,
    Minimise,
    Maximise,
    Close,
}

/// A file that is being written.
struct Making {
    out: PathBuf,
    goes: Arc<AtomicBool>,
    done: f32,
    result: Receiver<bool>,
}

pub struct Shorten {
    path: PathBuf,
    long: i64,
    size: (i32, i32),
    player: Option<Player>,
    /// The picture now, in the size it has in the window.
    now: Option<Shot>,
    room: (i32, i32),
    thumbs: Vec<Shot>,
    thumbs_come: Option<Receiver<Shot>>,
    begin: i64,
    end: i64,
    at: i64,
    /// Since when it plays, and from where.
    plays: Option<(Instant, i64)>,
    held: Option<Hot>,
    over: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    strip: Rect,
    text: Text,
    lit: Spring,
    said: String,
    making: Option<Making>,
    copies: bool,
    maximised: bool,
}

impl Shorten {
    pub fn open(path: PathBuf, copies: bool) -> Result<Win> {
        let (long, size) = with_films(|| Clip::open(&path).map(|clip| (clip.long, clip.size())))?;
        let (area, scale) = kit::window::screen_at(kit::window::pointer(), true);
        let (w, h) = (size.0 as f32 / scale + 48.0, size.1 as f32 / scale + HEADER + FOOTER + 40.0);
        let fits = ((area.w * 0.8) / w).min((area.h * 0.84) / h).min(1.0);
        let (w, h) = ((w * fits).max(640.0) as i32, (h * fits).max(440.0) as i32);
        let win = Win::framed("Snipping Tool", w, h, Box::new(Self::new(path.clone(), long, size, copies)))?;
        win.lively(kit::act::HOME);
        win.show(SW_SHOWNORMAL);
        win.focus();
        Ok(win)
    }

    fn new(path: PathBuf, long: i64, size: (i32, i32), copies: bool) -> Self {
        Self {
            path,
            long,
            size,
            player: None,
            now: None,
            room: (0, 0),
            thumbs: Vec::new(),
            thumbs_come: None,
            begin: 0,
            end: long,
            at: 0,
            plays: None,
            held: None,
            over: None,
            hot: Vec::new(),
            strip: Rect::default(),
            text: Text::new(),
            lit: Spring::default(),
            said: String::new(),
            making: None,
            copies,
            maximised: false,
        }
    }

    fn start(&mut self, win: Win) {
        let bell = Bell::of(win);
        self.player = Some(Player::start(&self.path, bell));
        self.player.iter_mut().for_each(|player| player.look(0));
        let (send, come) = channel();
        let (path, long) = (self.path.clone(), self.long);
        std::thread::spawn(move || {
            let _ = with_films(|| {
                let clip = Clip::open(&path)?;
                for i in 0..THUMBS {
                    clip.go(long * i as i64 / THUMBS as i64)?;
                    let Some((_, shot)) = clip.next()? else { break };
                    let high = 104.min(shot.h);
                    let wide = (shot.w * high / shot.h).max(1);
                    if send.send(Shot { w: wide, h: high, px: crate::card::smaller(&shot, wide, high, 0.0) }).is_err() {
                        break;
                    }
                    bell.ring(THUMB, 0);
                }
                Ok(())
            });
        });
        self.thumbs_come = Some(come);
    }

    fn is_cut(&self) -> bool {
        self.begin > 0 || self.end < self.long
    }

    fn now_at(&self) -> i64 {
        self.plays.map_or(self.at, |(since, from)| (from + since.elapsed().as_nanos() as i64 / 100).min(self.end))
    }

    fn play(&mut self, win: Win) {
        if self.plays.is_some() {
            return self.pause(win);
        }
        if self.at < self.begin || self.at >= self.end - SECOND / 20 {
            self.at = self.begin;
        }
        self.player.iter_mut().for_each(|player| player.play(self.at, self.end));
        self.plays = Some((Instant::now(), self.at));
        win.timer(PLAYED, 33, 5);
    }

    fn pause(&mut self, win: Win) {
        self.at = self.now_at();
        self.plays = None;
        win.stop_timer(PLAYED);
        self.player.iter_mut().for_each(Player::stop);
    }

    fn go(&mut self, win: Win, to: i64) {
        if self.plays.is_some() {
            self.pause(win);
        }
        self.at = to.clamp(0, self.long);
        // The very last moment lies behind the last picture.
        let seen = self.at.min(self.long - SECOND / 100).max(0);
        self.player.iter_mut().for_each(|player| player.look(seen));
    }

    fn time_at(&self, x: f32) -> i64 {
        (((x - self.strip.x) / self.strip.w.max(1.0)).clamp(0.0, 1.0) as f64 * self.long as f64) as i64
    }

    fn place(&self, at: i64) -> f32 {
        self.strip.x + self.strip.w * (at as f64 / self.long.max(1) as f64) as f32
    }

    fn pull(&mut self, win: Win, x: f32) {
        match self.held {
            Some(Hot::Begin) => {
                self.begin = self.time_at(x + GRIP / 2.0).min(self.end - LEAST).max(0);
                self.go(win, self.begin);
            }
            Some(Hot::End) => {
                self.end = self.time_at(x - GRIP / 2.0).max(self.begin + LEAST).min(self.long);
                self.go(win, self.end);
            }
            Some(Hot::Strip) => {
                let to = self.time_at(x).clamp(self.begin, self.end);
                self.go(win, to);
            }
            _ => {}
        }
    }

    fn say(&mut self, win: Win, words: impl Into<String>) {
        self.said = words.into();
        win.timer(HUSH, 4000, 200);
    }

    /// Writes the chosen part next to the film, on another thread.
    fn make(&mut self, win: Win, is_gif: bool) {
        if self.making.is_some() || !is_gif && !self.is_cut() {
            return self.say(win, if self.making.is_some() { "One moment" } else { "Pull the ends of the strip to cut it" });
        }
        self.pause(win);
        let out = free_name(&self.path, if is_gif { "gif" } else { "mp4" });
        let (goes, (send, result)) = (Arc::new(AtomicBool::new(true)), channel());
        let (path, begin, end, bell) = (self.path.clone(), self.begin, self.end, Bell::of(win));
        self.making = Some(Making { out: out.clone(), goes: goes.clone(), done: 0.0, result });
        std::thread::spawn(move || {
            let mut told = 0;
            let tell = |done: f32| {
                let part = (done * 200.0) as usize;
                if part != told {
                    told = part;
                    bell.ring(TOLD, part);
                }
                goes.load(Relaxed)
            };
            let made = with_films(|| if is_gif { clip::gif(&path, begin, end, &out, tell) } else { clip::cut(&path, begin, end, &out, tell) }).is_ok();
            if !made {
                let _ = std::fs::remove_file(&out);
            }
            let _ = send.send(made);
            bell.ring(MADE, 0);
        });
    }

    fn made(&mut self, win: Win) {
        let Some(making) = self.making.take() else { return };
        let name = making.out.file_name().unwrap_or_default().to_string_lossy().into_owned();
        match making.result.try_recv() {
            Ok(true) => {
                let is_there = self.copies && save::copy_file(&making.out);
                self.say(win, if is_there { format!("Saved and copied: {name}") } else { format!("Saved: {name}") });
            }
            _ if !making.goes.load(Relaxed) => self.say(win, "Stopped"),
            _ => self.say(win, "That did not work. Is there room on the drive?"),
        }
    }

    fn press(&mut self, win: Win, hot: Hot, x: f32) {
        match hot {
            Hot::Play => self.play(win),
            Hot::Begin | Hot::End | Hot::Strip => {
                self.held = Some(hot);
                win.capture(true);
                if hot == Hot::Strip {
                    self.pull(win, x);
                }
            }
            Hot::Gif => self.make(win, true),
            Hot::Save => self.make(win, false),
            Hot::Copy => {
                let done = save::copy_file(&self.path);
                self.say(win, if done { "Copied" } else { "Another program holds the clipboard" });
            }
            Hot::Folder => save::show(&self.path),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Close => self.close(win),
        }
    }

    fn close(&mut self, win: Win) {
        match &self.making {
            // The first press only stops the writing, so that no half file stays.
            Some(making) => making.goes.store(false, Relaxed),
            None => {
                self.pause(win);
                kit::window::quit();
            }
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let step = if key_down(VK_SHIFT) { SECOND } else { SECOND / 20 };
        match key {
            VK_ESCAPE => self.close(win),
            VK_SPACE => self.play(win),
            VK_LEFT => self.go(win, self.now_at() - step),
            VK_RIGHT => self.go(win, self.now_at() + step),
            VK_HOME => self.go(win, self.begin),
            VK_END => self.go(win, self.end),
            VK_I => self.begin = self.now_at().min(self.end - LEAST).max(0),
            VK_O => self.end = self.now_at().max(self.begin + LEAST).min(self.long),
            VK_S if key_down(VK_CONTROL) => self.make(win, false),
            VK_G if key_down(VK_CONTROL) => self.make(win, true),
            VK_C if key_down(VK_CONTROL) => self.press(win, Hot::Copy, 0.0),
            VK_W if key_down(VK_CONTROL) => self.close(win),
            _ => {}
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }
}

/// `Name short.mp4` next to the film, with a number if that is taken.
fn free_name(path: &Path, kind: &str) -> PathBuf {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = if kind == "gif" { name.into_owned() } else { format!("{name} short") };
    let named = |name: String| path.with_file_name(format!("{name}.{kind}"));
    let first = named(name.clone());
    if !first.exists() {
        return first;
    }
    (2..).map(|i| named(format!("{name} {i}"))).find(|path| !path.exists()).unwrap_or(first)
}

/// `1:05.3`
fn clock(at: i64, tenths: bool) -> String {
    let all = at.max(0) / (SECOND / 10);
    let (minutes, seconds) = (all / 600, all / 10 % 60);
    if tenths { format!("{minutes}:{seconds:02}.{}", all % 10) } else { format!("{minutes}:{seconds:02}") }
}

impl View for Shorten {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Shown(true) if self.player.is_none() => self.start(win),
            Event::Move(x, y) => {
                if self.held.is_some() {
                    self.pull(win, x);
                }
                self.over = self.held.or_else(|| self.at(x, y));
                self.lit.to = matches!(self.over, Some(Hot::Begin | Hot::End)) as u32 as f32;
            }
            Event::Leave => (self.over, self.lit.to) = (None, 0.0),
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.over = self.at(x, y);
                match self.over {
                    Some(hot) => self.press(win, hot, x),
                    None if y > HEADER && y < self.strip.y - 20.0 => self.play(win),
                    None => {}
                }
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                self.held = None;
                self.over = self.at(x, y);
            }
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Timer(HUSH) => {
                win.stop_timer(HUSH);
                self.said.clear();
            }
            Event::User(SHOWN, ..) => self.now = self.player.as_ref().and_then(Player::newest).or(self.now.take()),
            Event::User(THUMB, ..) => self.thumbs.extend(self.thumbs_come.iter().flat_map(|come| come.try_iter())),
            Event::User(ENDED, ..) if self.plays.is_some() => {
                self.pause(win);
                self.at = self.end;
            }
            Event::User(FAILED, ..) => self.say(win, "Windows cannot play this film"),
            Event::User(TOLD, part, _) => self.making.iter_mut().for_each(|making| making.done = part as f32 / 200.0),
            Event::User(MADE, ..) => self.made(win),
            Event::Close => self.close(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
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
        if matches!(self.over, Some(Hot::Begin | Hot::End)) { Pointer::Across } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (640, 400)
    }
}

impl Shorten {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        c.clear(theme::pick(rgb(0xECEDF0), theme::page()));
        self.hot.clear();
        let stage = Rect::new(20.0, HEADER + 16.0, w - 40.0, h - HEADER - FOOTER - 32.0);
        self.draw_film(c, stage);
        for (y, high) in [(0.0, HEADER), (h - FOOTER, FOOTER)] {
            c.fill(Rect::new(0.0, y, w, high), 0.0, theme::card());
        }
        c.fill(Rect::new(0.0, HEADER - 1.0, w, 1.0), 0.0, theme::line());
        c.fill(Rect::new(0.0, h - FOOTER, w, 1.0), 0.0, theme::line());
        self.draw_header(c, w);
        self.draw_strip(c, w, h);
        self.lit.step(dt, 0.16, 1.0)
    }

    fn draw_film(&mut self, c: &mut Canvas, stage: Rect) {
        let scale = c.scale;
        let by = (stage.w * scale / self.size.0 as f32).min(stage.h * scale / self.size.1 as f32).min(1.0);
        let room = ((self.size.0 as f32 * by) as i32, (self.size.1 as f32 * by) as i32);
        if room != self.room && room.0 > 0 && room.1 > 0 {
            self.room = room;
            self.player.iter().for_each(|player| player.room(room.0, room.1));
        }
        let (cx, cy) = stage.centre();
        let (x, y) = ((cx * scale - room.0 as f32 / 2.0).round(), (cy * scale - room.1 as f32 / 2.0).round());
        let area = Rect::new(x / scale, y / scale, room.0 as f32 / scale, room.1 as f32 / scale);
        c.shadow(Rect { y: area.y + 4.0, ..area }, 2.0, 16.0, theme::shadow(60));
        c.fill(area, 0.0, rgb(0x16171A));
        if let Some(now) = &self.now {
            // While the window is being resized the last picture is not yet in its new size.
            let (x, y) = (x as i32 + (room.0 - now.w) / 2, y as i32 + (room.1 - now.h) / 2);
            c.clipped(area, |c| c.pixels_over(&now.px, now.w, x, y, 1.0));
        }
    }

    fn draw_header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0 - 0.5;
        let wide = self.text.draw(c, "Snipping Tool", Style::ui(14.0, 600), (18.0, y - 0.5), Align::Left, theme::ink());
        let name = self.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (about, ink) = if self.said.is_empty() { (name, theme::muted()) } else { (self.said.clone(), theme::accent()) };
        self.text.draw_fit(c, &about, Style::ui(13.0, 400), (18.0 + wide + 12.0, y), w - wide - 260.0, ink);
        let mut x = w - 24.0;
        for (glyph, size, hot, gap) in [
            ("\u{E8BB}", 10.5, Hot::Close, 0.0),
            (if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, 0.0),
            ("\u{E921}", 10.5, Hot::Minimise, 14.0),
            ("\u{E8B7}", 15.0, Hot::Folder, 0.0),
            ("\u{E8C8}", 15.0, Hot::Copy, 0.0),
        ] {
            let area = Rect::around(x, y, 32.0, 32.0);
            if self.over == Some(hot) {
                c.fill(area, 9.0, theme::hover());
            }
            self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
            x -= 36.0 + gap;
        }
    }

    fn draw_strip(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let y = h - FOOTER + 14.0;
        let play = Rect::new(18.0, y + (STRIP - 40.0) / 2.0, 40.0, 40.0);
        c.fill(play, 20.0, theme::accent().towards(theme::WHITE, if self.over == Some(Hot::Play) { 0.12 } else { 0.0 }));
        self.text.draw(c, if self.plays.is_some() { "\u{E769}" } else { "\u{E768}" }, Style::icon(15.0), play.centre(), Align::Centre, theme::WHITE);
        self.hot.push((play, Hot::Play));

        let mut right = w - 18.0;
        let is_making = self.making.is_some();
        for (words, wide, hot, is_main) in [(if is_making { "Stop" } else { "Save" }, 72.0, if is_making { Hot::Close } else { Hot::Save }, true), ("GIF", 56.0, Hot::Gif, false)] {
            let area = Rect::new(right - wide, y + (STRIP - 36.0) / 2.0, wide, 36.0);
            let can = is_making == (hot == Hot::Close) && (hot != Hot::Save || self.is_cut());
            let (paint, ink) = match (is_main && can, self.over == Some(hot) && can) {
                (true, lit) => (theme::accent().towards(theme::WHITE, if lit { 0.12 } else { 0.0 }), theme::WHITE),
                (false, true) => (theme::press(), theme::ink()),
                _ => (theme::hover(), if can { theme::ink() } else { theme::faint() }),
            };
            c.fill(area, 10.0, paint);
            self.text.draw(c, words, Style::ui(13.0, 600), (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink);
            if can || hot == Hot::Save {
                self.hot.push((area, hot));
            }
            right -= wide + 8.0;
        }

        self.strip = Rect::new(play.right() + 14.0 + GRIP, y, right - play.right() - 28.0 - GRIP * 2.0, STRIP);
        let strip = self.strip;
        c.fill(strip, 0.0, theme::shade(30));
        self.draw_thumbs(c, strip);
        let (a, b, now) = (self.place(self.begin), self.place(self.end), self.place(self.now_at()));
        let veil = theme::card().fade(0.72);
        c.fill(Rect::new(strip.x, y, a - strip.x, STRIP), 0.0, veil);
        c.fill(Rect::new(b, y, strip.right() - b, STRIP), 0.0, veil);
        let edge = theme::accent();
        for y in [y - 3.0, y + STRIP] {
            c.fill(Rect::new(a - 1.0, y, b - a + 2.0, 3.0), 0.0, edge);
        }
        for (x, hot) in [(a - GRIP, Hot::Begin), (b, Hot::End)] {
            let grip = Rect::new(x, y - 3.0, GRIP, STRIP + 6.0);
            let lit = if self.over == Some(hot) { self.lit.x * 0.2 } else { 0.0 };
            c.fill(grip, 5.0, edge.towards(theme::WHITE, lit));
            c.fill(Rect::new(if hot == Hot::Begin { x + GRIP / 2.0 } else { x }, y - 3.0, GRIP / 2.0, STRIP + 6.0), 0.0, edge.towards(theme::WHITE, lit));
            c.fill(Rect::around(x + GRIP / 2.0, y + STRIP / 2.0, 2.0, 16.0), 1.0, theme::WHITE);
        }
        c.fill(Rect::new(now - 2.0, y - 6.0, 4.0, STRIP + 12.0), 2.0, rgba(0x000000, 90));
        c.fill(Rect::new(now - 1.0, y - 5.0, 2.0, STRIP + 10.0), 1.0, theme::WHITE);
        self.hot.push((strip, Hot::Strip));
        self.hot.push((Rect::new(a - GRIP - 4.0, y - 6.0, GRIP + 8.0, STRIP + 12.0), Hot::Begin));
        self.hot.push((Rect::new(b - 4.0, y - 6.0, GRIP + 8.0, STRIP + 12.0), Hot::End));

        let (small, low) = (Style::ui(12.0, 500), y + STRIP + 16.0);
        if let Some(making) = &self.making {
            c.fill(Rect::new(strip.x, low - 2.0, strip.w, 4.0), 2.0, theme::shade(30));
            c.fill(Rect::new(strip.x, low - 2.0, strip.w * making.done, 4.0), 2.0, theme::accent());
            return;
        }
        self.text.draw(c, &clock(self.now_at(), true), small, (strip.x - GRIP, low), Align::Left, theme::ink());
        let part = if self.is_cut() { format!("{} of {}", clock(self.end - self.begin, true), clock(self.long, true)) } else { clock(self.long, true) };
        self.text.draw(c, &part, small, (strip.right() + GRIP, low), Align::Right, theme::muted());
    }

    fn draw_thumbs(&mut self, c: &mut Canvas, strip: Rect) {
        let Some(first) = self.thumbs.first() else { return };
        let wide = (strip.h * first.w as f32 / first.h as f32).max(8.0);
        let count = (strip.w / wide).ceil() as usize;
        let thumbs = &self.thumbs;
        c.clipped(strip, |c| {
            for i in 0..count {
                let x = strip.x + i as f32 * wide;
                // Where none came yet, the last one stands in.
                let which = (((x + wide / 2.0 - strip.x) / strip.w * THUMBS as f32) as usize).min(thumbs.len() - 1);
                let shot = &thumbs[which];
                let by = c.scale;
                let (w, h) = ((wide * by).ceil() as i32, (strip.h * by).ceil() as i32);
                let px = if (w, h) == (shot.w, shot.h) { shot.px.clone() } else { crate::card::smaller(shot, w, h, 0.0) };
                c.pixels_over(&px, w, (x * by).round() as i32, (strip.y * by).round() as i32, 1.0);
            }
        });
    }
}

/// `--shot shorten`
pub fn picture(w: i32, h: i32) -> Canvas {
    let mut desk = Canvas::exact(1280, 720);
    crate::sample::desk(&mut desk);
    let shot = Shot { w: 1280, h: 720, px: desk.pixels().to_vec() };
    let mut view = Shorten::new(PathBuf::from("Recording 2026-12-29 07.45.12.mp4"), 34 * SECOND, (1280, 720), true);
    (view.begin, view.end, view.at) = (6 * SECOND, 25 * SECOND, 14 * SECOND);
    view.thumbs = vec![Shot { w: 185, h: 104, px: crate::card::smaller(&shot, 185, 104, 0.0) }; THUMBS];
    let mut canvas = Canvas::new(w, h);
    view.draw(&mut canvas, 1.0);
    let (w, h) = view.room;
    view.now = Some(Shot { w, h, px: crate::card::smaller(&shot, w, h, 0.0) });
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_easy_to_read() {
        assert_eq!((clock(65 * SECOND + SECOND / 3, true), clock(599 * SECOND, false)), ("1:05.3".into(), "9:59".into()));
        assert_eq!(clock(-5, true), "0:00.0");
    }

    #[test]
    fn nothing_is_written_over() {
        let folder = std::env::temp_dir().join(format!("ksnip names {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let film = folder.join("One.mp4");
        assert_eq!(free_name(&film, "mp4"), folder.join("One short.mp4"));
        std::fs::write(folder.join("One short.mp4"), "").unwrap();
        assert_eq!(free_name(&film, "mp4"), folder.join("One short 2.mp4"));
        assert_eq!(free_name(&film, "gif"), folder.join("One.gif"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn ends_are_pulled_but_never_past_each_other() {
        let mut view = Shorten::new("a.mp4".into(), 10 * SECOND, (640, 360), false);
        view.draw(&mut Canvas::exact(900, 600), 1.0);
        let middle = view.place(5 * SECOND);
        assert!((view.time_at(middle) - 5 * SECOND).abs() < SECOND / 50 && !view.is_cut());
        view.end = 5 * SECOND;
        view.draw(&mut Canvas::exact(900, 600), 1.0);
        assert!(view.is_cut() && view.at(view.place(view.end) + 4.0, view.strip.y + 20.0) == Some(Hot::End));
        assert_eq!(view.at(view.strip.x - 4.0, view.strip.y + 20.0), Some(Hot::Begin));
    }
}
