//! The window: what happens in it. How it looks is in `look`.

use crate::files::{self, is_film, is_song};
use crate::look::{Layers, HEADER};
use crate::native::{self, Engine};
use crate::news::{News, NEWS};
use crate::queue::{Again, Queue};
use crate::stops::Stops;
use crate::tags::{self, Reader, Tags, TOLD};
use crate::words::{self, Line};
use kit::awake::Awake;
use kit::folder::{self, Folder};
use kit::input::Input;
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{Button, Canvas, Event, Hit, Rect, Scroll, Shelf, Spring, Text, View, Win};
use kpick::files::Wish;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_Music, FOLDERID_Videos};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 1;
/// Before files that shall only be added to what is played.
pub const ADD: &str = "+";
const LISTED: u32 = WM_APP + 2;
const GATHERED: u32 = WM_APP + 3;

const TICK: usize = 1;
const REST: usize = 2;
const HUSH: usize = 3;
const CLICK: usize = 4;
const CUE: usize = 5;
const SKIP: usize = 6;

pub const SPEEDS: [f32; 8] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// Files that are opened together reach the window one after the other.
const TOGETHER: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    /// What is played.
    Now,
    Songs,
    Films,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wanted {
    /// Those that lie beside a film, but not the ones inside it.
    Usual,
    Always,
    Never,
}

