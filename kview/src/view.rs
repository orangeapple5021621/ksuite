//! The window: the picture, what one can do with it above, and the others of its folder below.

use crate::deeds;
use crate::files::is_picture;
use crate::gallery::{self, Gallery, Plan};
use crate::load::{Loader, Picture, ARRIVED};
use crate::paint::{self, Area, Look};
use crate::place::{Place, Spot};
use kit::folder::Folder;
use kit::popup::{self, Item};
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Icon, Rect, Scroll, Shelf, Spring, Style, Text, View, Win};
use kpick::files::Wish;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 1;
const LISTED: u32 = WM_APP + 2;
const GATHERED: u32 = WM_APP + 3;

const HEADER: f32 = 50.0;
const BAR: f32 = 42.0;
const STRIP: f32 = 66.0;
const THUMB: f32 = 50.0;
const STEP: f32 = THUMB + 6.0;
const TILE: i32 = 220;
/// How far from the side the arrows show.
const REACH: f32 = 110.0;
/// How far the slider goes; the wheel goes on from there.
const SLIDER_MOST: f32 = 8.0;

const FILM: usize = 1;
const HUSH: usize = 2;
const NEXT: usize = 3;
const SLEEP: usize = 4;
const EACH: u32 = 5000;

const STRONG: Style = Style::ui(13.5, 600);
const PLAIN: Style = Style::ui(12.5, 400);

/// What is remembered of the window.
#[derive(Clone, PartialEq, Debug)]
pub struct Taste {
    pub size: (i32, i32),
    pub strip: bool,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("photos.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        let words: Vec<&str> = text.split_whitespace().collect();
        let number = |at: usize, usual: i32, least: i32| words.get(at).and_then(|word| word.parse().ok()).unwrap_or(usual).clamp(least, 16_000);
        Self { size: (number(0, 1100, 560), number(1, 760, 400)), strip: words.get(2) != Some(&"bare") }
    }

    fn write(&self) -> String {
        format!("{} {} {}", self.size.0, self.size.1, if self.strip { "strip" } else { "bare" })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    Maximise,
    Turn,
    Edit,
    Print,
    Delete,
    More,
    Back,
    Forward,
    Fit,
    Smaller,
    Larger,
    Slider,
    Strip,
    Full,
    Keep,
    Thumb(usize),
    /// A picture among all of them.
    Tile(usize),
    /// To all pictures.
    All,
    Open,
    Rail,
    /// Moves the window.
    Head,
}

#[derive(Clone, Copy)]
enum Deed {
    Copy = 1,
    CopyPath,
    Edit,
    Print,
    Desktop,
    Turn,
    TurnBack,
    Show,
    Folder,
    About,
    Delete,
}

const DEEDS: [Deed; 11] =
    [Deed::Copy, Deed::CopyPath, Deed::Edit, Deed::Print, Deed::Desktop, Deed::Turn, Deed::TurnBack, Deed::Show, Deed::Folder, Deed::About, Deed::Delete];

pub struct Photos {
    taste: Taste,
    text: Text,
    thumbs: Shelf,
    asked: Vec<PathBuf>,
    /// All pictures of the user, once somebody wants to see them. The folder is made of them then.
    all: Option<Gallery>,
    shows_all: bool,
    tiles: Shelf,
    scroll: Scroll,
    /// Where the bar beside them was taken hold of.
    rail: Option<f32>,
    folder: Folder,
    loader: Option<Loader>,
    shown: Option<Picture>,
    /// The one before, while it fades.
    before: Option<(Picture, Spot)>,
    fade: Spring,
    /// Read before anybody asked, or left a moment ago.
    kept: Vec<Picture>,
    forwards: bool,
    place: Place,
    problem: Option<String>,
    /// Quarters that the file does not know of yet.
    turned: u32,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    mouse: (f32, f32),
    drags: Option<(f32, f32)>,
    slides: bool,
    strip: Spring,
    said: String,
    full: Option<kit::window::Before>,
    plays: bool,
    awake: bool,
    maximised: bool,
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn is_same(picture: &Picture, path: &Path) -> bool {
    picture.path == path
}

impl Photos {
    pub fn new(taste: Taste, asked: Vec<PathBuf>) -> Self {
        Self {
            taste,
            text: Text::new(),
            thumbs: Shelf::new(THUMB as i32 + 14),
            asked,
            all: None,
            shows_all: false,
            tiles: Shelf::new(TILE),
            scroll: Scroll::default(),
            rail: None,
            folder: Folder::default(),
            loader: None,
            shown: None,
            before: None,
            fade: Spring::at(1.0),
            kept: Vec::new(),
            forwards: true,
            place: Place::default(),
            problem: None,
            turned: 0,
            hot: Vec::new(),
            over: None,
            mouse: (-1.0, -1.0),
            drags: None,
            slides: false,
            strip: Spring::at(0.0),
            said: String::new(),
            full: None,
            plays: false,
            awake: true,
            maximised: false,
        }
    }

    // ---- which picture ----

    fn open(&mut self, win: Win, paths: Vec<PathBuf>) {
        (self.all, self.shows_all) = (None, false);
        // The rest of the folder is listed while the picture is already being read.
        self.folder = Folder { files: paths.iter().filter(|path| path.is_file()).cloned().collect(), at: 0 };
        self.go(win, 0);
        self.strip.jump(0.0);
        self.list(win, paths);
    }

    fn list(&self, win: Win, paths: Vec<PathBuf>) {
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let found = Box::into_raw(Box::new(Folder::of(&paths, is_picture)));
            // Nobody takes it if the window is gone, and then the program is, too.
            Win { hwnd: HWND(window as *mut _) }.post(LISTED, 0, found as isize);
        });
    }

    fn listed(&mut self, win: Win, found: Folder) {
        let was_empty = self.folder.files.is_empty();
        if was_empty { self.folder = found } else { self.folder.follow(found) }
        self.strip.jump(self.folder.at as f32);
        if was_empty || self.shown.is_none() && self.problem.is_none() {
            self.go(win, self.folder.at);
        }
        self.fetch();
    }

