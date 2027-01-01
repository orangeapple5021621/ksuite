//! The window of the installer: an orange, a few words, one button, and the bar that the button turns into.
//! They float over whatever is on the screen; the window itself cannot be seen, and clicks go through it.

use crate::behind::{Look, Window};
use crate::bundle::Bundle;
use crate::{alone, install};
use kit::window::{may_animate, pointer, screen_at};
use kit::{rgb, theme, Align, Button, Canvas, Color, Event, Rect, Spring, Sprite, Style, Text, View, Win};
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::*;

const WIDE: f32 = 400.0;
const HIGH: f32 = 480.0;
const FRUIT: f32 = 136.0;
const FRUIT_Y: f32 = 142.0;
const NAME_Y: f32 = 252.0;
const WORDS_Y: f32 = 290.0;
const WORDS: Style = Style::ui(13.5, 500);
const BUTTON_Y: f32 = 398.0;
const LINK_Y: f32 = BUTTON_Y + 42.0;
const BAR_Y: f32 = 300.0;
/// Seconds that the window takes to go.
const LEAVING: f32 = 0.22;
/// When each part appears, in seconds after the window has opened.
const NAME_AT: f32 = 0.16;
const WORDS_AT: f32 = 0.36;
const BUTTON_AT: f32 = 0.52;
/// Pixels per second, every second.
const GRAVITY: f32 = 1800.0;
/// Something has come from the thread that does the work.
const NEWS: u32 = WM_APP + 1;
/// The place behind the window has been looked at.
const LOOKED: u32 = WM_APP + 2;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Install,
    Update,
    Remove,
}