/// What is remembered of the window.
#[derive(Clone, PartialEq, Debug)]
pub struct Taste {
    pub size: (i32, i32),
    pub volume: f32,
    pub list: bool,
    pub mixes: bool,
    pub again: Again,
    pub words: Wanted,
    pub films: bool,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("player.txt")
    }

    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(Self::file()).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Self {
        let words: Vec<&str> = text.split_whitespace().collect();
        let number = |at: usize, usual: i32, least: i32, most: i32| words.get(at).and_then(|word| word.parse().ok()).unwrap_or(usual).clamp(least, most);
        let has = |word: &str| words.iter().skip(3).any(|other| *other == word);
        Self {
            size: (number(0, 1080, 460, 16_000), number(1, 700, 340, 16_000)),
            volume: number(2, 80, 0, 100) as f32 / 100.0,
            list: has("list"),
            mixes: has("mixed"),
            again: if has("one") { Again::One } else if has("all") { Again::All } else { Again::Never },
            words: if has("words") { Wanted::Always } else if has("silent") { Wanted::Never } else { Wanted::Usual },
            films: has("films"),
        }
    }

    fn write(&self) -> String {
        let again = [("one", self.again == Again::One), ("all", self.again == Again::All)];
        let words = [("words", self.words == Wanted::Always), ("silent", self.words == Wanted::Never)];
        let rest = [("list", self.list), ("mixed", self.mixes), ("films", self.films)];
        let on: String = again.iter().chain(&words).chain(&rest).filter(|(_, on)| *on).map(|(word, _)| format!(" {word}")).collect();
        format!("{} {} {}{on}", self.size.0, self.size.1, (self.volume * 100.0).round())
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Hot {
    Close,
    Minimise,
    Maximise,
    /// Back to all songs or films.
    All,
    Songs,
    Films,
    Open,
    Search,
    Play,
    Back,
    Next,
    Earlier,
    Later,
    Mix,
    Again,
    Mute,
    Volume,
    Seek,
    Words,
    Speed,
    More,
    List,
    Full,
    /// To what is played.
    Now,
    /// One in the list beside it.
    Entry(usize),
    /// One of all songs or films.
    Tile(usize),
    Rail,
    /// Moves the window.
    Head,
    /// Holds what lies under it back from the mouse.
    Nothing,
}

#[derive(Clone, Copy)]
enum Deed {
    Open = 1,
    Mix,
    Shorten,
    Folder,
    About,
    Play,
    Add,
}

const NO_WORDS: u32 = 90;
const PICK_WORDS: u32 = 91;
const SPEED: u32 = 100;
const AGAIN: u32 = 150;
const SOUND: u32 = 200;
const TRACK: u32 = 300;
const FILE: u32 = 400;

/// What is open.
#[derive(Default)]
pub struct Now {
    pub path: PathBuf,
    pub is_film: bool,
    pub is_open: bool,
    pub has_ended: bool,
    /// Files with words for it, and which of them is shown.
    pub files: Vec<PathBuf>,
    pub file: Option<usize>,
    pub lines: Vec<Line>,
    pub track: Option<u32>,
    pub said: String,
}

pub struct Player {
    pub taste: Taste,
    pub text: Text,
    asked: Vec<PathBuf>,
    /// What was opened together, and when the last of it came.
    given: Vec<PathBuf>,
    came: Instant,
    pub page: Page,
    /// There is a way back from what is played.
    pub from_all: bool,
    pub engine: Option<Engine>,
    pub now: Option<Now>,
    /// Where it stands, how long it is, and whether it plays, if there is no engine to ask.
    pub posed: (Duration, Duration, bool),
    pub queue: Queue,
    pub tags: HashMap<PathBuf, Tags>,
    reader: Option<Reader>,
    stops: Stops,
    pub problem: Option<&'static str>,
    failures: usize,
    pub speed: f32,
    pub is_mute: bool,
    pub songs: Vec<PathBuf>,
    pub films: Vec<PathBuf>,
    pub has_gathered: bool,
    /// Those that fit what is searched for.
    pub shown: Vec<PathBuf>,
    pub choice: usize,
    pub search: Input,
    pub frames: Shelf,
    pub covers: Shelf,
    pub wash: Option<(PathBuf, Vec<u32>)>,
    pub scroll: Scroll,
    pub side_scroll: Scroll,
    /// How far each of them goes, as drawn last.
    pub most: f32,
    pub side_most: f32,
    /// Pixels that one pixel of the bar beside them stands for.
    pub rail_step: f32,
    rail: Option<f32>,
    pub hot: Vec<(Rect, Hot)>,
    pub over: Option<Hot>,
    pub mouse: (f32, f32),
    /// Where the time or the volume is being pulled to.
    pub pulls: Option<(Hot, f32)>,
    /// It is on its way to another place, and where it shall go after that.
    sought: bool,
    then: Option<Duration>,
    /// Where the film was pressed.
    pressed: Option<(f32, f32)>,
    pub layers: Option<Layers>,
    pub note: String,
    pub shade: Spring,
    pub awake: bool,
    pub full: Option<kit::window::Before>,
    pub maximised: bool,
    ticks: Option<u32>,
}

impl Player {
    pub fn new(taste: Taste, asked: Vec<PathBuf>) -> Self {
        Self {
            page: if taste.films { Page::Films } else { Page::Songs },
            taste,
            text: Text::new(),
            asked,
            given: Vec::new(),
            came: Instant::now(),
            from_all: false,
            engine: None,
            now: None,
            posed: Default::default(),
            queue: Queue::default(),
            tags: HashMap::new(),
            reader: None,
            stops: Stops::default(),
            problem: None,
            failures: 0,
            speed: 1.0,
            is_mute: false,
            songs: Vec::new(),
            films: Vec::new(),
            has_gathered: false,
            shown: Vec::new(),
            choice: usize::MAX,
            search: Input::new("", 0),
            frames: Shelf::new(280),
            covers: Shelf::new(420),
            wash: None,
            scroll: Scroll::default(),
            side_scroll: Scroll::default(),
            most: 0.0,
            side_most: 0.0,
            rail_step: 1.0,
            rail: None,
            hot: Vec::new(),
            over: None,
            mouse: (-1.0, -1.0),
            pulls: None,
            sought: false,
            then: None,
            pressed: None,
            layers: None,
            note: String::new(),
            shade: Spring::at(1.0),
            awake: true,
            full: None,
            maximised: false,
            ticks: None,
        }
    }

    // ---- what is played ----

    /// Where it stands, how long it is, and whether it plays.
    pub fn moment(&self) -> (Duration, Duration, bool) {
        let (at, length, plays) = self.engine.as_ref().filter(|_| self.now.is_some()).map_or(self.posed, |engine| (engine.at(), engine.length(), engine.is_playing()));
        match self.pulls {
            Some((Hot::Seek, part)) => (length.mul_f32(part), length, plays),
            _ => (self.then.unwrap_or(at), length, plays),
        }
    }

    pub fn is_film(&self) -> bool {
        self.now.as_ref().is_some_and(|now| now.is_film)
    }

    /// The film is on the screen.
    pub fn shows_film(&self) -> bool {
        self.page == Page::Now && self.is_film() && self.problem.is_none()
    }

    pub fn tags_of(&self, path: &Path) -> Tags {
        let mut tags = self.tags.get(path).cloned().unwrap_or_default();
        // The names that films have inside are rarely what somebody would call them.
        if tags.title.is_empty() || !is_song(path) {
            tags.title = tags::name_of(path);
        }
        tags
    }

    fn want_tags(&self, paths: Vec<PathBuf>) {
        let missing: Vec<PathBuf> = paths.into_iter().filter(|path| !self.tags.contains_key(path) && !files::is_far(path)).collect();
        if let Some(reader) = self.reader.as_ref().filter(|_| !missing.is_empty()) {
            reader.want(missing);
        }
    }

    fn open(&mut self, win: Win, paths: Vec<PathBuf>) {
        let paths = files::unrolled(paths);
        let list = match &paths[..] {
            [folder] if folder.is_dir() => Folder::of(&paths, files::is_ours),
            _ => Folder { files: paths.iter().filter(|path| files::is_far(path) || path.is_file()).cloned().collect(), at: 0 },
        };
        (self.given, self.came) = (list.files.clone(), Instant::now());
        self.from_all = false;
        self.queue.set(list, self.taste.mixes);
        self.page = Page::Now;
        self.failures = 0;
        if self.queue.now().is_none() {
            self.shut();
            self.problem = Some("This file is not there any more");
            return;
        }
        self.go(win, 0);
        self.want_tags(self.queue.list.files.clone());
        // The rest of the folder is listed while it already plays.
        if let [one] = &self.given[..] {
            if !files::is_far(one) {
                self.list(win, one.clone());
            }
        }
    }

    fn list(&self, win: Win, path: PathBuf) {
        let (window, kind): (isize, fn(&Path) -> bool) = (win.hwnd.0 as isize, if is_song(&path) { is_song } else { is_film });
        std::thread::spawn(move || {
            let found = Box::into_raw(Box::new(Folder::of(&[path], kind)));
            // Nobody takes it if the window is gone, and then the program is, too.
            Win { hwnd: HWND(window as *mut _) }.post(LISTED, 0, found as isize);
        });
    }

    fn listed(&mut self, found: Folder) {
        if self.given.len() == 1 && self.queue.now() == self.given.first() {
            self.queue.follow(found);
            self.want_tags(self.queue.list.files.clone());
            self.introduce();
        }
    }

    /// Another copy of this program was started with these.
    fn handed(&mut self, win: Win, text: &str) {
        let adds = text.lines().next() == Some(ADD);
        let paths: Vec<PathBuf> = text.lines().skip(adds as usize).map(PathBuf::from).collect();
        if paths.is_empty() {
            win.focus();
            return;
        }
        // The window has only just been made.
        if self.reader.is_none() {
            self.asked.extend(paths);
            return;
        }
        let is_together = self.came.elapsed() < TOGETHER && !self.given.is_empty();
        if is_together || adds && self.now.is_some() {
            let paths = files::unrolled(paths);
            // So far it stood for its whole folder.
            if is_together && self.given.len() == 1 {
                self.queue.set(Folder { files: self.given.clone(), at: 0 }, self.taste.mixes);
            }
            self.given.extend(paths.iter().cloned());
            self.came = Instant::now();
            self.want_tags(paths.clone());
            self.queue.add(paths);
            self.introduce();
            return;
        }
        self.open(win, paths);
        win.focus();
    }

    fn go(&mut self, win: Win, at: usize) {
        self.leave();
        self.queue.list.at = at;
        let Some(path) = self.queue.now().cloned() else { return };
        self.problem = None;
        self.speed = 1.0;
        (self.sought, self.then) = (false, None);
        [CUE, SKIP].iter().for_each(|timer| win.stop_timer(*timer));
        if self.engine.is_none() {
            self.engine = Engine::new(win).ok();
        }
        let is_film = !is_song(&path) && !files::is_far(&path);
        self.now = Some(Now { path: path.clone(), is_film, ..Now::default() });
        self.want_tags(vec![path.clone()]);
        let volume = if self.is_mute { 0.0 } else { self.taste.volume };
        let opened = self.engine.as_mut().map(|engine| engine.open(&path));
        match (&self.engine, opened) {
            (Some(engine), Some(Ok(()))) => {
                engine.set_volume(volume);
                engine.play();
            }
            (Some(_), _) => self.failed(win),
            (None, _) => self.problem = Some(native::WITHOUT),
        }
        self.introduce();
        self.follow_list();
        self.name(win);
        self.wake(win);
    }

    fn name(&mut self, win: Win) {
        let title = self.now.as_ref().map(|now| self.tags_of(&now.path).title);
        win.title(&title.map_or("Player".into(), |title| format!("{title} - Player")));
    }

    /// Tells the bar and the media keys about it.
    fn introduce(&self) {
        if let (Some(engine), Some(now)) = (&self.engine, &self.now) {
            engine.introduce(&self.tags_of(&now.path), now.is_film, self.queue.len() > 1);
        }
    }

    fn leave(&mut self) {
        if let Some(now) = self.now.as_ref().filter(|now| now.is_open && now.is_film) {
            let (at, length, _) = self.moment();
            self.stops.keep(&now.path, at, length);
        }
    }

    /// Lets go of what is open.
    fn shut(&mut self) {
        self.leave();
        self.now = None;
        (self.pulls, self.then, self.sought) = (None, None, false);
        self.engine.iter_mut().for_each(Engine::close);
    }

    fn failed(&mut self, win: Win) {
        self.problem = self.now.as_ref().map(|now| if files::is_far(&now.path) { "Nothing answers there" } else { native::why(&now.path) });
        self.failures += 1;
        // One bad song must not end the evening.
        if self.queue.len() > 1 && self.failures < 5 && !self.is_film() {
            win.timer(SKIP, 2500, 100);
        }
    }

    fn news(&mut self, win: Win, news: News) {
        let Some(engine) = &self.engine else { return };
        let Some(now) = &mut self.now else { return };
        match news {
            News::Opened => {
                now.is_open = true;
                self.failures = 0;
                now.is_film = engine.size().is_some();
                now.files = if now.is_film { words::beside(&now.path) } else { Vec::new() };
                let (path, is_film, length) = (now.path.clone(), now.is_film, engine.length());
                // Not every kind of file says it by itself.
                let tags = self.tags.entry(path.clone()).or_default();
                if tags.length.is_zero() {
                    tags.length = length;
                }
                if is_film {
                    self.usual_words(win);
                    if let Some(stop) = self.stops.of(&path) {
                        self.seek(stop);
                        self.say(win, &format!("Goes on at {}. Home starts it over.", clock(stop)));
                    }
                }
                self.introduce();
            }
            News::Size => now.is_film |= engine.size().is_some(),
            News::State => {
                let plays = engine.is_playing();
                now.has_ended &= !plays;
                kit::awake::stay("Player", if !plays { Awake::Nothing } else if now.is_film { Awake::Screen } else { Awake::Pc });
                self.speak(win);
                self.wake(win);
            }
            News::Ended => {
                now.has_ended = true;
                // A film ends, unless several were opened together.
                let goes_on = !now.is_film || self.given.len() > 1 || self.taste.again != Again::Never;
                match self.queue.after(self.taste.again).filter(|_| goes_on) {
                    Some(at) => self.go(win, at),
                    None => {
                        kit::awake::stay("Player", Awake::Nothing);
                        self.leave();
                        self.wake(win);
                    }
                }
            }
            News::Failed => self.failed(win),
            News::There => {
                self.sought = false;
                if let Some(then) = self.then.take() {
                    self.seek(then);
                }
                self.speak(win);
            }
            News::Said => {
                if now.track.is_some() {
                    now.said = engine.said();
                }
            }
            News::Picture => {}
            News::Next => self.step(win, 1),
            News::Back => self.step(win, -1),
        }
    }

    fn toggle(&mut self, win: Win) {
        let Some(engine) = self.engine.as_ref().filter(|_| self.now.is_some()) else { return };
        let has_ended = self.now.as_ref().is_some_and(|now| now.has_ended);
        match () {
            _ if engine.is_playing() && !has_ended => engine.pause(),
            _ => {
                if has_ended {
                    engine.go(Duration::ZERO);
                }
                engine.play();
            }
        }
        self.wake(win);
    }

    fn step(&mut self, win: Win, by: isize) {
        // The first part of a song is there to go back to its start.
        const START: Duration = Duration::from_secs(4);
        if by < 0 && !self.is_film() && self.moment().0 > START {
            return self.seek(Duration::ZERO);
        }
        match self.queue.next(by, true).filter(|_| self.queue.len() > 1) {
            Some(at) => self.go(win, at),
            None => self.seek(Duration::ZERO),
        }
    }

    /// Only one way at a time, as each of them takes the film a moment.
    fn seek(&mut self, at: Duration) {
        let Some(engine) = &self.engine else { return };
        if self.sought {
            self.then = Some(at);
            return;
        }
        self.sought = true;
        engine.go(at);
        if let Some(now) = &mut self.now {
            now.has_ended = false;
        }
    }

    fn jump(&mut self, win: Win, seconds: f32) {
        let (at, length, _) = self.moment();
        if length.is_zero() {
            return;
        }
        let to = if seconds < 0.0 { at.saturating_sub(Duration::from_secs_f32(-seconds)) } else { (at + Duration::from_secs_f32(seconds)).min(length) };
        self.seek(to);
        if !self.awake {
            self.say(win, &format!("{} of {}", clock(to), clock(length)));
        }
    }

    fn set_volume(&mut self, win: Win, volume: f32) {
        self.taste.volume = volume.clamp(0.0, 1.0);
        self.is_mute = false;
        self.engine.iter().for_each(|engine| engine.set_volume(self.taste.volume));
        if !self.awake {
            self.say(win, &format!("Volume {:.0} %", self.taste.volume * 100.0));
        }
    }

    fn mute(&mut self, win: Win) {
        self.is_mute = !self.is_mute;
        let volume = if self.is_mute { 0.0 } else { self.taste.volume };
        self.engine.iter().for_each(|engine| engine.set_volume(volume));
        self.say(win, if self.is_mute { "Muted" } else { "Sound on" });
    }

    fn set_speed(&mut self, win: Win, speed: f32) {
        self.speed = speed;
        self.engine.iter().for_each(|engine| engine.set_speed(speed));
        self.say(win, &format!("Speed {speed}×"));
        self.speak(win);
    }

    fn change_speed(&mut self, win: Win, by: isize) {
        let at = SPEEDS.iter().position(|speed| *speed == self.speed).unwrap_or(3) as isize + by;
        self.set_speed(win, SPEEDS[at.clamp(0, SPEEDS.len() as isize - 1) as usize]);
    }

    fn mix(&mut self) {
        self.taste.mixes = !self.taste.mixes;
        self.queue.mix(self.taste.mixes);
    }

    // ---- what is said ----

    fn usual_words(&mut self, win: Win) {
        let Some(now) = &self.now else { return };
        let inside = self.engine.as_ref().and_then(|engine| engine.words().first().map(|(at, _)| *at));
        match self.taste.words {
            Wanted::Never => {}
            _ if !now.files.is_empty() => self.show_file(win, 0),
            Wanted::Always => self.show_track(inside),
            Wanted::Usual => {}
        }
    }

    fn show_track(&mut self, track: Option<u32>) {
        let (Some(now), Some(engine)) = (&mut self.now, &mut self.engine) else { return };
        (now.file, now.track, now.said) = (None, track, String::new());
        now.lines.clear();
        engine.show_words(track);
    }

    fn show_file(&mut self, win: Win, at: usize) {
        self.show_track(None);
        let Some(now) = &mut self.now else { return };
        now.lines = words::read(&now.files[at]);
        now.file = Some(at);
        self.speak(win);
    }

    fn add_words(&mut self, win: Win, path: PathBuf) {
        let Some(now) = self.now.as_mut().filter(|now| now.is_film) else { return };
        let at = now.files.iter().position(|file| *file == path).unwrap_or_else(|| {
            now.files.push(path);
            now.files.len() - 1
        });
        self.show_file(win, at);
        let is_empty = self.now.as_ref().is_some_and(|now| now.lines.is_empty());
        self.say(win, if is_empty { "There are no subtitles in this file" } else { "Subtitles on" });
    }

    pub fn has_words(&self) -> bool {
        self.now.as_ref().is_some_and(|now| now.file.is_some() || now.track.is_some())
    }

    fn toggle_words(&mut self, win: Win) {
        if self.has_words() {
            self.taste.words = Wanted::Never;
            self.show_track(None);
            return self.say(win, "Subtitles off");
        }
        self.taste.words = Wanted::Always;
        self.usual_words(win);
        self.say(win, if self.has_words() { "Subtitles on" } else { "This film has no subtitles" });
    }

    /// Shows what is said now, if that comes from a file, and wakes up when it changes.
    fn speak(&mut self, win: Win) {
        let (at, _, plays) = self.moment();
        let Some(now) = self.now.as_mut().filter(|now| now.file.is_some()) else { return };
        let (said, change) = words::said(&now.lines, at);
        now.said = said;
        match change.filter(|_| plays) {
            Some(change) => win.timer(CUE, (change.as_secs_f32() * 1000.0 / self.speed) as u32 + 5, 0),
            None => win.stop_timer(CUE),
        }
    }

    // ---- all songs and films ----

    fn show_all(&mut self, win: Win, page: Page) {
        self.fill(win, false);
        if self.is_film() || self.problem.is_some() {
            self.shut();
            self.problem = None;
        }
        self.taste.films = page == Page::Films;
        if self.page != page && self.page != Page::Now {
            self.scroll = Scroll::default();
            self.search.clear();
            self.choice = usize::MAX;
        }
        self.page = page;
        self.awake = true;
        self.name(win);
        self.sift();
        self.gather(win);
    }

    fn gather(&self, win: Win) {
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let all = |which, kind| folder::known(which).map(|folder| folder::all_in(&folder, kind)).unwrap_or_default();
            let mut films = all(&FOLDERID_Videos, is_film);
            films.sort_by(|a, b| b.cmp(a));
            let found = [all(&FOLDERID_Music, is_song), films].map(|all| all.into_iter().map(|(_, path)| path).collect::<Vec<_>>());
            Win { hwnd: HWND(window as *mut _) }.post(GATHERED, 0, Box::into_raw(Box::new(found)) as isize);
        });
    }

    pub fn gathered(&mut self, [songs, films]: [Vec<PathBuf>; 2]) {
        (self.songs, self.films, self.has_gathered) = (songs, films, true);
        let wanted = if self.page == Page::Films { [&self.films, &self.songs] } else { [&self.songs, &self.films] };
        self.want_tags(wanted.into_iter().flatten().cloned().collect());
        self.sift();
    }

    /// Finds what fits the search, songs in the order of their albums.
    pub fn sift(&mut self) {
        let wanted = self.search.text().trim().to_lowercase();
        let all = if self.page == Page::Films { &self.films } else { &self.songs };
        let fits = |path: &&PathBuf| {
            let tags = self.tags_of(path);
            wanted.is_empty() || [&tags.title, &tags.artist, &tags.album].iter().any(|text| text.to_lowercase().contains(&wanted))
        };
        let mut shown: Vec<PathBuf> = all.iter().filter(fits).cloned().collect();
        if self.page != Page::Films {
            shown.sort_by_cached_key(|path| {
                let Tags { title, artist, album, number, .. } = self.tags_of(path);
                (artist.is_empty(), artist.to_lowercase(), album.to_lowercase(), number, title.to_lowercase())
            });
        }
        self.shown = shown;
    }

    fn play_shown(&mut self, win: Win, at: usize) {
        if at >= self.shown.len() {
            return;
        }
        self.queue.set(Folder { files: self.shown.clone(), at }, self.taste.mixes);
        self.given.clear();
        self.failures = 0;
        self.choice = at;
        if self.page == Page::Films {
            (self.page, self.from_all) = (Page::Now, true);
        }
        self.go(win, at);
    }

    /// Brings what is played into sight in the list beside it.
    fn follow_list(&mut self) {
        let (top, room) = (self.queue.list.at as f32 * crate::look::ROW, self.side_scroll.goal());
        let high = self.taste.size.1 as f32 - HEADER - crate::look::LOW;
        self.side_scroll.go(room.min(top).max(top + crate::look::ROW * 2.0 - high).max(0.0));
    }

    // ---- menus ----

    fn menu(&mut self, win: Win, at: POINT) {
        let (has, is_film) = (self.now.is_some(), self.is_film());
        let is_file = self.now.as_ref().is_some_and(|now| !files::is_far(&now.path));
        let mut items = vec![Item::new(Deed::Open as u32, "Open").glyph("\u{E838}").keys("Ctrl+O"), Item::line()];
        if is_film {
            items.push(Item::new(0, "Subtitles").glyph("\u{E7F0}").with(self.words_menu()));
        }
        let sounds = self.engine.as_ref().filter(|_| has).map(Engine::sounds).unwrap_or_default();
        if sounds.len() > 1 {
            let on = self.engine.as_ref().map_or(0, Engine::sound);
            let tracks = sounds.into_iter().enumerate().map(|(i, name)| Item::new(SOUND + i as u32, name).mark(Mark::Dot, i == on)).collect();
            items.push(Item::new(0, "Language").glyph("\u{E774}").with(tracks));
        }
        let speeds = SPEEDS.iter().enumerate().map(|(i, speed)| Item::new(SPEED + i as u32, format!("{speed}×")).mark(Mark::Dot, *speed == self.speed)).collect();
        items.push(Item::new(0, "Speed").glyph("\u{EC4A}").with(speeds));
        let again = [("Off", Again::Never), ("Everything", Again::All), ("Only this", Again::One)];
        let again = again.iter().enumerate().map(|(i, (name, again))| Item::new(AGAIN + i as u32, *name).mark(Mark::Dot, *again == self.taste.again)).collect();
        items.push(Item::new(0, "Repeat").glyph("\u{E8EE}").with(again));
        items.push(Item::new(Deed::Mix as u32, "Shuffle").mark(Mark::Tick, self.taste.mixes));
        items.push(Item::line());
        if cfg!(windows) && is_film && is_file && kit::sibling("ksnip.exe").is_some() {
            items.push(Item::new(Deed::Shorten as u32, "Shorten or convert").glyph("\u{E8C6}"));
        }
        items.push(Item::new(Deed::Folder as u32, "Show in its folder").glyph("\u{E8B7}").off(!is_file));
        items.push(Item::new(Deed::About as u32, "Properties").glyph("\u{E946}").keys("Alt+Enter").off(!is_file));
        self.choose(win, at, items);
    }

    fn words_menu(&self) -> Vec<Item> {
        let Some(now) = &self.now else { return Vec::new() };
        let mut items = vec![Item::new(NO_WORDS, "Off").mark(Mark::Dot, !self.has_words())];
        let inside = self.engine.as_ref().map(Engine::words).unwrap_or_default();
        items.extend(inside.into_iter().map(|(at, name)| Item::new(TRACK + at, name).mark(Mark::Dot, now.track == Some(at))));
        let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        items.extend(now.files.iter().enumerate().map(|(i, file)| Item::new(FILE + i as u32, name(file)).mark(Mark::Dot, now.file == Some(i))));
        items.extend([Item::line(), Item::new(PICK_WORDS, "Choose a file")]);
        items
    }

    fn choose(&mut self, win: Win, at: POINT, items: Vec<Item>) {
        let Some(id) = kit::window::modal(|| popup::show(win, at, items)) else { return };
        let path = self.now.as_ref().map(|now| now.path.clone());
        match id {
            NO_WORDS => {
                self.taste.words = Wanted::Never;
                self.show_track(None);
            }
            PICK_WORDS => self.ask_for_words(win),
            FILE.. => {
                self.taste.words = Wanted::Always;
                self.show_file(win, (id - FILE) as usize);
            }
            TRACK.. => {
                self.taste.words = Wanted::Always;
                self.show_track(Some(id - TRACK));
            }
            SOUND.. => self.engine.iter().for_each(|engine| engine.set_sound((id - SOUND) as usize)),
            AGAIN.. => self.taste.again = [Again::Never, Again::All, Again::One][(id - AGAIN) as usize % 3],
            SPEED.. => self.set_speed(win, SPEEDS[(id - SPEED) as usize % SPEEDS.len()]),
            id if id == Deed::Open as u32 => self.ask_for_files(win),
            id if id == Deed::Mix as u32 => self.mix(),
            id => path.iter().for_each(|path| self.perform(win, id, path)),
        }
    }

    fn perform(&mut self, win: Win, id: u32, path: &Path) {
        match id {
            id if id == Deed::Shorten as u32 => {
                self.engine.iter().for_each(Engine::pause);
                let _ = kit::sibling("ksnip.exe").map(|editor| kit::begin(Command::new(editor).arg("--edit").arg(path)));
            }
            id if id == Deed::Folder as u32 => kit::show_in_folder(path),
            id if id == Deed::About as u32 => native::about(path),
            id if id == Deed::Add as u32 => {
                self.queue.add([path.to_path_buf()]);
                self.introduce();
                self.say(win, "Added to what is played");
            }
            _ => {}
        }
    }

    /// For one in a list.
    fn menu_of(&mut self, win: Win, at: POINT, path: &Path, play: impl FnOnce(&mut Self)) {
        let mut items = vec![Item::new(Deed::Play as u32, "Play").glyph("\u{E768}")];
        if self.page != Page::Now && self.now.is_some() {
            items.push(Item::new(Deed::Add as u32, "Play after the others").glyph("\u{E710}"));
        }
        items.extend([Item::line(), Item::new(Deed::Folder as u32, "Show in its folder").glyph("\u{E8B7}"), Item::new(Deed::About as u32, "Properties").glyph("\u{E946}")]);
        match kit::window::modal(|| popup::show(win, at, items)) {
            Some(id) if id == Deed::Play as u32 => play(self),
            Some(id) => self.perform(win, id, path),
            None => {}
        }
    }

    fn ask_for_files(&mut self, win: Win) {
        let near = self.now.as_ref().map(|now| now.path.clone()).filter(|path| !files::is_far(path));
        let readable = files::readable();
        let wish = Wish { mode: "many", title: "Open", near: near.as_deref(), name: "", types: &[("Films and music", &readable), ("Every file", "*.*")], kind: 0 };
        let paths = kit::window::modal(|| wish.ask(win.hwnd));
        if !paths.is_empty() {
            self.open(win, paths);
        }
    }

    fn ask_for_words(&mut self, win: Win) {
        let near = self.now.as_ref().map(|now| now.path.clone());
        let wish = Wish { mode: "open", title: "Subtitles", near: near.as_deref(), name: "", types: &[("Subtitles", "*.srt;*.vtt"), ("Every file", "*.*")], kind: 0 };
        if let Some(path) = kit::window::modal(|| wish.ask(win.hwnd)).into_iter().next() {
            self.taste.words = Wanted::Always;
            self.add_words(win, path);
        }
    }

    // ---- the window ----

    pub fn say(&mut self, win: Win, what: &str) {
        self.note = what.into();
        win.timer(HUSH, 2200, 100);
    }

    fn fill(&mut self, win: Win, on: bool) {
        match self.full.take() {
            Some(before) if !on => win.leave_screen(&before),
            None if on => self.full = Some(win.fill_screen()),
            before => self.full = before,
        }
        self.wake(win);
    }

    /// Over a film everything goes away when the mouse rests.
    fn wake(&mut self, win: Win) {
        self.awake = true;
        win.timer(REST, 2200, 100);
    }

    fn rest(&mut self, win: Win) {
        win.stop_timer(REST);
        // What lay under the mouse may be gone.
        self.over = self.at(self.mouse.0, self.mouse.1);
        let is_held = self.pulls.is_some() || self.over.is_some_and(|over| over != Hot::Nothing);
        if self.shows_film() && self.moment().2 && !is_held {
            self.awake = false;
        }
    }

    /// The time only needs to move on where somebody can see it.
    fn tick(&mut self, win: Win) {
        let (_, length, plays) = self.moment();
        let is_seen = plays && self.now.is_some() && win.visible() && !win.minimised() && (self.awake || !self.shows_film());
        let each = is_seen.then(|| (length.as_millis() as f32 / win.size().0).clamp(100.0, 500.0) as u32);
        if each != self.ticks {
            self.ticks = each;
            match each {
                Some(each) => win.timer(TICK, each, 20),
                None => win.stop_timer(TICK),
            }
        }
    }

    pub fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn area_of(&self, hot: Hot) -> Rect {
        self.hot.iter().find(|(_, other)| *other == hot).map(|(area, _)| *area).unwrap_or_default()
    }

    fn pull(&mut self, win: Win, hot: Hot, x: f32) {
        let area = self.area_of(hot);
        let part = ((x - area.x - 8.0) / (area.w - 16.0).max(1.0)).clamp(0.0, 1.0);
        self.pulls = Some((hot, part));
        if hot == Hot::Volume {
            self.set_volume(win, part);
        } else if !self.sought {
            let length = self.engine.as_ref().map(Engine::length).unwrap_or_default();
            self.seek(length.mul_f32(part));
        }
    }

    fn drop_pull(&mut self) {
        if let Some((Hot::Seek, part)) = self.pulls.take() {
            let length = self.engine.as_ref().map(Engine::length).unwrap_or_default();
            self.seek(length.mul_f32(part));
        }
    }

    fn press(&mut self, win: Win, hot: Hot, x: f32) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Maximise => win.command(if win.maximised() { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::All => self.show_all(win, if self.taste.films { Page::Films } else { Page::Songs }),
            Hot::Songs => self.show_all(win, Page::Songs),
            Hot::Films => self.show_all(win, Page::Films),
            Hot::Open => self.ask_for_files(win),
            Hot::Play => self.toggle(win),
            Hot::Back => self.step(win, -1),
            Hot::Next => self.step(win, 1),
            Hot::Earlier => self.jump(win, -10.0),
            Hot::Later => self.jump(win, 30.0),
            Hot::Mix => self.mix(),
            Hot::Again => self.taste.again = [Again::All, Again::One, Again::Never][self.taste.again as usize],
            Hot::Mute => self.mute(win),
            Hot::Volume | Hot::Seek => {
                win.capture(true);
                self.pull(win, hot, x);
            }
            Hot::Words => {
                let at = self.area_of(hot);
                let items = self.words_menu();
                self.choose(win, win.screen(at.x, at.y - 8.0), items);
            }
            Hot::Speed => self.set_speed(win, 1.0),
            Hot::More => {
                let at = self.area_of(hot);
                self.menu(win, win.screen(at.x, at.y - 8.0));
            }
            Hot::List => {
                self.taste.list = !self.taste.list;
                self.follow_list();
            }
            Hot::Full => self.fill(win, self.full.is_none()),
            Hot::Now => (self.page, self.from_all) = (Page::Now, true),
            Hot::Entry(at) => self.go(win, at),
            Hot::Tile(at) => self.play_shown(win, at),
            Hot::Rail => {
                self.rail = Some(self.mouse.1);
                win.capture(true);
            }
            Hot::Search | Hot::Head | Hot::Nothing => {}
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let (ctrl, shift, alt) = (key_down(VK_CONTROL), key_down(VK_SHIFT), key_down(VK_MENU));
        match key {
            VK_O if ctrl => return self.ask_for_files(win),
            VK_W if ctrl => return win.ask_to_close(),
            VK_RETURN if alt => {
                let path = self.now.as_ref().map(|now| now.path.clone());
                return path.iter().for_each(|path| self.perform(win, Deed::About as u32, path));
            }
            VK_F11 if self.page == Page::Now => return self.fill(win, self.full.is_none()),
            VK_F11 => return,
            _ if self.page != Page::Now => return self.key_in_all(win, key),
            _ => {}
        }
        match key {
            VK_SPACE | VK_K => self.toggle(win),
            VK_RIGHT => self.jump(win, if ctrl { 60.0 } else if shift { 1.0 } else { 5.0 }),
            VK_LEFT => self.jump(win, if ctrl { -60.0 } else if shift { -1.0 } else { -5.0 }),
            VK_L => self.jump(win, 10.0),
            VK_J => self.jump(win, -10.0),
            VK_UP => self.set_volume(win, self.taste.volume + 0.05),
            VK_DOWN => self.set_volume(win, self.taste.volume - 0.05),
            VK_M => self.mute(win),
            VK_C => self.toggle_words(win),
            VK_F | VK_RETURN => self.fill(win, self.full.is_none()),
            VK_N | VK_NEXT => self.step(win, 1),
            VK_P | VK_PRIOR => self.step(win, -1),
            VK_HOME => self.seek(Duration::ZERO),
            VK_OEM_PERIOD | VK_OEM_COMMA if self.is_film() => {
                self.engine.iter().for_each(|engine| {
                    engine.pause();
                    engine.step(key == VK_OEM_PERIOD);
                });
            }
            VK_OEM_PLUS | VK_ADD => self.change_speed(win, 1),
            VK_OEM_MINUS | VK_SUBTRACT => self.change_speed(win, -1),
            VIRTUAL_KEY(0x30..=0x39) => {
                let length = self.moment().1;
                self.seek(length.mul_f32((key.0 - VK_0.0) as f32 / 10.0));
            }
            VK_ESCAPE if self.full.is_some() => self.fill(win, false),
            VK_ESCAPE if self.from_all => self.press(win, Hot::All, 0.0),
            VK_ESCAPE => win.ask_to_close(),
            VK_BACK if self.from_all => self.press(win, Hot::All, 0.0),
            VK_APPS => {
                let (w, h) = win.size();
                self.menu(win, win.screen(w / 2.0, h / 2.0));
            }
            _ => {}
        }
    }

    fn key_in_all(&mut self, win: Win, key: VIRTUAL_KEY) {
        let across = if self.page == Page::Films { crate::look::across(win.size().0) } else { 1 };
        let last = self.shown.len().saturating_sub(1);
        let from = if self.choice > last { None } else { Some(self.choice) };
        match key {
            VK_DOWN => self.point(win, from.map_or(0, |at| at + across).min(last)),
            VK_UP => self.point(win, from.map_or(0, |at| at.saturating_sub(across))),
            VK_RETURN => self.play_shown(win, from.unwrap_or(0)),
            VK_SPACE if self.search.is_empty() => self.toggle(win),
            VK_ESCAPE if !self.search.is_empty() => {
                self.search.clear();
                self.sift();
            }
            VK_ESCAPE => win.ask_to_close(),
            key => {
                if self.search.key(key.0) {
                    self.choice = usize::MAX;
                    self.sift();
                }
            }
        }
    }

    fn point(&mut self, win: Win, at: usize) {
        self.choice = at;
        let (w, h) = win.size();
        let (top, bottom) = crate::look::span(self.page, at, w);
        let room = h - HEADER - if self.now.is_some() { crate::look::LOW } else { 0.0 };
        self.scroll.go(self.scroll.goal().min(top).max(bottom - room));
    }

    fn save(&mut self) {
        self.leave();
        let _ = std::fs::write(Taste::file(), self.taste.write());
    }
}