    /// Goes to all pictures of the user.
    fn show_all(&mut self, win: Win) {
        self.play(win, false);
        self.fill(win, false);
        win.stop_timer(FILM);
        (self.shown, self.before, self.problem) = (None, None, None);
        self.kept.clear();
        self.shows_all = true;
        win.title("Photos");
        self.all.get_or_insert_default();
        self.gather(win);
    }

    fn gather(&self, win: Win) {
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let found = gallery::pictures().map(|folder| Gallery::of(&folder)).unwrap_or_default();
            Win { hwnd: HWND(window as *mut _) }.post(GATHERED, 0, Box::into_raw(Box::new(found)) as isize);
        });
    }

    fn gathered(&mut self, found: Gallery) {
        if self.all.is_none() {
            return;
        }
        self.folder.follow(Folder { files: found.files.clone(), at: 0 });
        self.strip.jump(self.folder.at as f32);
        self.all = Some(found);
    }

    /// Moves among all pictures, and the list along with it.
    fn choose(&mut self, win: Win, at: usize) {
        self.folder.at = at.min(self.folder.files.len().saturating_sub(1));
        let (w, h) = win.size();
        let Some(all) = &self.all else { return };
        let plan = all.plan(w);
        let Some((_, y)) = all.spot(&plan, self.folder.at) else { return };
        let (top, bottom) = (y - gallery::TITLE, y + plan.side + gallery::EDGE - (h - HEADER));
        self.scroll.go(self.scroll.goal().min(top).max(bottom));
    }

    fn open_tile(&mut self, win: Win, at: usize) {
        self.shows_all = false;
        self.strip.jump(at as f32);
        self.go(win, at);
    }

    fn ask_for_files(&mut self, win: Win) {
        let near = self.folder.now().cloned();
        let wish = Wish { mode: "many", title: "Open", near: near.as_deref(), name: "", types: &[("Pictures", kpaint::files::READABLE), ("Every file", "*.*")], kind: 0 };
        let paths = kit::window::modal(|| wish.ask(win.hwnd));
        if !paths.is_empty() {
            self.open(win, paths);
        }
    }

    fn step(&mut self, win: Win, by: isize) {
        self.forwards = by > 0;
        if let Some(at) = self.folder.next(by).filter(|_| self.folder.files.len() > 1) {
            self.go(win, at);
        }
    }

    fn go(&mut self, win: Win, at: usize) {
        self.folder.at = at;
        self.strip.to = at as f32;
        (self.problem, self.turned) = (None, 0);
        win.stop_timer(FILM);
        if self.shows_all {
            return;
        }
        let Some(path) = self.folder.now().cloned() else {
            (self.shown, self.before) = (None, None);
            win.title("Photos");
            return;
        };
        win.title(&format!("{} - Photos", name_of(&path)));
        if let Some(at) = self.kept.iter().position(|picture| is_same(picture, &path)) {
            let picture = self.kept.remove(at);
            self.present(win, picture);
        }
        self.fetch();
        if self.plays {
            win.timer(NEXT, EACH, 0);
        }
    }

    /// Asks for what is to be seen, and for what probably comes next.
    fn fetch(&self) {
        let is_here = |path: &PathBuf| self.shown.iter().chain(&self.kept).any(|picture| is_same(picture, path));
        let next = self.folder.next(if self.forwards { 1 } else { -1 }).map(|at| &self.folder.files[at]);
        let mut wanted: Vec<PathBuf> = self.folder.now().into_iter().chain(next).filter(|path| !is_here(path)).cloned().collect();
        wanted.dedup();
        if let Some(loader) = &self.loader {
            loader.want(wanted);
        }
    }

    fn present(&mut self, win: Win, picture: Picture) {
        let spot = self.place.now();
        if let Some(old) = self.before.take().map(|(old, _)| old) {
            self.keep(old);
        }
        self.before = self.shown.take().map(|old| (old, spot));
        self.place.show(picture.size());
        self.fade = Spring { x: 0.0, v: 0.0, to: 1.0 };
        self.shown = Some(picture);
        self.show_frame(win);
    }

    /// Going back is quick as well, as long as it does not take much memory.
    fn keep(&mut self, picture: Picture) {
        const MOST_PIXELS: usize = 40_000_000;
        self.kept.retain(|kept| kept.path != picture.path);
        self.kept.push(picture);
        let sum = |all: &[Picture]| all.iter().map(|picture| picture.levels[0].px.len()).sum::<usize>();
        while self.kept.len() > 2 || self.kept.len() > 1 && sum(&self.kept) > MOST_PIXELS {
            self.kept.remove(0);
        }
    }

    fn take_arrived(&mut self, win: Win) {
        while let Some((path, found)) = self.loader.as_ref().and_then(Loader::arrived) {
            let is_wanted = self.folder.now() == Some(&path) && !self.shown.as_ref().is_some_and(|shown| is_same(shown, &path));
            match found {
                Ok(picture) if is_wanted => self.present(win, picture),
                Ok(picture) => self.keep(picture),
                Err(problem) if is_wanted => {
                    self.problem = Some(problem);
                    (self.shown, self.before) = (None, None);
                }
                Err(_) => {}
            }
        }
    }

    /// Shows the next frame of a picture that moves.
    fn show_frame(&mut self, win: Win) {
        let Some(shown) = &mut self.shown else { return };
        let Some(film) = &shown.film else { return };
        match film.next() {
            Some(frame) => {
                shown.levels = frame.levels;
                (0..self.turned).for_each(|_| shown.turn_once());
                win.timer(FILM, frame.stays.as_millis() as u32, 0);
            }
            None => win.timer(FILM, 15, 0),
        }
    }

    // ---- what one can do with it ----

    fn say(&mut self, win: Win, what: &str) {
        self.said = what.into();
        win.timer(HUSH, 2500, 100);
    }

    fn turn(&mut self, win: Win, quarters: u32) {
        let Some(shown) = &mut self.shown else { return };
        (0..quarters).for_each(|_| shown.turn_once());
        self.place.show(shown.size());
        self.before = None;
        self.turned = (self.turned + quarters) % 4;
        // Most cameras' files have a place for that.
        if deeds::turn_file(&shown.path, self.turned).is_ok() {
            self.is_turned();
        }
        win.redraw();
    }

    /// The file is as it is seen now, so its small pictures are out of date.
    fn is_turned(&mut self) {
        self.turned = 0;
        if let Some(path) = self.folder.now() {
            let name = format!("{}{}", kit::shelf::FILE, path.display());
            self.thumbs.forget(&name);
            self.tiles.forget(&name);
        }
    }

    fn keep_turned(&mut self, win: Win) {
        let Some(shown) = self.shown.as_ref().filter(|_| self.turned > 0) else { return };
        match deeds::save_turned(&shown.path, self.turned) {
            Ok(()) => {
                self.is_turned();
                self.say(win, "Saved");
            }
            Err(problem) => self.say(win, &problem.to_string()),
        }
    }

    fn delete(&mut self, win: Win) {
        let Some(path) = self.folder.now().cloned() else { return };
        // The file of a film stays open otherwise.
        (self.shown, self.before) = (None, None);
        if kit::window::modal(|| kit::folder::to_bin(Some(win), &path)) {
            self.kept.retain(|kept| kept.path != path);
            self.folder.lose();
            self.strip.jump(self.folder.at as f32);
            self.say(win, &format!("Moved to the {}", kit::folder::BIN));
            if self.all.is_some() {
                self.gather(win);
            }
        } else {
            self.say(win, "This picture could not be deleted");
        }
        self.go(win, self.folder.at);
    }

    fn menu(&mut self, win: Win, at: POINT) {
        let nothing = self.shown.is_none();
        let none = self.folder.now().is_none();
        let item = |deed: Deed, name: &str| Item::new(deed as u32, name);
        let items = vec![
            item(Deed::Copy, "Copy").glyph("\u{E8C8}").keys("Ctrl+C").off(nothing),
            item(Deed::CopyPath, "Copy as path").glyph("\u{E71B}").keys("Ctrl+Shift+C").off(none),
            Item::line(),
            item(Deed::Edit, "Open in Paint").glyph("\u{E790}").keys("Ctrl+E").off(none),
            item(Deed::Print, "Print").glyph("\u{E749}").keys("Ctrl+P").off(none),
            item(Deed::Desktop, "Set as desktop background").glyph("\u{E91B}").off(none),
            Item::line(),
            item(Deed::Turn, "Turn right").glyph("\u{E7AD}").keys("R").off(nothing),
            item(Deed::TurnBack, "Turn left").keys("Shift+R").off(nothing),
            item(Deed::Show, "Slide show").glyph("\u{E786}").keys("F5").off(self.folder.files.len() < 2),
            Item::line(),
            item(Deed::Folder, "Show in its folder").glyph("\u{E8B7}").off(none),
            item(Deed::About, "Properties").glyph("\u{E946}").keys("Alt+Enter").off(none),
            Item::line(),
            item(Deed::Delete, "Delete").glyph("\u{E74D}").keys("Delete").off(none),
        ];
        let chosen = kit::window::modal(|| popup::show(win, at, items));
        if let Some(deed) = chosen.and_then(|id| DEEDS.into_iter().find(|deed| *deed as u32 == id)) {
            self.perform(win, deed);
        }
    }

    fn perform(&mut self, win: Win, deed: Deed) {
        let Some(path) = self.folder.now().cloned() else { return };
        let missing = |done: bool, what: &'static str| (!done).then_some(what);
        let trouble = match deed {
            Deed::Copy => {
                let done = self.shown.as_ref().is_some_and(|shown| deeds::copy(win.hwnd, shown));
                self.say(win, if done { "Copied" } else { "This could not be copied" });
                None
            }
            Deed::CopyPath => {
                kit::input::copy(&path.to_string_lossy());
                self.say(win, "Path copied");
                None
            }
            Deed::Edit => missing(deeds::edit(&path), "Paint is not installed"),
            Deed::Print => missing(deeds::print(&path), "Printing is not installed"),
            Deed::Desktop => {
                let done = deeds::put_on_desktop(&path);
                self.say(win, if done { "On your desktop now" } else { "This could not be done" });
                None
            }
            Deed::Turn => return self.turn(win, 1),
            Deed::TurnBack => return self.turn(win, 3),
            Deed::Show => {
                if std::mem::take(&mut self.shows_all) {
                    self.open_tile(win, self.folder.at);
                }
                return self.play(win, true);
            }
            Deed::Folder => {
                kit::show_in_folder(&path);
                None
            }
            Deed::About => {
                deeds::properties(win.hwnd, &path);
                None
            }
            Deed::Delete => return self.delete(win),
        };
        if let Some(trouble) = trouble {
            self.say(win, trouble);
        }
    }

    fn fill(&mut self, win: Win, on: bool) {
        match self.full.take() {
            Some(before) if !on => win.leave_screen(&before),
            None if on => self.full = Some(win.fill_screen()),
            before => self.full = before,
        }
        self.wake(win);
    }

    fn play(&mut self, win: Win, on: bool) {
        self.plays = on;
        if on {
            self.fill(win, true);
            win.timer(NEXT, EACH, 0);
        } else {
            win.stop_timer(NEXT);
        }
    }

    /// In full screen everything but the picture goes away when the mouse rests.
    fn wake(&mut self, win: Win) {
        self.awake = true;
        if self.full.is_some() {
            win.timer(SLEEP, 1800, 100);
        }
    }

    // ---- the mouse and keys ----

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn has_strip(&self) -> bool {
        self.taste.strip && self.full.is_none() && self.folder.files.len() > 1
    }

    fn stage(&self, w: f32, h: f32) -> Rect {
        if self.full.is_some() {
            return Rect::new(0.0, 0.0, w, h);
        }
        let below = BAR + if self.has_strip() { STRIP } else { 0.0 };
        Rect::new(0.0, HEADER, w, (h - HEADER - below).max(1.0))
    }

    /// A place in the window as real pixels from the middle of the picture's room.
    fn from_middle(&self, win: Win, (x, y): (f32, f32)) -> (f32, f32) {
        let (w, h) = win.size();
        let middle = self.stage(w, h).centre();
        ((x - middle.0) * win.scale(), (y - middle.1) * win.scale())
    }

    fn slide(&mut self, x: f32) {
        let Some(area) = self.hot.iter().find(|(_, hot)| *hot == Hot::Slider).map(|(area, _)| *area) else { return };
        let (fit, t) = (self.place.fitting(), ((x - area.x - 8.0) / (area.w - 16.0)).clamp(0.0, 1.0));
        self.place.zoom(fit * (SLIDER_MOST.max(fit) / fit).powf(t), (0.0, 0.0));
    }

    fn press(&mut self, win: Win, hot: Hot, x: f32) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Turn => self.turn(win, if key_down(VK_SHIFT) { 3 } else { 1 }),
            Hot::Edit => self.perform(win, Deed::Edit),
            Hot::Print => self.perform(win, Deed::Print),
            Hot::Delete => self.delete(win),
            Hot::More => {
                let at = self.hot.iter().find(|(_, other)| *other == hot).map_or(Rect::new(x, HEADER, 0.0, 0.0), |(area, _)| *area);
                self.menu(win, win.screen(at.x, at.bottom() + 4.0));
            }
            Hot::Back => self.step(win, -1),
            Hot::Forward => self.step(win, 1),
            Hot::Fit => self.toggle_fit((0.0, 0.0)),
            Hot::Smaller => self.place.zoom(self.place.to.zoom / 1.25, (0.0, 0.0)),
            Hot::Larger => self.place.zoom(self.place.to.zoom * 1.25, (0.0, 0.0)),
            Hot::Slider => {
                self.slides = true;
                win.capture(true);
                self.slide(x);
            }
            Hot::Strip => self.taste.strip = !self.taste.strip,
            Hot::Full => {
                self.play(win, false);
                self.fill(win, self.full.is_none());
            }
            Hot::Keep => self.keep_turned(win),
            Hot::Tile(at) => self.open_tile(win, at),
            Hot::Head => {}
            Hot::All => self.show_all(win),
            Hot::Open => self.ask_for_files(win),
            Hot::Rail => {
                self.rail = Some(self.mouse.1);
                win.capture(true);
            }
            Hot::Thumb(at) => {
                self.forwards = at >= self.folder.at;
                self.go(win, at);
            }
        }
    }

    /// Between all of it and every single pixel.
    fn toggle_fit(&mut self, around: (f32, f32)) {
        if self.place.fits { self.place.zoom(if self.place.fitting() < 1.0 { 1.0 } else { 2.0 }, around) } else { self.place.fit() }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), key_down(VK_MENU));
        let far = 90.0 * win.scale();
        if self.shows_all {
            return self.key_in_all(win, key, ctrl, alt);
        }
        match key {
            VK_RIGHT if self.place.is_larger() => self.place.glide(-far, 0.0),
            VK_LEFT if self.place.is_larger() => self.place.glide(far, 0.0),
            VK_DOWN if self.place.is_larger() => self.place.glide(0.0, -far),
            VK_UP if self.place.is_larger() => self.place.glide(0.0, far),
            VK_RIGHT | VK_DOWN | VK_NEXT | VK_SPACE => self.step(win, 1),
            VK_LEFT | VK_UP | VK_PRIOR | VK_BACK => self.step(win, -1),
            VK_HOME => self.go(win, 0),
            VK_END => self.go(win, self.folder.files.len().saturating_sub(1)),
            VK_OEM_PLUS | VK_ADD => self.press(win, Hot::Larger, 0.0),
            VK_OEM_MINUS | VK_SUBTRACT => self.press(win, Hot::Smaller, 0.0),
            VK_0 | VK_NUMPAD0 => self.place.fit(),
            VK_1 | VK_NUMPAD1 => self.place.zoom(1.0, (0.0, 0.0)),
            VK_R => self.turn(win, if shift { 3 } else { 1 }),
            VK_C if ctrl => self.perform(win, if shift { Deed::CopyPath } else { Deed::Copy }),
            VK_E if ctrl => self.perform(win, Deed::Edit),
            VK_P if ctrl => self.perform(win, Deed::Print),
            VK_S if ctrl => self.keep_turned(win),
            VK_W if ctrl => win.ask_to_close(),
            VK_DELETE => self.delete(win),
            VK_RETURN if alt => self.perform(win, Deed::About),
            VK_F11 | VK_F => self.press(win, Hot::Full, 0.0),
            VK_F5 => self.play(win, self.folder.files.len() > 1),
            VK_ESCAPE if self.full.is_some() => {
                self.play(win, false);
                self.fill(win, false);
            }
            VK_ESCAPE if self.all.is_some() => self.show_all(win),
            VK_ESCAPE => win.ask_to_close(),
            VK_O if ctrl => self.ask_for_files(win),
            VK_APPS => {
                let (w, h) = win.size();
                self.menu(win, win.screen(w / 2.0, h / 2.0));
            }
            _ => {}
        }
    }

    fn key_in_all(&mut self, win: Win, key: VIRTUAL_KEY, ctrl: bool, alt: bool) {
        let (w, h) = win.size();
        let across = self.all.as_ref().map_or(1, |all| all.plan(w).across);
        let page = across * ((h - HEADER) / (w / across as f32)).max(1.0) as usize;
        let at = self.folder.at;
        match key {
            VK_RIGHT => self.choose(win, at + 1),
            VK_LEFT => self.choose(win, at.saturating_sub(1)),
            VK_DOWN => self.choose(win, at + across),
            VK_UP => self.choose(win, at.saturating_sub(across)),
            VK_NEXT => self.choose(win, at + page),
            VK_PRIOR => self.choose(win, at.saturating_sub(page)),
            VK_HOME => self.choose(win, 0),
            VK_END => self.choose(win, usize::MAX),
            VK_RETURN if alt => self.perform(win, Deed::About),
            VK_RETURN | VK_SPACE if self.folder.now().is_some() => self.open_tile(win, at),
            VK_DELETE => self.delete(win),
            VK_C if ctrl => self.perform(win, Deed::CopyPath),
            VK_E if ctrl => self.perform(win, Deed::Edit),
            VK_P if ctrl => self.perform(win, Deed::Print),
            VK_O if ctrl => self.ask_for_files(win),
            VK_W if ctrl => win.ask_to_close(),
            VK_ESCAPE => win.ask_to_close(),
            _ => {}
        }
    }

    /// How far the list of all pictures can go, for a window of this height.
    fn most(plan: &Plan, h: f32) -> f32 {
        (plan.height + gallery::EDGE - (h - HEADER)).max(0.0)
    }
}

