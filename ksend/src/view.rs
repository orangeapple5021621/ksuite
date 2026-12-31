//! The window: the code to scan, what is ready, and what went out and came in.

use crate::network;
use crate::page;
use crate::qr::Code;
use crate::serve::{News, Server};
use kit::window::{key_down, Pointer};
use kit::{rgb, theme, wall, Align, Button, Canvas, Color, Event, Hit, Rect, Spring, Style, Text, Win};
use std::collections::{HashMap, VecDeque};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

pub const SIZE: (i32, i32) = (440, 640);
/// The server has something to tell.
const NEWS: u32 = WM_APP + 5;
/// Nobody uses it for this long: it closes.
const PATIENCE: u32 = 60 * 60 * 1000;
const EXPIRED: usize = 1;
/// The name on the button for the address comes back.
const COPIED: usize = 2;
const HEADER: f32 = 48.0;
const EDGE: f32 = 20.0;
const LINE: f32 = 34.0;
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(14.0, 600);
const HEAD: Style = Style::ui(17.0, 650);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Copy,
    /// The PC is in more than one network.
    Other,
    Wall,
    /// Shows what came in.
    Folder,
}

/// One line about what happens.
#[derive(Clone, PartialEq, Debug)]
struct Line {
    glyph: &'static str,
    words: String,
    /// How far it is, while it moves.
    part: Option<f32>,
    is_bad: bool,
}

pub struct View {
    files: Vec<PathBuf>,
    addresses: Vec<Ipv4Addr>,
    server: Option<Server>,
    link: String,
    code: Option<Code>,
    news: Arc<Mutex<VecDeque<News>>>,
    lines: Vec<Line>,
    came: Option<PathBuf>,
    has_looked: bool,
    is_walled: bool,
    is_copied: bool,
    problem: Option<String>,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new(files: Vec<PathBuf>) -> Self {
        let mut view = Self {
            files: Vec::new(),
            addresses: Vec::new(),
            server: None,
            link: String::new(),
            code: None,
            news: Arc::default(),
            lines: Vec::new(),
            came: None,
            has_looked: false,
            is_walled: false,
            is_copied: false,
            problem: None,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        };
        view.add(files);
        view
    }

    fn add(&mut self, files: Vec<PathBuf>) {
        let (files, folders): (Vec<_>, Vec<_>) = files.into_iter().filter(|file| !self.files.contains(file)).partition(|file| file.is_file());
        self.files.extend(files);
        if !folders.is_empty() {
            self.say("\u{E783}", "A folder has to be packed before it can be sent".into(), None, true);
        }
        self.server.iter().for_each(|server| server.offer(&self.files));
    }

    fn begin(&mut self, win: Win) {
        self.addresses = network::own();
        self.is_walled = !wall::is_open();
        self.listen(win);
        win.timer(EXPIRED, PATIENCE, 1000);
    }

    /// Opens the door at the first of the addresses.
    fn listen(&mut self, win: Win) {
        self.server = None;
        let (Some(own), Some(folder)) = (self.addresses.first(), kit::gift::downloads()) else {
            self.problem = Some("This PC is in no network right now. Connect it to the Wi\u{2011}Fi that the phone is in.".into());
            return;
        };
        let (news, window) = (self.news.clone(), win.hwnd.0 as isize);
        let tell = move |one| {
            news.lock().unwrap().push_back(one);
            Win { hwnd: HWND(window as *mut _) }.post(NEWS, 0, 0);
        };
        match Server::open(*own, folder, tell) {
            Ok(server) => {
                server.offer(&self.files);
                self.set_link(server.link());
                (self.server, self.problem) = (Some(server), None);
            }
            Err(problem) => self.problem = Some(format!("Nobody can be let in: {problem}")),
        }
    }

    fn set_link(&mut self, link: String) {
        (self.code, self.link, self.is_copied) = (Code::of(&link), link, false);
    }