#[derive(Clone, PartialEq, Debug)]
enum Page {
    Welcome,
    Busy,
    Done { complete: bool },
    Failed(String),
    /// Nothing can be done on this PC.
    Useless(&'static str),
}

#[derive(Clone, Copy, PartialEq)]
enum Hot {
    Button,
    Close,
}

#[derive(Default)]
struct News {
    part: f32,
    text: String,
    /// Whether everything could be done, or why nothing was.
    end: Option<Result<bool, String>>,
}

/// A line of text on its way in or out.
struct Line {
    text: String,
    style: Style,
    at: (f32, f32),
    align: Align,
    color: Color,
    seen: f32,
}

/// The orange jumps this high, since so many seconds.
#[derive(Clone, Copy)]
struct Hop {
    high: f32,
    time: f32,
}

struct Setup {
    way: Way,
    /// Kcord without the rest of the suite.
    is_alone: bool,
    /// Whether the apps that came with Windows are about to go.
    clears: bool,
    page: Page,
    /// What is said below the name, and what the page before said, line by line.
    words: Vec<String>,
    before: Vec<String>,
    /// What closes the window, where the button does something else.
    link: &'static str,
    /// What comes after the bar has filled up.
    next: Option<Page>,
    bundle: Option<Arc<Bundle>>,
    /// Only shows what installing looks like.
    pretends: bool,
    news: Arc<Mutex<News>>,
    /// The last two things that the news said.
    said: [String; 2],
    text: Text,
    fruit: Sprite,
    over: Option<Hot>,
    down: Option<Hot>,
    /// Where the window is held while it is moved, in real pixels.
    held: Option<(i32, i32)>,
    /// The user does not want animations.
    still: bool,
    /// Seconds since the window opened, the page began, something was said, and it was closed.
    time: f32,
    paged: f32,
    spoken: f32,
    leaving: Option<f32>,
    grow: Spring,
    /// From the button, 0, to the bar, 1.
    turn: Spring,
    part: Spring,
    glow: Spring,
    sink: Spring,
    /// How much wider and lower than it should be the orange is.
    squash: Spring,
    roll: Spring,
    hop: Option<Hop>,
    /// What was found out about the place that the window is at.
    found: Arc<Mutex<Option<Look>>>,
    looks: [Look; 2],
    /// From the first look to the second.
    shift: Spring,
    /// Seconds until it looks again at what is behind it.
    look_in: f32,
}

/// Shows the window until it is closed. Returns false if the suite was not installed or removed.
pub fn open(pretends: bool) -> bool {
    kit::window::init();
    if install::home_unmade().join("settings.txt").exists() {
        kit::settings::Settings::load();
    }
    let bundle = std::env::current_exe().ok().and_then(|own| Bundle::open(&own));
    let way = match &bundle {
        None if !pretends => Way::Remove,
        // Where Kcord was alone, the suite is new.
        _ if install::is_installed() && alone::is_installed() == alone::is_all() => Way::Update,
        _ => Way::Install,
    };
    let mut view = Setup::new(way, bundle.map(Arc::new), install::obstacle());
    (view.pretends, view.still) = (pretends, !may_animate());
    let news = view.news.clone();
    let Ok(win) = Win::overlay(view.name(), WS_EX_APPWINDOW, Box::new(view)) else { return false };
    unsafe {
        // Unlike other things that float, it is in Alt+Tab, and its button in the taskbar minimises it.
        let set = |which, off: u32, on: u32| SetWindowLongW(win.hwnd, which, (GetWindowLongW(win.hwnd, which) as u32 & !off | on) as i32);
        set(GWL_EXSTYLE, WS_EX_TOOLWINDOW.0, 0);
        set(GWL_STYLE, 0, (WS_SYSMENU | WS_MINIMIZEBOX).0);
    }
    let (area, scale) = screen_at(pointer(), true);
    let (x, y) = area.centre();
    win.lay(Rect::around(x, y, WIDE, HIGH), scale);
    win.show(SW_SHOW);
    win.focus();
    kit::window::run();
    let news = news.lock().unwrap_or_else(|broken| broken.into_inner());
    matches!(news.end, Some(Ok(_)))
}

/// Saves a picture of a page, for looking at it without opening a window. "done-dark,0.3" is the page "done"
/// on something dark, 0.3 seconds after it has begun. With "-files" it is on a list of files. "kcord done" is the one for Kcord alone.
pub fn shot(page: &str, out: &str) -> std::io::Result<()> {
    kit::window::init();
    let (page, after) = page.split_once(',').map_or((page, 4.0), |(page, after)| (page, after.parse().unwrap_or(4.0)));
    let (page, behind) = page.rsplit_once('-').filter(|(_, behind)| ["dark", "files"].contains(behind)).unwrap_or((page, ""));
    let (page, is_alone) = page.strip_prefix("kcord ").map_or((page, false), |page| (page, true));
    let way = match page {
        "remove" | "removed" | "removed-soon" => Way::Remove,
        "update" | "first-update" => Way::Update,
        _ => Way::Install,
    };
    let mut view = Setup::new(way, None, None);
    view.clears = page == "first-update";
    view.is_alone = is_alone;
    view.looks = [Look::over(rgb(if behind == "dark" { 0x26303E } else { 0xF5F5F7 }), (behind == "files") as u8 as f32, None); 2];
    let target = match page {
        "busy" => Page::Busy,
        "done" | "removed" => Page::Done { complete: true },
        "refused" | "removed-soon" => Page::Done { complete: false },
        "failed" => Page::Failed("There is not enough room on the disk.".into()),
        "useless" => Page::Useless("The processor of this PC is too old for K Suite."),
        _ => Page::Welcome,
    };
    let wait = |view: &mut Setup, seconds: f32| (0..(seconds * 120.0) as u32).for_each(|_| _ = view.step(1.0 / 120.0));
    if target != Page::Welcome {
        wait(&mut view, 3.0);
        view.go(Page::Busy);
        view.said[1] = "Connecting your files".into();
        view.part.to = 0.62;
        view.hear("Clearing out what nobody needs");
        if target != Page::Busy {
            view.part.to = if matches!(target, Page::Failed(_)) { 0.62 } else { 1.0 };
            wait(&mut view, 3.0);
            view.go(target);
        }
    }
    wait(&mut view, after);
    let mut canvas = Canvas::new(WIDE as i32, HIGH as i32);
    view.draw(&mut canvas);
    canvas.save(out)
}

/// Goes through the steps of an installation without doing any.
fn pretend(say: &dyn Fn(f32, &str)) {
    const STEPS: [(&str, u32); 5] = [("Unpacking", 45), ("Copying", 52), ("Connecting your files", 58), ("Clearing out what nobody needs", 88), ("Getting Start ready", 100)];
    let mut part = 0;
    for (text, end) in STEPS {
        while part < end {
            part += 1;
            say(part as f32 / 100.0, text);
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

/// From 0 to 1 without a jerk at either end.
fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// From 0 at `t` 0 to 1, a little too far and back.
fn rise(t: f32) -> f32 {
    let t = t.max(0.0);
    1.0 - (-8.0 * t).exp() * (9.0 * t).cos()
}

impl Setup {
    fn new(way: Way, bundle: Option<Arc<Bundle>>, obstacle: Option<&'static str>) -> Self {
        let size = (FRUIT * kit::scale::largest()) as usize;
        let solid = |pixel: &[u8]| {
            let part = |value: u8| (value as u32 * pixel[3] as u32 + 127) / 255;
            (pixel[3] as u32) << 24 | part(pixel[0]) << 16 | part(pixel[1]) << 8 | part(pixel[2])
        };
        let mut view = Self {
            way,
            is_alone: if way == Way::Remove { alone::is_installed() } else { alone::is_all() },
            clears: install::will_clear(),
            page: obstacle.filter(|_| way != Way::Remove).map_or(Page::Welcome, Page::Useless),
            words: Vec::new(),
            before: Vec::new(),
            link: "Not now",
            next: None,
            bundle,
            pretends: false,
            news: Arc::default(),
            said: Default::default(),
            text: Text::new(),
            fruit: Sprite::new(size, fruit::draw(size).chunks_exact(4).map(solid).collect()).with_shadow(),
            over: None,
            down: None,
            held: None,
            still: false,
            time: 0.0,
            paged: 0.0,
            spoken: 0.0,
            leaving: None,
            grow: Spring { x: 0.0, v: 0.0, to: 1.0 },
            turn: Spring::at(0.0),
            part: Spring::at(0.0),
            glow: Spring::at(0.0),
            sink: Spring::at(0.0),
            squash: Spring::at(0.0),
            roll: Spring::at(0.0),
            hop: None,
            found: Arc::default(),
            looks: [Look::over(theme::WHITE, 1.0, None); 2],
            shift: Spring::at(1.0),
            look_in: 0.0,
        };
        view.words = view.broken();
        view
    }

    /// The words in lines that are about equally long.
    fn broken(&mut self) -> Vec<String> {
        let words = self.words();
        let mut rows = |wide: f32| self.text.rows(&words, WORDS, wide);
        let (mut starts, mut wide) = (rows(330.0), 330.0);
        while wide > 120.0 {
            wide -= 6.0;
            let narrower = rows(wide);
            if narrower.len() > starts.len() {
                break;
            }
            starts = narrower;
        }
        let ends = starts.iter().skip(1).copied().chain([words.len() as u32]);
        starts.iter().zip(ends).map(|(start, end)| words[*start as usize..end as usize].trim_end().to_string()).collect()
    }

    fn begin(&mut self, win: Win) {
        *self.news.lock().unwrap() = News::default();
        self.go(Page::Busy);
        let (news, bundle, pretends, window) = (self.news.clone(), self.bundle.clone(), self.pretends, win.hwnd.0 as isize);
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let tell = |change: &dyn Fn(&mut News)| {
                change(&mut news.lock().unwrap());
                Win { hwnd: HWND(window as *mut _) }.post(NEWS, 0, 0);
            };
            let say = |part: f32, text: &str| tell(&|news| (news.part, news.text) = (part, text.into()));
            let end = match &bundle {
                _ if pretends => {
                    pretend(&say);
                    Ok(true)
                }
                Some(bundle) => install::install(bundle, &say),
                None => install::remove(&say),
            };
            let end = end.map_err(|problem| problem.to_string());
            tell(&|news| news.end = Some(end.clone()));
        });
    }

    fn go(&mut self, page: Page) {
        self.page = page;
        let words = self.broken();
        self.before = std::mem::replace(&mut self.words, words);
        (self.paged, self.look_in) = (0.0, 0.0);
        match self.page {
            Page::Busy => {
                self.part.jump(0.0);
                self.said = Default::default();
                self.jump(12.0);
            }
            Page::Failed(_) => self.link = "Close",
            Page::Done { .. } if self.celebrates() => {
                self.roll = Spring { x: 0.0, v: 0.0, to: TAU };
                self.jump(38.0);
            }
            _ => {}
        }
    }

    fn celebrates(&self) -> bool {
        matches!(self.page, Page::Done { .. }) && self.way != Way::Remove
    }

    fn jump(&mut self, high: f32) {
        self.hop = Some(Hop { high, time: 0.0 });
        self.squash.v = -1.6;
    }

    fn act(&mut self, win: Win, hot: Hot) {
        match (hot, &self.page) {
            _ if self.leaving.is_some() => {}
            (_, Page::Busy) => {}
            (Hot::Button, Page::Welcome | Page::Failed(_)) => self.begin(win),
            _ => self.leaving = Some(0.0),
        }
    }

    fn listen(&mut self) {
        if self.page != Page::Busy {
            return;
        }
        let (part, text, end) = {
            let news = self.news.lock().unwrap();
            (news.part, news.text.clone(), news.end.clone())
        };
        self.part.to = part;
        self.hear(&text);
        self.next = end.map(|end| end.map_or_else(Page::Failed, |complete| Page::Done { complete }));
        if matches!(self.next, Some(Page::Done { .. })) {
            self.part.to = 1.0;
        }
    }

    fn hear(&mut self, text: &str) {
        if text.is_empty() || text == self.said[1] {
            return;
        }
        self.said.swap(0, 1);
        self.said[1] = text.into();
        self.spoken = 0.0;
        if self.hop.is_none() {
            self.jump(7.0);
        }
    }

    fn button(&self) -> Rect {
        Rect::around(WIDE / 2.0, BUTTON_Y, 200.0, 42.0)
    }

    /// Where the button is on its way to being the bar.
    fn bar_y(&self) -> f32 {
        BUTTON_Y + (BAR_Y - BUTTON_Y) * self.turn.x
    }

    /// The words that close the window, where the button does something else.
    fn close(&self) -> Option<Rect> {
        matches!(self.page, Page::Welcome | Page::Failed(_)).then(|| Rect::around(WIDE / 2.0, LINK_Y, 84.0, 28.0))
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        match () {
            _ if self.page == Page::Busy || self.leaving.is_some() => None,
            _ if self.button().has(x, y) => Some(Hot::Button),
            _ if self.close().is_some_and(|area| area.has(x, y)) => Some(Hot::Close),
            _ => None,
        }
    }

    /// The window goes where the pointer takes it.
    fn drag(&self, win: Win) {
        if let Some((x, y)) = self.held {
            let at = pointer();
            let _ = unsafe { SetWindowPos(win.hwnd, None, at.x - x, at.y - y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
        }
    }

    fn name(&self) -> &'static str {
        if self.is_alone { alone::NAME } else { "K Suite" }
    }

    fn label(&self) -> &'static str {
        match (&self.page, self.way) {
            (Page::Done { .. }, _) => "Done",
            (Page::Failed(_), _) => "Try again",
            (Page::Useless(_), _) => "Close",
            (_, Way::Install) => "Install",
            (_, Way::Update) => "Update",
            (_, Way::Remove) => "Remove",
        }
    }

    /// What is said below the name.
    fn words(&self) -> String {
        match (&self.page, self.way) {
            (Page::Busy, _) => String::new(),
            (Page::Failed(problem), _) => problem.clone(),
            (Page::Useless(problem), _) => problem.to_string(),
            (Page::Done { .. }, Way::Remove) if self.is_alone => "Kcord is gone, with everything that it kept on this PC.".into(),
            (Page::Done { .. }, _) if self.is_alone => "Kcord is ready. You find it in the Start menu.".into(),
            (_, Way::Install) if self.is_alone => "A light program for Discord, with a look of its own. It brings along the engine that shows Discord. The rest of K Suite needs Windows 11.".into(),
            (_, Way::Update) if self.is_alone => "Brings Kcord up to date. You stay signed in.".into(),
            (_, Way::Remove) if self.is_alone => "Kcord goes, with your sign-in and everything else that it kept on this PC. Your account at Discord stays as it is.".into(),
            (Page::Done { complete: false }, Way::Remove) => "K Suite is gone. Some of Windows' own apps need a while to come back, or are in the Store. Your notes and your browser's data are still here.".into(),
            (Page::Done { .. }, Way::Remove) => "K Suite is gone, and Windows has its own programs back. Your notes and your browser's data are still here.".into(),
            (Page::Done { complete: true }, _) => "Everything is ready. Press the Windows key to open Start.".into(),
            (Page::Done { .. }, _) => "K Suite is ready. Some parts of Windows could not be changed; you can try that again in Settings.".into(),
            (_, Way::Install) => "Replaces the Start menu, taskbar, Files, Settings and more, adds a browser, removes Edge, Xbox and other extras, and turns off Windows' ads and reports.".into(),
            (_, Way::Update) if self.clears => "Brings everything up to date, and removes Edge, Xbox and other extras of Windows. Your settings, notes and tabs stay as they are.".into(),
            (_, Way::Update) => "Brings everything up to date. Your settings, notes and tabs stay as they are.".into(),
            (_, Way::Remove) if kguard::talk::is_there() => "Windows gets back everything that K Suite replaced or turned off. The guard goes too, and deletes the dangerous files that it has put away.".into(),
            (_, Way::Remove) => "Windows gets back everything that K Suite replaced or turned off. Other apps that it removed are in the Store.".into(),
        }
    }

    fn look_behind(&mut self, win: Win, c: &Canvas) {
        let (window, before) = (Window::new(win, c), self.looks[1]);
        if self.time == 0.0 {
            self.looks = [window.look(before).unwrap_or(before); 2];
            return;
        }
        let (found, handle) = (self.found.clone(), win.hwnd.0 as isize);
        std::thread::spawn(move || {
            if let Some(look) = window.look(before) {
                *found.lock().unwrap() = Some(look);
                Win { hwnd: HWND(handle as *mut _) }.post(LOOKED, 0, 0);
            }
        });
    }

    fn take_look(&mut self) {
        if let Some(look) = self.found.lock().unwrap().take() {
            self.looks = [self.looks[0].towards(self.looks[1], self.shift.x), look];
            self.shift = Spring { x: 0.0, v: 0.0, to: 1.0 };
        }
    }

    /// Moves everything on by `dt` seconds. Returns true while something still moves.
    fn step(&mut self, dt: f32) -> bool {
        let dt = if self.still { 1.0 } else { dt };
        self.time += dt;
        self.paged += dt;
        self.spoken += dt;
        self.turn.to = (self.page == Page::Busy) as u8 as f32;
        self.glow.to = (self.over == Some(Hot::Button)) as u8 as f32;
        self.sink.to = (self.down == Some(Hot::Button)) as u8 as f32;
        if let Some(hop) = &mut self.hop {
            hop.time += dt;
            if hop.time >= hop.lasts() {
                // It lands as hard as it was high.
                self.squash.v = 1.1 + hop.high * 0.07;
                self.hop = None;
            }
        }
        let moves = [
            self.grow.step(dt, 0.62, 0.52),
            self.turn.step(dt, 0.46, 0.86),
            self.part.step(dt, 0.5, 1.0),
            self.glow.step(dt, 0.25, 1.0),
            self.sink.step(dt, 0.18, 0.8),
            self.squash.step(dt, 0.34, 0.36),
            self.roll.step(dt, 0.85, 1.0),
            self.shift.step(dt, 0.4, 1.0),
        ];
        // Nothing else happens before the bar is full.
        let is_full = self.part.x > 0.99 || matches!(self.next, Some(Page::Failed(_)));
        if let Some(next) = self.next.take_if(|_| is_full) {
            self.go(next);
        }
        self.leaving = self.leaving.map(|time| time + dt);
        !self.still || moves.contains(&true)
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(theme::WHITE.fade(0.0));
        let gone = soft(self.leaving.unwrap_or(0.0) / LEAVING);
        let look = self.looks[0].towards(self.looks[1], self.shift.x);
        let shake = if matches!(self.page, Page::Failed(_)) && !self.still { (self.paged * 42.0).sin() * 9.0 * (-self.paged * 7.0).exp() } else { 0.0 };
        let middle = WIDE / 2.0 + shake;

        let lines = self.lines(middle, gone, look);
        for line in &lines {
            self.text.draw_halo(c, &line.text, line.style, line.at, line.align, look.halo.fade(line.seen));
        }
        self.draw_drops(c, 1.0 - gone);
        self.draw_fruit(c, middle, gone);
        self.draw_button(c, middle, 1.0 - gone, look);
        for line in &lines {
            self.text.draw(c, &line.text, line.style, line.at, line.align, line.color.fade(line.seen));
        }
    }

    /// Everything that is written on the window itself.
    fn lines(&mut self, middle: f32, gone: f32, look: Look) -> Vec<Line> {
        let mut lines = Vec::new();
        let (seen, sunk) = (1.0 - gone, gone * 8.0);

        let (called, name) = (self.name(), Style::ui(30.0, 650));
        let whole = |seen| Line { text: called.into(), style: name, at: (middle, NAME_Y + sunk), align: Align::Centre, color: look.ink, seen };
        if self.time > NAME_AT + 1.2 {
            lines.push(whole(seen));
        } else {
            // One letter after the other.
            let cuts = self.text.cuts(called, name);
            let left = middle - cuts.last().map_or(0.0, |(_, wide)| *wide) / 2.0;
            for (i, pair) in cuts.windows(2).enumerate() {
                let t = self.time - NAME_AT - i as f32 * 0.035;
                let at = (left + pair[0].1, NAME_Y + sunk + 20.0 * (1.0 - rise(t)));
                lines.push(Line { text: called[pair[0].0..pair[1].0].into(), at, align: Align::Left, seen: seen * soft(t / 0.2), ..whole(seen) });
            }
        }

        let (style, color) = (WORDS, look.soft);
        let leaves = soft(self.paged / 0.16);
        let begins = if self.time == self.paged { WORDS_AT } else { 0.14 };
        let old = self.before.iter().enumerate().map(|(i, line)| (i, line, -8.0 * leaves, 1.0 - leaves));
        let new = self.words.iter().enumerate().map(|(i, line)| {
            let t = self.paged - begins - i as f32 * 0.06;
            (i, line, 12.0 * (1.0 - rise(t)), soft(t / 0.24))
        });
        for (i, line, down, part) in old.chain(new) {
            let at = (middle, WORDS_Y + 20.0 * i as f32 + sunk + down);
            lines.push(Line { text: line.clone(), style, at, align: Align::Centre, color, seen: seen * part });
        }

        let turn = soft(self.turn.x * 2.0 - 1.0);
        if turn > 0.0 {
            let fresh = soft(self.spoken / 0.24);
            for (text, part, down) in [(&self.said[0], 1.0 - fresh, -9.0 * fresh), (&self.said[1], fresh, 9.0 * (1.0 - fresh))] {
                if part > 0.0 {
                    lines.push(Line { text: text.clone(), style, at: (middle, self.bar_y() + 27.0 + down), align: Align::Centre, color, seen: seen * turn * part });
                }
            }
        }
        let part = match (&self.page, self.close()) {
            (Page::Busy, _) => 1.0 - soft(self.paged / 0.14),
            (_, None) => 0.0,
            _ => soft((self.paged - if self.time == self.paged { BUTTON_AT + 0.12 } else { 0.3 }) / 0.3),
        };
        let color = if self.over == Some(Hot::Close) { look.ink } else { look.soft };
        lines.push(Line { text: self.link.into(), style: Style::ui(13.0, 500), at: (middle, LINK_Y + sunk), align: Align::Centre, color, seen: seen * part });
        lines.retain(|line| line.seen > 0.004);
        lines
    }

    fn draw_fruit(&mut self, c: &mut Canvas, middle: f32, gone: f32) {
        let calm = if self.still { 0.0 } else { soft((self.time - 0.5) / 1.5) };
        let (lift, below) = (self.hop.map_or(0.0, Hop::lift), FRUIT_Y - (self.time * 1.7).sin() * 3.5 * calm);
        let sway = (self.time * 1.15).sin() * 0.055 * calm;
        let turn = sway + self.roll.x - (1.0 - self.grow.x) * 1.1;
        let size = FRUIT * (0.2 + 0.8 * self.grow.x) * (1.0 - 0.3 * gone);
        let seen = soft(self.time / 0.16) * (1.0 - gone);
        let squash = self.squash.x.clamp(-0.2, 0.2);

        // The shadow stays behind when it jumps, and gets weaker.
        let ground = Rect::around(middle, below - lift * 0.7, size * (1.0 + squash), size);
        c.sprite_shadow(&self.fruit, ground, 9.0, kit::rgba(0x7A3300, (84.0 * seen * (1.0 - lift / 52.0)) as u8));
        let (wide, high) = (size * (1.0 + squash), size * (1.0 - squash));
        c.sprite_turned(&self.fruit, Rect::around(middle, below - lift + (size - high) / 2.0, wide, high), turn, seen);
    }

    /// Juice that flies from the orange once everything is done.
    fn draw_drops(&self, c: &mut Canvas, seen: f32) {
        const COUNT: usize = 18;
        const LASTS: f32 = 1.0;
        const COLORS: [Color; 4] = [rgb(0xFF7A1A), rgb(0xFFB03F), rgb(0x4AB04F), rgb(0xFF9A2E)];
        let t = self.paged - 0.08;
        if !self.celebrates() || self.still || !(0.0..LASTS).contains(&t) {
            return;
        }
        for i in 0..COUNT {
            // Looks like chance, and is the same every time.
            let chance = |by: f32| ((i as f32 + 1.0) * by).fract();
            let angle = -PI * (i as f32 + 0.2 + 0.6 * chance(0.618)) / COUNT as f32;
            let slowed = (1.0 - (-3.2 * t).exp()) / 3.2 * (330.0 + 170.0 * chance(0.755));
            let (x, y) = (WIDE / 2.0 + angle.cos() * slowed, FRUIT_Y + angle.sin() * slowed * 0.86 + 120.0 * t * t);
            let size = (6.0 + 6.0 * chance(0.414)) * (1.0 - soft(t / LASTS) * 0.6);
            c.fill(Rect::around(x, y, size, size), size / 2.0, COLORS[i % COLORS.len()].fade(seen * (1.0 - (t / LASTS).powi(3))));
        }
    }

    /// The button shrinks into the bar, and the other way round.
    fn draw_button(&mut self, c: &mut Canvas, middle: f32, seen: f32, look: Look) {
        let t = self.time - BUTTON_AT;
        let (seen, turn) = (seen * soft(t / 0.2), self.turn.x.clamp(0.0, 1.0));
        if seen <= 0.0 {
            return;
        }
        let mix = |from: f32, to: f32| from + (to - from) * self.turn.x;
        let button = self.button();
        let size = (0.7 + 0.3 * rise(t)) * (1.0 + self.glow.x * 0.03 - self.sink.x * 0.06);
        let shape = Rect::around(middle, self.bar_y(), mix(button.w, 264.0) * size, mix(button.h, 6.0).max(4.0) * size);
        let (round, accent) = (shape.h / 2.0, theme::accent());
        if turn < 1.0 {
            let left = seen * (1.0 - turn);
            let below = Rect { y: shape.y + 5.0, ..shape };
            c.shadow(below, round, 11.0, accent.towards(rgb(0), 0.35).fade(left * (0.36 + self.glow.x * 0.14)));
            c.fill(shape, round, accent.towards(theme::WHITE, self.glow.x * 0.12).fade(left));
            self.text.draw(c, self.label(), Style::ui(14.5, 600), shape.centre(), Align::Centre, theme::WHITE.fade(seen * (1.0 - turn * 2.0).max(0.0)));
        }
        if turn > 0.0 {
            let left = seen * turn;
            c.shadow(shape, round, 7.0, look.halo.fade(left * 0.8));
            c.fill(shape, round, look.ink.fade(left * 0.2));
            let done = Rect { w: (shape.w * self.part.x.clamp(0.0, 1.0)).max(shape.h), ..shape };
            c.fill(done, round, accent.fade(left));
            if !self.still {
                // A light runs along what is done.
                let at = done.x - 40.0 + (self.time / 1.5).fract() * (shape.w + 80.0);
                c.clipped(Rect { x: done.x + round, w: (done.w - round * 2.0).max(0.0), ..done }, |c| {
                    c.shadow(Rect::around(at, done.centre().1, 4.0, 40.0), 2.0, 26.0, theme::WHITE.fade(left * 0.75));
                });
            }
        }
    }
}

impl Hop {
    fn lasts(self) -> f32 {
        2.0 * (2.0 * self.high / GRAVITY).sqrt()
    }

    /// How far above the ground it is.
    fn lift(self) -> f32 {
        let t = self.time / self.lasts();
        4.0 * self.high * t * (1.0 - t)
    }
}

impl View for Setup {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(..) if self.held.is_some() => {
                self.look_in = self.look_in.min(0.15);
                return self.drag(win);
            }
            Event::Move(x, y) => self.over = self.at(x, y),
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.down = self.at(x, y);
                if self.down.is_none() {
                    let (at, corner) = (pointer(), win.screen(0.0, 0.0));
                    self.held = Some((at.x - corner.x, at.y - corner.y));
                }
                win.capture(true);
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                if self.held.take().is_some() {
                    self.look_in = 0.0;
                }
                if let Some(hot) = self.down.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.act(win, hot);
                }
            }
            Event::Key(key) if key == VK_RETURN.0 || key == VK_SPACE.0 => self.act(win, Hot::Button),
            Event::Key(key) if key == VK_ESCAPE.0 => self.act(win, Hot::Close),
            Event::Close => self.act(win, Hot::Close),
            Event::Active(_) => self.look_in = 0.0,
            Event::User(NEWS, ..) => self.listen(),
            Event::User(LOOKED, ..) => self.take_look(),
            // It has come to a screen of another scale.
            Event::User(WM_DISPLAYCHANGE, ..) => {
                let (at, scale) = (win.screen(0.0, 0.0), win.scale());
                win.place(at.x, at.y, (WIDE * scale) as i32, (HIGH * scale) as i32);
            }
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.look_in -= dt;
        if self.look_in <= 0.0 {
            self.look_in = 1.0;
            // The canvas still shows what the window does.
            self.look_behind(win, c);
        }
        let moves = self.step(dt);
        self.draw(c);
        if let Some(area) = self.close() {
            // Too weak to be seen, but clicks between the letters do not fall through.
            c.fill(area, 0.0, rgb(0).fade(1.0 / 255.0));
        }
        if self.leaving.is_some_and(|time| time >= LEAVING) {
            kit::window::quit();
        }
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(view: &mut Setup, seconds: f32) {
        (0..(seconds * 100.0) as u32).for_each(|_| _ = view.step(0.01));
    }