impl View for Photos {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                self.loader = Some(Loader::start(win));
                let asked = std::mem::take(&mut self.asked);
                if asked.is_empty() { self.show_all(win) } else { self.open(win, asked) }
            }
            Event::User(ARRIVED, ..) => self.take_arrived(win),
            Event::User(LISTED, _, found) => {
                let found = unsafe { Box::from_raw(found as *mut Folder) };
                self.listed(win, *found);
            }
            Event::User(GATHERED, _, found) => {
                let found = unsafe { Box::from_raw(found as *mut Gallery) };
                self.gathered(*found);
            }
            Event::Timer(FILM) => self.show_frame(win),
            Event::Timer(HUSH) => {
                win.stop_timer(HUSH);
                self.said.clear();
            }
            Event::Timer(NEXT) if self.plays => self.step(win, 1),
            Event::Timer(SLEEP) => {
                win.stop_timer(SLEEP);
                self.awake = self.full.is_none();
            }
            Event::Move(x, y) => {
                if (x, y) != self.mouse {
                    self.wake(win);
                }
                if self.slides {
                    self.slide(x);
                } else if let (Some(from), Some(all)) = (self.rail, &self.all) {
                    let (w, h) = win.size();
                    let plan = all.plan(w);
                    self.scroll.go((self.scroll.goal() + (y - from) * (plan.height + gallery::EDGE) / (h - HEADER)).clamp(0.0, Self::most(&plan, h)));
                    self.scroll.arrive();
                    self.rail = Some(y);
                } else if let Some((from_x, from_y)) = self.drags.filter(|_| key_down(VK_LBUTTON) || key_down(VK_MBUTTON)) {
                    self.place.pan((x - from_x) * win.scale(), (y - from_y) * win.scale());
                    self.drags = Some((x, y));
                }
                self.mouse = (x, y);
                self.over = self.at(x, y);
            }
            Event::Leave => (self.over, self.mouse) = (None, (-1.0, -1.0)),
            Event::Double(x, y) if self.at(x, y).is_none() && y > HEADER && !self.shows_all => {
                let around = self.from_middle(win, (x, y));
                self.toggle_fit(around);
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => match self.at(x, y) {
                Some(hot) => self.press(win, hot, x),
                None if self.shows_all => {}
                None => {
                    self.drags = Some((x, y));
                    win.capture(true);
                }
            },
            Event::Down(Button::Middle, x, y) if !self.shows_all => {
                self.drags = Some((x, y));
                win.capture(true);
            }
            Event::Up(Button::Left | Button::Middle, ..) => {
                (self.drags, self.slides, self.rail) = (None, false, None);
                win.capture(false);
            }
            Event::Up(Button::Right, x, y) => match (self.shows_all, self.at(x, y)) {
                (true, Some(Hot::Tile(at))) => {
                    self.folder.at = at;
                    self.menu(win, win.screen(x, y));
                }
                (true, _) => {}
                _ => self.menu(win, win.screen(x, y)),
            },
            Event::Down(Button::Back, ..) if self.all.is_some() && !self.shows_all => self.show_all(win),
            Event::Down(Button::Back, ..) if !self.shows_all => self.step(win, -1),
            Event::Down(Button::Forward, ..) if !self.shows_all => self.step(win, 1),
            Event::Wheel(by) if self.shows_all => {
                let (w, h) = win.size();
                let most = self.all.as_ref().map_or(0.0, |all| Self::most(&all.plan(w), h));
                self.scroll.wheel(-by * 130.0, most);
            }
            Event::Wheel(by) if key_down(VK_CONTROL) || matches!(self.over, Some(Hot::Thumb(_))) => self.step(win, if by > 0.0 { -1 } else { 1 }),
            Event::Wheel(by) => {
                let around = self.from_middle(win, self.mouse);
                self.place.zoom(self.place.to.zoom * 1.25f32.powf(by), around);
            }
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Dropped(files) => {
                let paths = kit::menu::dropped(files);
                self.open(win, paths);
                win.focus();
            }
            // Something may have been added or deleted meanwhile.
            Event::Active(true) => {
                if self.all.is_some() {
                    self.gather(win);
                } else if let Some(path) = self.folder.now().filter(|_| self.folder.files.len() > 1).cloned() {
                    self.list(win, vec![path]);
                }
            }
            Event::Shown(false) => {
                self.kept.clear();
                return kit::window::trim_memory();
            }
            Event::Resized if self.full.is_none() && !win.maximised() && !win.minimised() => {
                let (w, h) = win.size();
                self.taste.size = (w as i32, h as i32);
            }
            Event::Close => {
                let _ = std::fs::write(Taste::file(), self.taste.write());
                kit::window::quit();
            }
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
            Some(Hot::Head) => Hit::Drag,
            None if y < HEADER && self.full.is_none() => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        match () {
            _ if !self.awake => Pointer::Hidden,
            _ if self.over.is_none() && self.mouse.1 > HEADER && !self.shows_all && self.place.is_larger() => Pointer::Hand,
            _ => Pointer::Arrow,
        }
    }

    fn least(&self) -> (i32, i32) {
        (560, 400)
    }
}