    fn say(&mut self, glyph: &'static str, words: String, part: Option<f32>, is_bad: bool) {
        // A line that moves is always the last word about its file.
        self.lines.retain(|line| line.part.is_none());
        self.lines.insert(0, Line { glyph, words, part, is_bad });
        self.lines.truncate(6);
    }

    fn hear(&mut self, win: Win) {
        let news = std::mem::take(&mut *self.news.lock().unwrap());
        if !news.is_empty() {
            win.timer(EXPIRED, PATIENCE, 1000);
        }
        for one in news {
            match one {
                News::Looks(_) if self.has_looked => {}
                News::Looks(who) => {
                    self.has_looked = true;
                    self.say("\u{E8EA}", format!("{who} opened the page"), None, false);
                }
                News::Goes(name, part) => self.say("\u{E898}", format!("Sending {name}"), Some(part), false),
                News::Went(name, _) => self.say("\u{E73E}", format!("{name} was sent"), None, false),
                News::Comes(name, part) => self.say("\u{E896}", format!("Receiving {name}"), Some(part), false),
                News::Came(path, _) => {
                    self.say("\u{E896}", format!("{} is in Downloads", page::name(&path)), None, false);
                    self.came = Some(path);
                }
                News::Broke(words) => self.say("\u{E783}", words, None, true),
            }
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Copy => {
                kit::input::copy(&self.link);
                self.is_copied = true;
                win.timer(COPIED, 2500, 100);
            }
            Hot::Other => {
                self.addresses.rotate_left(1);
                self.listen(win);
            }
            Hot::Wall => self.is_walled = !(kit::window::modal(wall::open) && wall::is_open()),
            Hot::Folder => if let (Some(files), Some(came)) = (kit::sibling("kfiles.exe"), &self.came) {
                let _ = std::process::Command::new(files).arg("--select").arg(came).spawn();
            },
        }
    }
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_ESCAPE => win.ask_to_close(),
                VK_W if key_down(VK_CONTROL) => win.ask_to_close(),
                VK_C if key_down(VK_CONTROL) && self.server.is_some() => self.press(win, Hot::Copy),
                _ => return,
            },
            Event::Dropped(files) => self.add(kit::menu::dropped(files)),
            // Windows asks about its firewall too, and the answer may have changed.
            Event::Active(true) => self.is_walled = self.server.is_some() && !wall::is_open(),
            Event::Timer(COPIED) => {
                win.stop_timer(COPIED);
                self.is_copied = false;
            }
            Event::Timer(EXPIRED) => win.ask_to_close(),
            Event::User(NEWS, ..) => self.hear(win),
            Event::User(crate::START, ..) => self.begin(win),
            Event::Close => {
                self.server = None;
                return kit::window::quit();
            }
            _ => return,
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
        Pointer::Arrow
    }
}