    #[test]
    fn the_bar_fills_up_before_the_end_is_shown() {
        let mut view = Setup::new(Way::Update, None, None);
        wait(&mut view, 1.0);
        view.go(Page::Busy);
        *view.news.lock().unwrap() = News { part: 0.4, text: "Copying".into(), end: None };
        view.listen();
        wait(&mut view, 1.0);
        assert!((view.part.x - 0.4).abs() < 0.01 && view.said[1] == "Copying");
        view.news.lock().unwrap().end = Some(Ok(true));
        view.listen();
        wait(&mut view, 0.05);
        assert!(view.page == Page::Busy && view.part.x < 0.9);
        wait(&mut view, 2.0);
        assert!(view.page == Page::Done { complete: true } && view.next.is_none());
    }

    #[test]
    fn a_failure_shows_at_once_and_can_be_tried_again() {
        let mut view = Setup::new(Way::Install, None, None);
        view.go(Page::Busy);
        *view.news.lock().unwrap() = News { part: 0.2, text: "Unpacking".into(), end: Some(Err("The disk is full.".into())) };
        view.listen();
        wait(&mut view, 0.02);
        assert!(view.page == Page::Failed("The disk is full.".into()) && view.words() == "The disk is full.");
        view.go(Page::Busy);
        assert!(view.part.x == 0.0 && view.said[1].is_empty() && view.next.is_none());
    }

    #[test]
    fn the_window_is_empty_except_for_what_it_shows() {
        let mut view = Setup::new(Way::Install, None, None);
        wait(&mut view, 3.0);
        let mut c = Canvas::exact(WIDE as i32, HIGH as i32);
        view.draw(&mut c);
        let at = |x: usize, y: usize| c.pixels()[y * WIDE as usize + x] >> 24;
        assert!(at(200, 150) == 255 && at(200, BUTTON_Y as usize - 14) == 255);
        assert!([(3, 3), (396, 3), (3, 476), (396, 476), (20, 240), (380, 400)].iter().all(|(x, y)| at(*x, *y) == 0));
    }

    #[test]
    fn nothing_moves_for_those_who_do_not_want_it() {
        let mut view = Setup::new(Way::Install, None, None);
        view.still = true;
        assert!((0..9).any(|_| !view.step(0.004)));
        let mut pictures = [Canvas::exact(400, 480), Canvas::exact(400, 480)];
        for c in &mut pictures {
            view.step(0.004);
            view.draw(c);
        }
        assert!(pictures[0].pixels() == pictures[1].pixels());
    }
}