impl Photos {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let is_full = self.full.is_some();
        self.hot.clear();
        c.clear(if is_full { rgb(0) } else { theme::sheet() });
        if self.shows_all {
            return self.draw_all(c, w, h, dt);
        }
        let stage = self.stage(w, h);
        let room = c.grow(stage);
        self.place.room(room.w, room.h);
        let speed = if self.plays { 0.9 } else { 0.16 };
        let mut moving = self.place.step(dt) | self.strip.step(dt, 0.3, 1.0) | self.fade.step(dt, speed, 1.0) | self.thumbs.collect();
        if self.fade.x > 0.995 {
            if let Some((old, _)) = self.before.take() {
                self.keep(old);
            }
        }
        self.draw_picture(c, room);
        self.draw_problem(c, stage);
        self.draw_arrows(c, stage);
        if is_full {
            if self.awake {
                self.round_button(c, (w - 34.0, 34.0), "\u{E73F}", Hot::Full);
            }
        } else {
            self.header(c, w);
            self.bar(c, w, h);
            if self.has_strip() {
                self.draw_strip(c, Rect::new(0.0, h - BAR - STRIP, w, STRIP));
            }
        }
        self.draw_said(c, stage);
        moving |= self.thumbs.is_waiting();
        moving
    }

    fn draw_picture(&self, c: &mut Canvas, room: Rect) {
        let area = Area { x: room.x as i32, y: room.y as i32, w: room.w as i32, h: room.h as i32 };
        let fade = self.fade.x.clamp(0.0, 1.0);
        let look = |picture: &Picture, opacity| Look { opacity, is_clear: picture.is_clear, is_dark: theme::is_dark() };
        if let Some((old, spot)) = self.before.as_ref().filter(|_| fade < 1.0) {
            paint::draw(&mut c.rows(), area, &old.levels, *spot, &look(old, 1.0 - fade));
        }
        if let Some(shown) = &self.shown {
            paint::draw(&mut c.rows(), area, &shown.levels, self.place.now(), &look(shown, fade));
        }
    }

    fn draw_problem(&mut self, c: &mut Canvas, stage: Rect) {
        let (x, y) = stage.centre();
        let words = match &self.problem {
            Some(problem) => problem.clone(),
            None if self.folder.files.is_empty() && self.asked.is_empty() => "No picture here".into(),
            None => return,
        };
        self.text.draw(c, "\u{EB9F}", Style::icon(40.0), (x, y - 26.0), Align::Centre, theme::faint());
        let words = self.text.fit(&words, PLAIN, stage.w - 60.0);
        self.text.draw(c, &words, PLAIN, (x, y + 22.0), Align::Centre, theme::muted());
    }

    fn draw_arrows(&mut self, c: &mut Canvas, stage: Rect) {
        if self.folder.files.len() < 2 || !self.awake || !stage.has(self.mouse.0, self.mouse.1) || self.drags.is_some() {
            return;
        }
        let y = stage.centre().1;
        if self.mouse.0 < REACH {
            self.round_button(c, (36.0, y), "\u{E76B}", Hot::Back);
        } else if self.mouse.0 > stage.w - REACH {
            self.round_button(c, (stage.w - 36.0, y), "\u{E76C}", Hot::Forward);
        }
    }

    /// One that lies on the picture.
    fn round_button(&mut self, c: &mut Canvas, (x, y): (f32, f32), glyph: &str, hot: Hot) {
        let area = Rect::around(x, y, 42.0, 42.0);
        c.fill(area, 21.0, rgba(0x101012, if self.over == Some(hot) { 225 } else { 150 }));
        self.text.draw(c, glyph, Style::icon(15.0), (x, y), Align::Centre, theme::WHITE);
        self.hot.push((area, hot));
    }

    fn icon_button(&mut self, c: &mut Canvas, (x, y): (f32, f32), glyph: &str, size: f32, hot: Hot, on: bool) {
        let area = Rect::around(x, y, 32.0, 32.0);
        if on && self.over == Some(hot) {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, if on { theme::ink() } else { theme::faint() });
        if on {
            self.hot.push((area, hot));
        }
    }

    fn window_buttons(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        self.icon_button(c, (w - 28.0, y), "\u{E8BB}", 10.5, Hot::Close, true);
        self.icon_button(c, (w - 62.0, y), if self.maximised { "\u{E923}" } else { "\u{E922}" }, 10.5, Hot::Maximise, true);
        self.icon_button(c, (w - 96.0, y), "\u{E921}", 10.5, Hot::Minimise, true);
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0;
        self.window_buttons(c, w);
        let (is_shown, is_there) = (self.shown.is_some(), self.folder.now().is_some());
        let tools = [("\u{E712}", Hot::More, is_there), ("\u{E74D}", Hot::Delete, is_there), ("\u{E749}", Hot::Print, is_shown), ("\u{E70F}", Hot::Edit, is_there), ("\u{E7AD}", Hot::Turn, is_shown)];
        let mut x = w - 146.0;
        for (glyph, hot, on) in tools {
            self.icon_button(c, (x, y), glyph, 14.5, hot, on);
            x -= 36.0;
        }
        let count = self.folder.files.len();
        let place = if count > 1 { format!("{} of {count}", self.folder.at + 1) } else { String::new() };
        let mut left = 20.0;
        if self.all.is_some() {
            self.icon_button(c, (26.0, y), "\u{E72B}", 13.0, Hot::All, true);
            left = 52.0;
        }
        let room = (x - left - self.text.width(&place, PLAIN) - 24.0).max(20.0);
        let name = self.folder.now().map_or("Photos".into(), |path| name_of(path));
        let name = self.text.fit(&name, STRONG, room);
        let after = left + self.text.width(&name, STRONG);
        self.text.draw(c, &name, STRONG, (left, y - 0.5), Align::Left, theme::ink());
        self.text.draw(c, &place, PLAIN, (after + 12.0, y), Align::Left, theme::muted());
    }

    fn bar(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let y = h - BAR / 2.0;
        self.icon_button(c, (w - 28.0, y), "\u{E740}", 13.0, Hot::Full, true);
        self.icon_button(c, (w - 62.0, y), "\u{E8B9}", 14.0, Hot::Strip, self.folder.files.len() > 1);
        let Some(shown) = &self.shown else { return };
        let (pw, ph) = shown.size();
        let day = kit::date(shown.changed);
        let about = format!("{pw} × {ph}      {}      {day}", kit::amount(shown.bytes));
        let spot = self.place.now();
        let percent = format!("{:.0}%", spot.zoom * 100.0);
        self.text.draw(c, &percent, PLAIN, (w - 92.0, y), Align::Right, theme::muted());
        self.icon_button(c, (w - 150.0, y), "\u{E710}", 11.0, Hot::Larger, true);
        let slider = Rect::new(w - 292.0, y - 12.0, 126.0, 24.0);
        let fit = self.place.fitting();
        let t = ((spot.zoom / fit).ln() / (SLIDER_MOST.max(fit * 1.01) / fit).ln()).clamp(0.0, 1.0);
        let (left, long) = (slider.x + 8.0, slider.w - 16.0);
        c.fill(Rect::new(left, y - 1.5, long, 3.0), 1.5, theme::shade(40));
        c.fill(Rect::new(left, y - 1.5, long * t, 3.0), 1.5, theme::accent());
        let knob = if self.over == Some(Hot::Slider) || self.slides { 13.0 } else { 11.0 };
        c.fill(Rect::around(left + long * t, y, knob, knob), knob / 2.0, theme::pick(theme::accent(), theme::WHITE));
        self.hot.push((slider, Hot::Slider));
        self.icon_button(c, (w - 308.0, y), "\u{E738}", 11.0, Hot::Smaller, true);
        self.icon_button(c, (w - 344.0, y), "\u{E9A6}", 14.0, Hot::Fit, true);
        let mut room = w - 370.0 - 20.0;
        if self.turned > 0 && self.shown.as_ref().is_some_and(|shown| shown.film.is_none() && kpaint::files::can_write(&shown.path)) {
            let wide = self.text.width("Save it turned", PLAIN) + 24.0;
            let area = Rect::new(w - 370.0 - wide, y - 14.0, wide, 28.0);
            c.fill(area, 9.0, if self.over == Some(Hot::Keep) { theme::press() } else { theme::hover() });
            self.text.draw(c, "Save it turned", PLAIN, (area.centre().0, y - 0.5), Align::Centre, theme::ink());
            self.hot.push((area, Hot::Keep));
            room -= wide + 12.0;
        }
        self.text.draw_fit(c, &about, PLAIN, (20.0, y), room, theme::muted());
    }

    fn draw_strip(&mut self, c: &mut Canvas, area: Rect) {
        const NEAR: usize = 40;
        let (middle, y) = (area.w / 2.0, area.y + area.h / 2.0);
        let reach = (middle / STEP) as usize + 2;
        let at = self.strip.x.max(0.0);
        let (first, last) = ((at as usize).saturating_sub(reach), (at as usize + reach).min(self.folder.files.len()));
        let name = |path: &PathBuf| format!("{}{}", kit::shelf::FILE, path.display());
        // Of a long folder only those nearby stay in memory.
        let near: Vec<String> = self.folder.files[first.saturating_sub(NEAR)..(last + NEAR).min(self.folder.files.len())].iter().map(name).collect();
        self.thumbs.keep(&near);
        for i in first..last {
            let is_now = i == self.folder.at;
            let side = if is_now { THUMB + 6.0 } else { THUMB };
            let frame = Rect::around(middle + (i as f32 - at) * STEP, y, side, side);
            if frame.right() < 0.0 || frame.x > area.w {
                continue;
            }
            let is_over = self.over == Some(Hot::Thumb(i));
            match self.thumbs.get(&name(&self.folder.files[i])) {
                Icon::Ready(thumb) => c.cover(thumb, frame, 7.0, if is_now || is_over { 1.0 } else { 0.62 }),
                _ => c.fill(frame, 7.0, theme::side()),
            }
            if is_now {
                c.stroke(frame, 7.0, 2.0, theme::accent());
            }
            self.hot.push((frame, Hot::Thumb(i)));
        }
    }

    fn draw_all(&mut self, c: &mut Canvas, w: f32, h: f32, dt: f32) -> bool {
        let Some(all) = self.all.take() else { return false };
        let plan = all.plan(w);
        let most = Self::most(&plan, h);
        let mut moving = self.scroll.step(dt, most) | self.tiles.collect();
        let (top, room) = (self.scroll.x(), h - HEADER);
        let name = |at: usize| format!("{}{}", kit::shelf::FILE, all.files[at].display());
        let near = all.seen(&plan, top - room, top + room * 2.0);
        self.tiles.keep(&near.map(name).collect::<Vec<_>>());
        for (month, y) in all.months.iter().zip(&plan.tops) {
            let y = HEADER + y - top + gallery::TITLE / 2.0 + 2.0;
            if y > HEADER - 20.0 && y < h + 20.0 {
                self.text.draw(c, &month.name, STRONG, (gallery::EDGE, y), Align::Left, theme::ink());
                let count = (month.to - month.from).to_string();
                let after = gallery::EDGE + self.text.width(&month.name, STRONG) + 10.0;
                self.text.draw(c, &count, PLAIN, (after, y + 0.5), Align::Left, theme::muted());
            }
        }
        for at in all.seen(&plan, top, top + room) {
            let Some((x, y)) = all.spot(&plan, at) else { continue };
            let frame = Rect::new(x, HEADER + y - top, plan.side, plan.side);
            let is_over = self.over == Some(Hot::Tile(at));
            match self.tiles.get(&name(at)) {
                Icon::Ready(tile) => c.cover(tile, frame, 8.0, if is_over { 0.86 } else { 1.0 }),
                Icon::Coming => c.fill(frame, 8.0, theme::side()),
                Icon::Missing => {
                    c.fill(frame, 8.0, theme::side());
                    self.text.draw(c, "\u{EB9F}", Style::icon(24.0), frame.centre(), Align::Centre, theme::faint());
                }
            }
            if at == self.folder.at {
                c.stroke(frame, 8.0, 2.5, theme::accent());
            }
            self.hot.push((frame, Hot::Tile(at)));
        }
        if all.files.is_empty() {
            self.text.draw(c, "\u{EB9F}", Style::icon(40.0), (w / 2.0, h / 2.0 - 26.0), Align::Centre, theme::faint());
            self.text.draw(c, "There is nothing in your Pictures folder yet", PLAIN, (w / 2.0, h / 2.0 + 22.0), Align::Centre, theme::muted());
        }
        if most > 0.0 {
            let long = (room * room / (plan.height + gallery::EDGE)).max(36.0);
            let y = HEADER + (top / most).clamp(0.0, 1.0) * (room - long - 8.0) + 4.0;
            let is_held = self.over == Some(Hot::Rail) || self.rail.is_some();
            let wide = if is_held { 6.0 } else { 4.0 };
            c.fill(Rect::new(w - 5.0 - wide / 2.0, y, wide, long), wide / 2.0, theme::shade(if is_held { 110 } else { 60 }));
            self.hot.push((Rect::new(w - 13.0, y, 13.0, long), Hot::Rail));
        }
        // What scrolled under the header is covered by it.
        c.fill(Rect::new(0.0, 0.0, w, HEADER), 0.0, theme::sheet());
        self.hot.push((Rect::new(0.0, 0.0, w, HEADER), Hot::Head));
        self.window_buttons(c, w);
        self.icon_button(c, (w - 146.0, HEADER / 2.0), "\u{E838}", 14.5, Hot::Open, true);
        self.text.draw(c, "Photos", STRONG, (gallery::EDGE, HEADER / 2.0 - 0.5), Align::Left, theme::ink());
        self.all = Some(all);
        self.draw_said(c, Rect::new(0.0, HEADER, w, room));
        moving |= self.tiles.is_waiting();
        moving
    }

    fn draw_said(&mut self, c: &mut Canvas, stage: Rect) {
        if self.said.is_empty() {
            return;
        }
        let wide = self.text.width(&self.said, PLAIN) + 32.0;
        let area = Rect::around(stage.centre().0, stage.bottom() - 34.0, wide, 34.0);
        c.fill(area, 17.0, rgba(0x101012, 225));
        self.text.draw(c, &self.said, PLAIN, (area.centre().0, area.centre().1 - 0.5), Align::Centre, theme::WHITE);
    }
}