/// How it looks.
impl View {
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
        self.text.draw(c, "Quick Send", Style::ui(15.0, 600), (EDGE, HEADER / 2.0), Align::Left, theme::ink());
        let close = Rect::around(w - 26.0, HEADER / 2.0, 32.0, 32.0);
        self.hover(c, close, 9.0, Hot::Close);
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());
        let area = Rect::new(EDGE, HEADER, w - 2.0 * EDGE, h - HEADER - EDGE);
        let y = self.draw_code(c, area);
        self.draw_lines(c, Rect { y, h: area.bottom() - y, ..area });
        moving
    }

    fn draw_code(&mut self, c: &mut Canvas, area: Rect) -> f32 {
        const PAPER: f32 = 246.0;
        let middle = area.centre().0;
        if let Some(problem) = self.problem.clone() {
            self.text.draw(c, "\u{E774}", Style::icon(40.0), (middle, area.y + 90.0), Align::Centre, theme::muted());
            return self.centred(c, (middle, area.y + 136.0), area.w - 40.0, &problem, Style::ui(14.0, 500), theme::ink()) + 20.0;
        }
        let title = match self.files.len() {
            0 => "Get something from a phone".into(),
            1 => page::name(&self.files[0]),
            many => format!("{many} files"),
        };
        let title = self.text.fit(&title, HEAD, area.w - 20.0);
        self.text.draw(c, &title, HEAD, (middle, area.y + 14.0), Align::Centre, theme::ink());
        let size: u64 = self.files.iter().filter_map(|file| Some(std::fs::metadata(file).ok()?.len())).sum();
        let note = if self.files.is_empty() { "Drop files here to send some, too".into() } else { format!("{}. The phone can send something back, too", kit::amount(size)) };
        self.text.draw(c, &note, SMALL, (middle, area.y + 36.0), Align::Centre, theme::muted());
        let paper = Rect::new(middle - PAPER / 2.0, area.y + 54.0, PAPER, PAPER);
        // White in the dark as well, as many phones cannot read it otherwise.
        c.fill(paper, 20.0, theme::WHITE);
        if let Some(code) = &self.code {
            draw_dots(c, code, paper);
        }
        let mut y = paper.bottom() + 12.0;
        self.text.draw(c, "Scan it with the camera of the phone", STRONG, (middle, y + 8.0), Align::Centre, theme::ink());
        y = self.centred(c, (middle, y + 20.0), area.w - 20.0, "Both have to be in the same network. Nothing is encrypted there.", SMALL, theme::muted()) + 8.0;
        let (copy, other) = (if self.is_copied { "Copied. Open it in a browser there." } else { "Copy the address for another PC" }, "Other network");
        let wide = if self.addresses.len() > 1 { self.text.width(other, STRONG) + 28.0 } else { 0.0 };
        self.button(c, Rect::new(area.x, y, area.w - wide - if wide > 0.0 { 8.0 } else { 0.0 }, 40.0), copy, Hot::Copy, false);
        if wide > 0.0 {
            self.button(c, Rect::new(area.right() - wide, y, wide, 40.0), other, Hot::Other, false);
        }
        y + 52.0
    }

    fn draw_lines(&mut self, c: &mut Canvas, area: Rect) {
        let mut y = area.y;
        if self.is_walled {
            let card = Rect::new(area.x, y, area.w, 88.0);
            c.fill(card, 16.0, theme::card());
            self.text.draw(c, "Windows' firewall still keeps the phone away.", SMALL, (card.x + 16.0, card.y + 20.0), Align::Left, theme::ink());
            self.button(c, Rect::new(card.x + 14.0, card.y + 38.0, card.w - 28.0, 38.0), "Let it reach Quick Send", Hot::Wall, true);
            y += card.h + 10.0;
        }
        let button = if self.came.is_some() { 48.0 } else { 0.0 };
        let room = ((area.bottom() - button - y) / LINE).max(0.0) as usize;
        let lines: Vec<Line> = self.lines.iter().take(room).cloned().collect();
        for line in lines {
            let (middle, ink) = (y + LINE / 2.0, if line.is_bad { theme::danger() } else { theme::accent() });
            self.text.draw(c, line.glyph, Style::icon(14.0), (area.x + 12.0, middle), Align::Centre, ink);
            self.text.draw_fit(c, &line.words, Style::ui(13.0, 450), (area.x + 30.0, middle), area.w - 30.0 - if line.part.is_some() { 100.0 } else { 0.0 }, theme::ink());
            if let Some(part) = line.part {
                let track = Rect::new(area.right() - 90.0, middle - 2.5, 90.0, 5.0);
                c.fill(track, 2.5, theme::shade(26));
                c.fill(Rect { w: (track.w * part.clamp(0.0, 1.0)).max(5.0), ..track }, 2.5, theme::accent());
            }
            y += LINE;
        }
        if self.lines.is_empty() && !self.is_walled && self.problem.is_none() {
            self.text.draw(c, "It ends when this window is closed.", SMALL, (area.centre().0, y + 14.0), Align::Centre, theme::muted());
        }
        if self.came.is_some() {
            self.button(c, Rect::new(area.x, area.bottom() - 40.0, area.w, 40.0), "Show what came", Hot::Folder, false);
        }
    }

    fn button(&mut self, c: &mut Canvas, area: Rect, label: &str, hot: Hot, is_main: bool) {
        c.fill(area, 14.0, if is_main { theme::accent() } else { theme::shade(24) });
        self.hover(c, area, 14.0, hot);
        self.text.draw(c, label, STRONG, area.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }

    /// Writes several lines. Returns where they end.
    fn centred(&mut self, c: &mut Canvas, (x, mut y): (f32, f32), wide: f32, words: &str, style: Style, ink: Color) -> f32 {
        for line in self.text.in_lines(words, style, wide, 6) {
            self.text.draw(c, &line, style, (x, y + 9.0), Align::Centre, ink);
            y += 18.0;
        }
        y
    }
}