pub fn clock(at: Duration) -> String {
    kit::length(at.as_secs())
}

impl View for Player {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                self.reader = Some(Reader::start(win));
                self.stops = Stops::load();
                let asked = std::mem::take(&mut self.asked);
                if asked.is_empty() { self.show_all(win, self.page) } else { self.open(win, asked) }
            }
            Event::User(NEWS, number, ticket) if self.engine.as_ref().is_some_and(|engine| engine.is_about(ticket)) => News::of(number).into_iter().for_each(|news| self.news(win, news)),
            Event::User(TOLD, ..) => {
                let told: Vec<(PathBuf, Tags)> = self.reader.iter().flat_map(Reader::told).collect();
                let is_now = self.now.as_ref().is_some_and(|now| told.iter().any(|(path, _)| *path == now.path));
                self.tags.extend(told);
                if is_now {
                    self.introduce();
                    self.name(win);
                }
                if self.page != Page::Now {
                    self.sift();
                }
            }
            Event::User(LISTED, _, found) => {
                let found = unsafe { Box::from_raw(found as *mut Folder) };
                self.listed(*found);
            }
            Event::User(GATHERED, _, found) => {
                let found = unsafe { Box::from_raw(found as *mut [Vec<PathBuf>; 2]) };
                self.gathered(*found);
            }
            Event::User(WM_COPYDATA, ..) => win.handed().iter().for_each(|text| self.handed(win, text)),
            Event::User(WM_ENDSESSION, ..) => self.save(),
            Event::Timer(REST) => self.rest(win),
            Event::Timer(HUSH) => {
                win.stop_timer(HUSH);
                self.note.clear();
            }
            Event::Timer(CLICK) => {
                win.stop_timer(CLICK);
                self.toggle(win);
            }
            Event::Timer(CUE) => self.speak(win),
            Event::Timer(SKIP) => {
                win.stop_timer(SKIP);
                self.step(win, 1);
            }
            Event::Move(x, y) => {
                if (x, y) != self.mouse {
                    self.wake(win);
                }
                self.mouse = (x, y);
                if let Some((hot, _)) = self.pulls {
                    self.pull(win, hot, x);
                } else if let Some(from) = self.rail {
                    self.scroll.go((self.scroll.goal() + (y - from) * self.rail_step).clamp(0.0, self.most));
                    self.scroll.arrive();
                    self.rail = Some(y);
                } else if self.pressed.is_some_and(|from| (x - from.0).hypot(y - from.1) > 5.0) {
                    self.pressed = None;
                    if self.full.is_none() {
                        // Pulling at the film moves the window.
                        const DRAG: u32 = SC_MOVE | HTCAPTION;
                        win.capture(false);
                        win.command(DRAG);
                    }
                }
                self.over = self.at(x, y);
            }
            Event::Leave => (self.over, self.mouse) = (None, (-1.0, -1.0)),
            Event::Double(x, y) if self.at(x, y).is_none() && self.page == Page::Now => {
                win.stop_timer(CLICK);
                self.pressed = None;
                self.fill(win, self.full.is_none());
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => match self.at(x, y) {
                Some(hot) => self.press(win, hot, x),
                None => self.pressed = Some((x, y)).filter(|_| self.shows_film()),
            },
            Event::Up(Button::Left, ..) => {
                self.drop_pull();
                self.rail = None;
                win.capture(false);
                // A second click may still make it one that fills the screen.
                if self.pressed.take().is_some() {
                    win.timer(CLICK, (kit::window::double_click().as_millis() as u32).min(260), 0);
                }
            }
            Event::Up(Button::Right, x, y) => match self.at(x, y) {
                Some(Hot::Tile(at)) => {
                    self.choice = at;
                    let path = self.shown[at].clone();
                    self.menu_of(win, win.screen(x, y), &path, |player| player.play_shown(win, at));
                }
                Some(Hot::Entry(at)) => {
                    let path = self.queue.list.files[at].clone();
                    self.menu_of(win, win.screen(x, y), &path, |player| player.go(win, at));
                }
                _ => self.menu(win, win.screen(x, y)),
            },
            Event::Down(Button::Back, ..) if self.page == Page::Now && self.from_all => self.press(win, Hot::All, 0.0),
            Event::Wheel(by) if self.page != Page::Now && !matches!(self.over, Some(Hot::Volume | Hot::Mute)) => self.scroll.wheel(-by * 130.0, self.most),
            Event::Wheel(by) if matches!(self.over, Some(Hot::Entry(_))) => self.side_scroll.wheel(-by * 130.0, self.side_most),
            Event::Wheel(by) if self.over == Some(Hot::Seek) => self.jump(win, by * 5.0),
            Event::Wheel(by) => self.set_volume(win, self.taste.volume + by * 0.05),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(letter) if self.page != Page::Now && !letter.is_control() && !(letter == ' ' && self.search.is_empty()) => {
                self.search.char(letter);
                self.choice = usize::MAX;
                self.scroll.go(0.0);
                self.sift();
            }
            Event::Dropped(files) => {
                let paths = kit::menu::dropped(files);
                let is_words = |path: &&PathBuf| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("srt") || kind.eq_ignore_ascii_case("vtt"));
                match paths.iter().find(is_words).filter(|_| self.is_film()) {
                    Some(words) => self.add_words(win, words.clone()),
                    None => self.open(win, paths),
                }
                win.focus();
            }
            Event::Active(true) if self.page != Page::Now && self.has_gathered => self.gather(win),
            Event::Shown(false) => {
                self.tick(win);
                return kit::window::trim_memory();
            }
            Event::Resized if self.full.is_none() && !win.maximised() && !win.minimised() => {
                let (w, h) = win.size();
                self.taste.size = (w as i32, h as i32);
            }
            Event::Close => {
                // While Windows lets go of the film, others may still knock.
                kit::window::quit();
                self.save();
                self.engine = None;
            }
            _ => {}
        }
        self.tick(win);
        win.redraw();
    }

    fn frame(&mut self, win: Win, c: &mut Canvas, dt: f32) -> bool {
        self.maximised = win.maximised();
        let moving = self.draw(c, dt);
        self.lay(win, c);
        moving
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
        match self.over {
            _ if !self.awake && self.shows_film() => Pointer::Hidden,
            Some(Hot::Search) => Pointer::Text,
            _ => Pointer::Arrow,
        }
    }

    fn least(&self) -> (i32, i32) {
        (460, 340)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taste_is_remembered() {
        for text in ["900 640 35 one words list mixed films", "1080 700 80", "460 340 0 all silent"] {
            assert_eq!(Taste::parse(text).write(), text);
        }
        assert_eq!(Taste::parse("7 nonsense"), Taste { size: (460, 700), ..Taste::parse("") });
    }

    #[test]
    fn times_are_written_as_on_a_clock() {
        let clock = |seconds| clock(Duration::from_secs(seconds));
        assert_eq!((clock(0), clock(75), clock(3600), clock(36_061)), ("0:00".into(), "1:15".into(), "1:00:00".into(), "10:01:01".into()));
    }

    #[test]
    fn songs_are_found_and_stand_in_the_order_of_their_albums() {
        let mut player = Player::new(Taste::parse(""), Vec::new());
        let song = |title: &str, artist: &str, album: &str, number| (PathBuf::from(format!("{title}.mp3")), Tags { title: title.into(), artist: artist.into(), album: album.into(), number, ..Tags::default() });
        let songs = [song("Z", "", "", 0), song("B", "One", "First", 2), song("C", "one", "first", 1), song("A", "Two", "Second", 1)];
        player.tags.extend(songs.clone());
        player.gathered([songs.iter().map(|(path, _)| path.clone()).collect(), vec!["film.mp4".into()]]);
        let names = |player: &Player| player.shown.iter().map(|path| tags::name_of(path)).collect::<Vec<_>>().join("");
        assert_eq!(names(&player), "CBAZ");
        player.search = Input::new("SECOND", 0);
        player.sift();
        assert_eq!(names(&player), "A");
        (player.page, player.search) = (Page::Films, Input::new("", 0));
        player.sift();
        assert_eq!(names(&player), "film");
    }
}