/// `--shot PICTURE plain|zoom|turn OUT`, or `--shot FOLDER all OUT`: draws the window without showing it.
pub fn shot(path: &Path, state: &str, out: &str) {
    kit::settings::Settings::load();
    let win = Win { hwnd: HWND::default() };
    let mut photos = Photos::new(Taste::parse(""), Vec::new());
    let path = &std::path::absolute(path).unwrap_or_default();
    photos.folder = Folder::of(&[path.into()], is_picture);
    photos.strip.jump(photos.folder.at as f32);
    if state == "all" {
        (photos.shows_all, photos.all) = (true, Some(Gallery::default()));
        photos.gathered(Gallery::of(path));
    } else {
        match Picture::read(path) {
            Ok(picture) => photos.present(win, picture),
            Err(problem) => photos.problem = Some(problem),
        }
    }
    let mut canvas = Canvas::new(1100, 760);
    photos.draw(&mut canvas, 0.0);
    match state {
        "zoom" => photos.place.zoom(6.0, (120.0, 40.0)),
        "turn" => {
            photos.turned = 1;
            photos.shown.iter_mut().for_each(Picture::turn_once);
            photos.shown.iter().for_each(|shown| photos.place.show(shown.size()));
        }
        _ => {}
    }
    photos.mouse = (1060.0, 400.0);
    let start = std::time::Instant::now();
    while photos.draw(&mut canvas, 1.0 / 60.0) && start.elapsed().as_secs() < 8 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let _ = canvas.save(out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taste_is_remembered() {
        let taste = Taste { size: (900, 640), strip: false };
        assert_eq!(Taste::parse(&taste.write()), taste);
        assert_eq!(Taste::parse("7 nonsense"), Taste { size: (560, 760), strip: true });
        assert!(crate::place::MOST > SLIDER_MOST);
    }

    #[test]
    fn deeds_have_a_number_each() {
        let numbers: Vec<u32> = DEEDS.iter().map(|deed| *deed as u32).collect();
        assert_eq!(numbers, (1..=11).collect::<Vec<_>>());
    }

    /// `cargo test --profile fast -p kview frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn frame_cost() {
        let mut photos = Photos::new(Taste::parse(""), Vec::new());
        photos.folder = Folder::of(&[r"C:\Windows\Web\Screen\img100.jpg".into()], is_picture);
        photos.present(Win { hwnd: HWND::default() }, Picture::read(Path::new(r"C:\Windows\Web\Screen\img100.jpg")).unwrap());
        let mut canvas = Canvas::new(1100, 760);
        while photos.draw(&mut canvas, 0.1) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let start = std::time::Instant::now();
        (0..200).for_each(|_| _ = photos.draw(&mut canvas, 0.0));
        println!("a frame: {:?}", start.elapsed() / 200);
    }
}