/// The dots of a code with the edge around them that readers need.
fn draw_dots(c: &mut Canvas, code: &Code, paper: Rect) {
    const EDGE: f32 = 3.0;
    // Whole pixels, so that no light lines run through it.
    let scale = c.scale;
    let dot = (paper.w * scale / (code.side as f32 + EDGE * 2.0)).floor() / scale;
    let (left, top) = (paper.centre().0 - dot * code.side as f32 / 2.0, paper.centre().1 - dot * code.side as f32 / 2.0);
    let (left, top) = ((left * scale).round() / scale, (top * scale).round() / scale);
    for y in 0..code.side {
        let mut x = 0;
        while x < code.side {
            let long = (x..code.side).take_while(|x| code.is_dark(*x, y)).count();
            if long > 0 {
                c.fill(Rect::new(left + x as f32 * dot, top + y as f32 * dot, long as f32 * dot, dot), 0.0, rgb(0x101012));
            }
            x += long.max(1);
        }
    }
}

/// How it looks, for checks.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new(Vec::new());
    view.set_link("http://192.0.2.17:51234/aB3_-xYzaB3_-xYz/".into());
    view.addresses = vec![Ipv4Addr::new(192, 0, 2, 17)];
    if kind != "empty" {
        view.files = vec![Path::new(r"C:\Windows\explorer.exe").into(), Path::new(r"C:\Windows\notepad.exe").into()];
    }
    match kind {
        "walled" => (view.is_walled, view.addresses) = (true, vec![Ipv4Addr::LOCALHOST; 2]),
        "offline" => view.problem = Some("This PC is in no network right now. Connect it to the Wi\u{2011}Fi that the phone is in.".into()),
        "busy" => {
            view.say("\u{E8EA}", "192.0.2.44 opened the page".into(), None, false);
            view.say("\u{E73E}", "Holiday in the mountains with everybody who came along.jpg was sent".into(), None, false);
            view.say("\u{E896}", "Receiving Film of the evening.mp4".into(), Some(0.4), false);
            view.came = Some(PathBuf::new());
        }
        _ => {}
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_moves_has_one_line() {
        let mut view = View::new(Vec::new());
        view.say("", "one".into(), Some(0.1), false);
        view.say("", "one".into(), Some(0.2), false);
        view.say("", "one was sent".into(), None, false);
        assert_eq!(view.lines.iter().map(|line| line.words.as_str()).collect::<Vec<_>>(), ["one was sent"]);
    }

    #[test]
    fn folders_are_not_offered() {
        let view = View::new(vec![std::env::temp_dir(), std::env::current_exe().unwrap(), std::env::current_exe().unwrap()]);
        assert!(view.lines[0].is_bad && !view.files.iter().any(|file| file.is_dir()));
    }

    #[test]
    fn every_look_can_be_drawn() {
        ["empty", "ready", "walled", "offline", "busy"].iter().for_each(|kind| _ = picture(kind, SIZE.0, SIZE.1, 1.0));
    }
}
