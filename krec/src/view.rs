//! The window: a button to record with, and below it all that was recorded.

use crate::record::Recording;
use crate::shelf::{self, Shelf, Taped};
use kit::motion::Scroll;
use kit::popup::{self, Item, Mark};
use kit::settings::folder as notes;
use kit::sound::microphones;
use kit::tape::{self, Ear, SECOND};
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Color, Dialog, Event, Hit, Input, Rect, Spring, Style, Text, Win};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering::Relaxed};
use std::sync::Arc;
use windows::Win32::Foundation::{E_ACCESSDENIED, HWND};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
const NEWS: u32 = START + 1;
const RECORDED: u32 = START + 2;
const PLAYED: u32 = START + 3;
const TICK: usize = 1;
const HEADER: f32 = 48.0;
const STAGE: f32 = 212.0;
const EDGE: f32 = 16.0;
const GAP: f32 = 8.0;
const ROW: f32 = 62.0;
/// What an opened row has below its name, and once more while a part is chosen.
const WAVE: f32 = 82.0;
const CHOICE: f32 = 46.0;
const SMALL: Style = Style::ui(12.5, 450);
const NAME: Style = Style::ui(14.0, 600);
/// A bar of a wave and the gap behind it.
const STEP: f32 = 5.0;
/// The ends of a wave can be taken from this far outside.
const REACH: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Source,
    Record,
    Pause,
    Discard,
    Allow,
    Folder,
    Row(usize),
    Play(usize),
    More(usize),
    Wave,
    Name,
    KeepPart,
    WholeAgain,
}

/// What the mouse moves along the wave.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pull {
    Place,
    Begin,
    End,
}

/// What is recorded.
#[derive(Clone, PartialEq, Debug)]
struct Wanted {
    computer: bool,
    microphone: bool,
    /// The microphone that was chosen instead of the usual one.
    id: Option<String>,
}

impl Wanted {
    fn file() -> PathBuf {
        notes().join("recorder.txt")
    }

    fn parse(text: &str) -> Self {
        let has = |word: &str| text.lines().any(|line| line == word);
        let computer = has("computer");
        Self { computer, microphone: has("microphone") || !computer, id: text.lines().find_map(|line| line.strip_prefix("id ")).map(String::from) }
    }

    fn write(&self) -> String {
        let id = self.id.as_ref().map(|id| format!("id {id}"));
        let lines = [self.computer.then(|| "computer".to_string()), self.microphone.then(|| "microphone".to_string()), id];
        lines.into_iter().flatten().collect::<Vec<_>>().join("\n")
    }

    fn ears(&self) -> Vec<Ear> {
        [self.computer.then_some(Ear::Computer), self.microphone.then(|| Ear::Microphone(self.id.clone()))].into_iter().flatten().collect()
    }

    fn words(&self) -> &'static str {
        match (self.computer, self.microphone) {
            (true, true) => "Microphone and computer",
            (true, false) => "Sound of the computer",
            _ => "Microphone",
        }
    }
}

struct Playing {
    on: Arc<AtomicBool>,
    at: Arc<AtomicI64>,
}

impl Playing {
    fn start(win: Win, path: PathBuf, from: i64, to: i64) -> Self {
        let (on, at, window) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicI64::new(from)), win.hwnd.0 as isize);
        let (own, place) = (on.clone(), at.clone());
        std::thread::spawn(move || {
            let result = tape::play(&path, from, to, &own, |at| place.store(at, Relaxed));
            if own.swap(false, Relaxed) {
                Win { hwnd: HWND(window as *mut _) }.post(PLAYED, result.is_ok() as usize, 0);
            }
        });
        Self { on, at }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.on.store(false, Relaxed);
    }
}

pub struct View {
    wanted: Wanted,
    recording: Option<Recording>,
    /// The recording that runs is thrown away once it has ended.
    is_unwanted: bool,
    /// The window closes as soon as the recording is written.
    is_leaving: bool,
    all: Vec<Taped>,
    shelf: Option<Shelf>,
    /// The one that is opened, and where it plays or would go on.
    open: Option<PathBuf>,
    at: i64,
    playing: Option<Playing>,
    /// The part that is to become a file of its own.
    part: Option<(i64, i64)>,
    pull: Option<Pull>,
    name: Option<Input>,
    problem: Option<String>,
    is_locked: bool,
    scroll: Scroll,
    most: f32,
    list: Option<Rect>,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

impl View {
    pub fn new() -> Self {
        Self {
            wanted: Wanted::parse(&std::fs::read_to_string(Wanted::file()).unwrap_or_default()),
            recording: None,
            is_unwanted: false,
            is_leaving: false,
            all: Vec::new(),
            shelf: None,
            open: None,
            at: 0,
            playing: None,
            part: None,
            pull: None,
            name: None,
            problem: None,
            is_locked: false,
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

    fn read(&mut self) {
        let making = self.recording.as_ref().map(|recording| &recording.path);
        self.all = shelf::all(&shelf::folder()).into_iter().filter(|taped| Some(&taped.path) != making).collect();
        if let Some(shelf) = &self.shelf {
            self.all.iter().filter(|taped| !shelf.lengths.contains_key(&taped.path)).for_each(|taped| shelf.ask_length(&taped.path));
        }
        if self.open.as_ref().is_some_and(|open| !self.all.iter().any(|taped| taped.path == *open)) {
            self.shut();
        }
    }

    fn long(&self) -> i64 {
        let shelf = self.shelf.as_ref();
        self.open.as_ref().and_then(|open| shelf?.lengths.get(open).copied()).unwrap_or(0)
    }

    fn opened(&self) -> Option<usize> {
        self.all.iter().position(|taped| Some(&taped.path) == self.open.as_ref())
    }

    fn shut(&mut self) {
        (self.open, self.at, self.playing, self.part, self.name) = (None, 0, None, None, None);
    }

    fn unfold(&mut self, at: usize) {
        let Some(taped) = self.all.get(at) else { return };
        let path = taped.path.clone();
        if self.open.as_ref() == Some(&path) {
            return;
        }
        self.shut();
        if let Some(shelf) = &mut self.shelf {
            shelf.ask_wave(&path);
        }
        self.open = Some(path);
    }

    /// Lets the window look again at what runs, and keeps the PC awake for it.
    fn wind(&self, win: Win) {
        let is_busy = self.recording.is_some() || self.playing.is_some();
        if is_busy {
            win.timer(TICK, 50, 0);
        } else {
            win.stop_timer(TICK);
        }
        unsafe { SetThreadExecutionState(if is_busy { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
    }

    fn play(&mut self, win: Win) {
        let Some(open) = self.open.clone() else { return };
        let (begin, end) = self.part.unwrap_or((0, self.long()));
        if self.at >= end - SECOND / 20 || self.at < begin {
            self.at = begin;
        }
        self.playing = Some(Playing::start(win, open, self.at, end));
    }

    fn pause(&mut self) {
        if let Some(playing) = self.playing.take() {
            self.at = playing.at.load(Relaxed);
        }
    }

    fn go(&mut self, win: Win, to: i64) {
        let plays = self.playing.take().is_some();
        self.at = to.clamp(0, self.long());
        if plays {
            self.play(win);
        }
    }

    fn record(&mut self, win: Win) {
        self.shut();
        (self.problem, self.is_locked, self.is_unwanted) = (None, false, false);
        let path = kit::folder::free(&shelf::folder(), "Recording", "m4a");
        self.recording = Some(Recording::start(win, RECORDED, path, self.wanted.ears()));
        self.scroll = Scroll::default();
    }

    fn end_recording(&mut self, is_wanted: bool) {
        if let Some(recording) = &self.recording {
            self.is_unwanted = !is_wanted;
            recording.stop();
        }
    }

    fn recorded(&mut self) {
        let Some(recording) = self.recording.take() else { return };
        if let Some(error) = recording.failed() {
            let _ = std::fs::remove_file(&recording.path);
            self.is_locked = error.code() == E_ACCESSDENIED;
            self.problem = Some(match (self.is_locked, self.wanted.microphone && microphones().is_empty()) {
                (true, _) => "Windows does not let programs use the microphone".into(),
                (_, true) => "No microphone was found".into(),
                _ => format!("Could not record: {}", error.message()),
            });
        } else if self.is_unwanted {
            kit::folder::to_bin(None, &recording.path);
        }
        if self.is_leaving {
            return kit::window::quit();
        }
        self.read();
        if let Some(at) = self.all.iter().position(|taped| taped.path == recording.path) {
            self.unfold(at);
        }
    }

    fn pick_source(&mut self, win: Win) {
        const COMPUTER: u32 = 1;
        const BOTH: u32 = 2;
        const USUAL: u32 = 3;
        let microphones = microphones();
        let (computer, microphone) = (self.wanted.computer, self.wanted.microphone);
        let is_usual = self.wanted.id.as_ref().is_none_or(|id| !microphones.iter().any(|(own, _)| own == id));
        let only = microphone && !computer;
        let mut items = vec![Item::new(USUAL, "Microphone").glyph("\u{E720}").mark(Mark::Dot, only), Item::new(COMPUTER, "Sound of the computer").glyph("\u{E7F4}").mark(Mark::Dot, computer && !microphone), Item::new(BOTH, "Both").glyph("\u{E9E9}").mark(Mark::Dot, computer && microphone)];
        if microphones.len() > 1 {
            items.push(Item::line());
            items.push(Item::new(9, "The one that Windows uses").mark(Mark::Dot, is_usual));
            items.extend(microphones.iter().zip(10..).map(|((id, name), at)| Item::new(at, name.as_str()).mark(Mark::Dot, !is_usual && self.wanted.id.as_ref() == Some(id))));
        }
        let Some(area) = self.hot.iter().find(|(_, hot)| *hot == Hot::Source).map(|(area, _)| *area) else { return };
        match popup::show(win, win.screen(area.x, area.bottom() + 4.0), items) {
            Some(COMPUTER) => (self.wanted.computer, self.wanted.microphone) = (true, false),
            Some(BOTH) => (self.wanted.computer, self.wanted.microphone) = (true, true),
            Some(USUAL) => (self.wanted.computer, self.wanted.microphone) = (false, true),
            Some(9) => self.wanted.id = None,
            Some(at) => self.wanted.id = microphones.get(at as usize - 10).map(|(id, _)| id.clone()),
            None => return,
        }
        (self.problem, self.is_locked) = (None, false);
        let _ = std::fs::write(Wanted::file(), self.wanted.write());
    }

    fn more(&mut self, win: Win, at: usize) {
        self.unfold(at);
        let Some(area) = self.hot.iter().find(|(_, hot)| *hot == Hot::More(at)).map(|(area, _)| *area) else { return };
        let is_read = self.long() > 0;
        let mut cut = Item::new(1, "Cut out a part").glyph("\u{E8C6}");
        cut.off = !is_read;
        let items = vec![cut, Item::new(2, "Rename").glyph("\u{E8AC}").keys("F2"), Item::new(3, "Show in Files").glyph("\u{E8B7}"), Item::line(), Item::new(4, "Delete").glyph("\u{E74D}").keys("Del")];
        match popup::show(win, win.screen(area.x, area.bottom() + 2.0), items) {
            Some(1) => {
                self.pause();
                self.part = Some((0, self.long()));
            }
            Some(2) => self.rename(),
            Some(3) => self.open.iter().for_each(|open| kit::show_in_folder(open)),
            Some(4) => self.delete(win),
            _ => {}
        }
    }

    fn rename(&mut self) {
        if let Some(taped) = self.opened().map(|at| &self.all[at]) {
            let name = taped.name();
            self.name = Some(Input::new(&name, name.len()));
        }
    }

    fn end_rename(&mut self) {
        let (Some(name), Some(open)) = (self.name.take(), self.open.clone()) else { return };
        let name: String = name.text().trim().chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
        let name = name.trim_end_matches('.');
        let ending = open.extension().unwrap_or_default().to_string_lossy();
        if name.is_empty() || Some(name) == open.file_stem().and_then(|own| own.to_str()) {
            return;
        }
        self.pause();
        let to = kit::folder::free(&shelf::folder(), name, &ending);
        match std::fs::rename(&open, &to) {
            Ok(()) => {
                self.open = Some(to.clone());
                if let Some(shelf) = &mut self.shelf {
                    let long = shelf.lengths.remove(&open);
                    shelf.lengths.extend(long.map(|long| (to.clone(), long)));
                    shelf.wave.iter_mut().for_each(|(path, _)| *path = to.clone());
                }
                self.read();
            }
            Err(error) => self.problem = Some(format!("Could not rename it: {error}")),
        }
    }

    fn delete(&mut self, win: Win) {
        let Some(open) = self.open.clone() else { return };
        self.pause();
        let question = Dialog::new("Delete this recording?", "It goes to the Recycle Bin.").buttons(&["Delete", "Keep"]);
        if question.ask(Some(win)).button == 0 && kit::window::modal(|| kit::folder::to_bin(Some(win), &open)) {
            self.read();
        }
    }

    fn keep_part(&mut self) {
        let (Some(open), Some(part)) = (self.open.clone(), self.part.take()) else { return };
        self.pause();
        let name = open.file_stem().unwrap_or_default().to_string_lossy();
        let to = kit::folder::free(&shelf::folder(), &format!("{name} part"), "m4a");
        match shelf::cut(&open, part, &to) {
            Ok(()) => {
                self.read();
                if let Some(at) = self.all.iter().position(|taped| taped.path == to) {
                    self.unfold(at);
                    self.scroll.go(0.0);
                }
            }
            Err(error) => {
                let _ = std::fs::remove_file(&to);
                self.problem = Some(format!("Could not cut it: {}", error.message()));
            }
        }
    }

    fn close(&mut self) {
        self.playing = None;
        match &self.recording {
            Some(_) => {
                self.is_leaving = true;
                self.end_recording(true);
            }
            None => kit::window::quit(),
        }
    }

    fn press(&mut self, win: Win, hot: Hot) {
        if self.name.is_some() && hot != Hot::Name {
            self.end_rename();
        }
        match hot {
            Hot::Close => return self.close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Source => self.pick_source(win),
            Hot::Record if self.recording.is_some() => self.end_recording(true),
            Hot::Record => self.record(win),
            Hot::Pause => {
                if let Some(recording) = &self.recording {
                    recording.pause(!recording.is_paused());
                }
            }
            Hot::Discard => {
                let was_paused = self.recording.as_ref().is_some_and(Recording::is_paused);
                self.recording.iter().for_each(|recording| recording.pause(true));
                if Dialog::new("Throw this recording away?", "").buttons(&["Throw away", "Go on"]).ask(Some(win)).button == 0 {
                    self.end_recording(false);
                } else if let Some(recording) = &self.recording {
                    recording.pause(was_paused);
                }
            }
            Hot::Allow => {
                if let Some(settings) = kit::sibling("ksettings.exe") {
                    let _ = std::process::Command::new(settings).arg("privacy").spawn();
                }
            }
            Hot::Folder => {
                let folder = shelf::folder();
                let _ = std::fs::create_dir_all(&folder);
                if let Some(files) = kit::sibling("kfiles.exe") {
                    let _ = std::process::Command::new(files).arg(folder).spawn();
                }
            }
            Hot::Row(at) if self.opened() == Some(at) => self.shut(),
            Hot::Row(at) => self.unfold(at),
            Hot::Play(at) => {
                if self.opened() == Some(at) && self.playing.is_some() {
                    self.pause();
                } else {
                    self.unfold(at);
                    self.play(win);
                }
            }
            Hot::More(at) => self.more(win, at),
            Hot::KeepPart => self.keep_part(),
            Hot::WholeAgain => self.part = None,
            Hot::Wave | Hot::Name => {}
        }
        self.wind(win);
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let ctrl = key_down(VK_CONTROL);
        if let Some(name) = &mut self.name {
            match key {
                VK_RETURN => self.end_rename(),
                VK_ESCAPE => self.name = None,
                _ => _ = name.key(key.0),
            }
            return;
        }
        let opened = self.opened();
        match key {
            VK_R if ctrl => self.press(win, Hot::Record),
            VK_W if ctrl => self.close(),
            VK_SPACE if self.recording.is_some() => self.press(win, Hot::Pause),
            VK_SPACE => opened.into_iter().for_each(|at| self.press(win, Hot::Play(at))),
            VK_LEFT => self.go(win, self.now_at() - 5 * SECOND),
            VK_RIGHT => self.go(win, self.now_at() + 5 * SECOND),
            VK_HOME => self.go(win, 0),
            VK_UP if opened.is_some() => self.unfold(opened.unwrap_or(0).saturating_sub(1)),
            VK_DOWN => self.unfold(opened.map_or(0, |at| (at + 1).min(self.all.len().saturating_sub(1)))),
            VK_F2 => self.rename(),
            VK_F5 => self.read(),
            VK_DELETE if self.recording.is_none() => self.delete(win),
            VK_RETURN if self.part.is_some() => self.keep_part(),
            VK_ESCAPE if self.part.is_some() => self.part = None,
            VK_ESCAPE => self.shut(),
            _ => {}
        }
    }

    fn now_at(&self) -> i64 {
        self.playing.as_ref().map_or(self.at, |playing| playing.at.load(Relaxed))
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn wave_area(&self) -> Option<Rect> {
        self.hot.iter().find(|(_, hot)| *hot == Hot::Wave).map(|(area, _)| Rect { x: area.x + REACH, w: area.w - 2.0 * REACH, ..*area })
    }

    fn begin_pull(&mut self, x: f32) {
        let Some(area) = self.wave_area() else { return };
        let place = |at: i64| area.x + at as f32 / self.long().max(1) as f32 * area.w;
        let near = |at: i64| (place(at) - x).abs();
        self.pull = Some(match self.part {
            Some((begin, end)) if near(begin).min(near(end)) < 12.0 => if near(begin) < near(end) { Pull::Begin } else { Pull::End },
            _ => Pull::Place,
        });
    }

    fn pull_to(&mut self, win: Win, x: f32) {
        /// Nothing shorter is worth a file.
        const LEAST: i64 = SECOND / 5;
        let (Some(pull), Some(area)) = (self.pull, self.wave_area()) else { return };
        let to = (((x - area.x) / area.w).clamp(0.0, 1.0) as f64 * self.long() as f64) as i64;
        match (pull, &mut self.part) {
            (Pull::Begin, Some((begin, end))) => *begin = to.min(*end - LEAST).max(0),
            (Pull::End, Some((begin, end))) => *end = to.max(*begin + LEAST),
            _ => self.go(win, to),
        }
    }
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                self.shelf = Some(Shelf::new(win, NEWS));
                self.read();
            }
            Event::User(NEWS, ..) => self.shelf.iter_mut().for_each(Shelf::listen),
            Event::User(RECORDED, ..) => {
                self.recorded();
                self.wind(win);
            }
            Event::User(PLAYED, is_fine, _) => {
                self.pause();
                if is_fine == 0 {
                    self.problem = Some("This recording could not be played".into());
                }
                self.wind(win);
            }
            Event::User(WM_COPYDATA, ..) => {
                while win.handed().is_some() {}
                win.focus();
            }
            Event::User(WM_ENDSESSION, ..) if self.recording.is_some() => {
                // Windows waits for the answer, so the file gets finished.
                self.end_recording(true);
                self.recording.iter().for_each(Recording::wait);
            }
            Event::Timer(TICK) if win.minimised() => return,
            Event::Active(true) => self.read(),
            Event::Active(false) => self.end_rename(),
            Event::Move(x, y) => {
                if self.pull.is_some() {
                    self.pull_to(win, x);
                } else {
                    let over = self.at(x, y);
                    if over == self.over {
                        return;
                    }
                    self.over = over;
                }
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                match self.held {
                    Some(Hot::Wave) => {
                        self.begin_pull(x);
                        self.pull_to(win, x);
                    }
                    Some(Hot::Name) => {
                        let area = self.hot.iter().find(|(_, hot)| *hot == Hot::Name).map(|(area, _)| *area);
                        if let (Some(area), Some(name)) = (area, &mut self.name) {
                            name.click(&mut self.text, NAME, area.x + 8.0, x);
                        }
                    }
                    None => self.end_rename(),
                    _ => {}
                }
            }
            Event::Up(Button::Left, x, y) => {
                self.pull = None;
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Up(Button::Right, x, y) => {
                if let Some(Hot::Row(at) | Hot::Play(at) | Hot::More(at)) = self.at(x, y) {
                    self.more(win, at);
                    self.wind(win);
                }
            }
            Event::Wheel(by) => self.scroll.wheel(-by * 80.0, self.most),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Char(c) if !c.is_control() => self.name.iter_mut().for_each(|name| name.char(c)),
            Event::Resized => self.maximised = win.maximised(),
            Event::Close => return self.close(),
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
        if self.over == Some(Hot::Name) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (360, 420)
    }
}

/// How it looks.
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
        let y = HEADER / 2.0;
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Maximise, if self.maximised { "\u{E923}" } else { "\u{E922}" }), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            self.icon(c, Rect::around(w - 26.0 - i as f32 * 34.0, y, 32.0, 32.0), glyph, 10.5, hot, theme::ink());
        }
        self.text.draw(c, "Recorder", Style::ui(15.0, 600), (EDGE + 2.0, y), Align::Left, theme::ink());
        let wide = (w - 2.0 * EDGE).min(620.0);
        let main = Rect::new((w - wide) / 2.0, HEADER, wide, h - HEADER);
        self.draw_stage(c, Rect { h: STAGE, ..main });
        self.draw_shelf(c, Rect { y: main.y + STAGE + 10.0, h: main.h - STAGE - 10.0, ..main });
        moving || self.scroll.is_past(self.most)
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
        self.hover(c, area, area.h / 2.0 - if area.h > 34.0 { 0.0 } else { 7.0 }, hot);
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, ink);
    }

    fn draw_stage(&mut self, c: &mut Canvas, card: Rect) {
        c.fill(card, 16.0, theme::card());
        let x = card.centre().0;
        let Some((seconds, is_paused, is_ending)) = self.recording.as_ref().map(|recording| (recording.seconds(), recording.is_paused(), recording.is_ending())) else {
            return self.draw_ready(c, card);
        };
        let ink = if is_paused { theme::muted() } else { theme::ink() };
        self.text.draw(c, &kit::length(seconds), Style::ui(32.0, 600), (x, card.y + 36.0), Align::Centre, ink);
        let words = if is_ending { "Saving" } else if is_paused { "Paused" } else { self.wanted.words() };
        self.text.draw(c, words, SMALL, (x, card.y + 64.0), Align::Centre, theme::muted());
        let area = Rect::new(card.x + 20.0, card.y + 82.0, card.w - 40.0, 46.0);
        let count = (area.w / STEP) as usize;
        let wave = self.recording.as_ref().map(|recording| recording.wave(count)).unwrap_or_default();
        let empty = count - wave.len();
        for i in 0..count {
            let loud = i.checked_sub(empty).map_or(0.0, |i| wave[i]);
            let color = if i < empty { theme::shade(30) } else if is_paused { theme::faint() } else { theme::danger() };
            bar(c, area, i, loud, color);
        }
        let y = card.bottom() - 42.0;
        self.icon(c, Rect::around(x - 76.0, y, 42.0, 42.0), "\u{E74D}", 16.0, Hot::Discard, theme::ink());
        self.draw_round(c, (x, y), true);
        self.icon(c, Rect::around(x + 76.0, y, 42.0, 42.0), if is_paused { "\u{E768}" } else { "\u{E769}" }, 16.0, Hot::Pause, theme::ink());
    }

    fn draw_ready(&mut self, c: &mut Canvas, card: Rect) {
        let x = card.centre().0;
        let words = self.wanted.words();
        let wide = self.text.width(words, Style::ui(13.0, 550)) + 66.0;
        let pill = Rect::around(x, card.y + 34.0, wide, 34.0);
        c.fill(pill, 17.0, theme::page());
        self.hover(c, pill, 17.0, Hot::Source);
        let glyph = if self.wanted.computer && !self.wanted.microphone { "\u{E7F4}" } else { "\u{E720}" };
        self.text.draw(c, glyph, Style::icon(13.5), (pill.x + 20.0, pill.centre().1), Align::Centre, theme::accent());
        self.text.draw(c, words, Style::ui(13.0, 550), (pill.x + 35.0, pill.centre().1 - 0.5), Align::Left, theme::ink());
        self.text.draw(c, "\u{E70D}", Style::icon(9.0), (pill.right() - 18.0, pill.centre().1 + 0.5), Align::Centre, theme::muted());
        self.draw_round(c, (x, card.y + 112.0), false);
        let y = card.bottom() - 26.0;
        match self.problem.clone() {
            Some(problem) if self.is_locked => {
                self.text.draw(c, &problem, SMALL, (x, y - 12.0), Align::Centre, theme::danger());
                let wide = self.text.width("Change that in Settings", SMALL) + 20.0;
                self.hover(c, Rect::around(x, y + 8.0, wide, 22.0), 8.0, Hot::Allow);
                self.text.draw(c, "Change that in Settings", SMALL, (x, y + 8.0), Align::Centre, theme::accent());
            }
            Some(problem) => _ = self.text.draw(c, &problem, SMALL, (x, y), Align::Centre, theme::danger()),
            None => _ = self.text.draw(c, "Ctrl+R", SMALL, (x, y), Align::Centre, theme::faint()),
        }
    }

    /// The button that begins and ends a recording.
    fn draw_round(&mut self, c: &mut Canvas, at: (f32, f32), is_on: bool) {
        let size = if is_on { 54.0 } else { 76.0 };
        let area = Rect::around(at.0, at.1, size, size);
        if !is_on {
            c.stroke(area, size / 2.0, 3.0, theme::shade(38));
        }
        let inner = area.inset(if is_on { 0.0 } else { 8.0 });
        c.fill(inner, inner.h / 2.0, theme::danger());
        if is_on {
            c.fill(Rect::around(at.0, at.1, 18.0, 18.0), 4.0, theme::WHITE);
        }
        self.hover(c, inner, inner.h / 2.0, Hot::Record);
    }

    fn draw_shelf(&mut self, c: &mut Canvas, main: Rect) {
        let y = main.y + 15.0;
        self.text.draw(c, "Recordings", Style::ui(13.0, 600), (main.x + 4.0, y), Align::Left, theme::ink());
        self.icon(c, Rect::around(main.right() - 17.0, y, 30.0, 30.0), "\u{E8B7}", 14.0, Hot::Folder, theme::muted());
        let list = Rect { y: main.y + 34.0, h: main.h - 34.0, ..main };
        if self.all.is_empty() {
            self.text.draw(c, "Nothing recorded yet", SMALL, list.centre(), Align::Centre, theme::muted());
        }
        let opened = self.opened();
        let tall = |i: usize| ROW + if opened == Some(i) { WAVE + if self.part.is_some() { CHOICE } else { 0.0 } } else { 0.0 };
        let all: f32 = (0..self.all.len()).map(|i| tall(i) + GAP).sum();
        self.most = (all + EDGE - GAP - list.h).max(0.0);
        let places: Vec<f32> = (0..self.all.len()).scan(list.y - self.scroll.x(), |top, i| {
            let own = *top;
            *top += tall(i) + GAP;
            Some(own)
        }).collect();
        let heights: Vec<f32> = (0..self.all.len()).map(tall).collect();
        self.list = Some(list);
        c.clipped(list, |c| {
            for (i, (top, tall)) in places.into_iter().zip(heights).enumerate() {
                if top + tall > list.y && top < list.bottom() {
                    self.draw_row(c, Rect::new(list.x, top, list.w, tall), i, opened == Some(i));
                }
            }
        });
        self.list = None;
    }

    fn draw_row(&mut self, c: &mut Canvas, card: Rect, i: usize, is_open: bool) {
        let taped = self.all[i].clone();
        c.fill(card, 14.0, theme::card());
        let head = Rect { h: ROW, ..card };
        self.hover(c, head, 14.0, Hot::Row(i));
        let y = head.centre().1;
        let plays = is_open && self.playing.is_some();
        let button = Rect::around(card.x + 32.0, y, 36.0, 36.0);
        c.fill(button, 18.0, if is_open { theme::accent() } else { theme::tint(0.18) });
        self.icon(c, button, if plays { "\u{E769}" } else { "\u{E768}" }, 13.5, Hot::Play(i), if is_open { theme::WHITE } else { theme::accent() });
        let (left, right) = (card.x + 62.0, card.right() - 50.0);
        if let Some(name) = self.name.as_mut().filter(|_| is_open) {
            let field = Rect::new(left - 8.0, y - 24.0, right - left + 8.0, 28.0);
            c.fill(field, 8.0, theme::page());
            name.draw(c, &mut self.text, NAME, Rect { x: left, w: field.w - 16.0, ..field }, theme::ink());
            self.can_press(field, Hot::Name);
        } else {
            self.text.draw_fit(c, &taped.name(), NAME, (left, y - 10.0), right - left, theme::ink());
        }
        let long = self.shelf.as_ref().and_then(|shelf| shelf.lengths.get(&taped.path)).copied();
        let long = long.map_or(String::new(), |long| if long > 0 { format!("  \u{B7}  {}", kit::length(rounded(long))) } else { "  \u{B7}  cannot be read".into() });
        self.text.draw_fit(c, &format!("{}{long}", kit::date(taped.when)), SMALL, (left, y + 11.0), right - left, theme::muted());
        self.icon(c, Rect::around(card.right() - 28.0, y, 32.0, 32.0), "\u{E712}", 14.0, Hot::More(i), theme::muted());
        if is_open {
            self.draw_wave(c, Rect::new(card.x + 18.0, head.bottom() - 2.0, card.w - 36.0, 48.0));
            if self.part.is_some() {
                self.draw_choice(c, Rect::new(card.x + 18.0, head.bottom() + WAVE - 4.0, card.w - 36.0, 34.0));
            }
        }
    }

    fn draw_wave(&mut self, c: &mut Canvas, area: Rect) {
        let long = self.long().max(1);
        let count = (area.w / STEP) as usize;
        let wave = self.shelf.as_ref().and_then(|shelf| shelf.wave.as_ref()).filter(|(path, _)| Some(path) == self.open.as_ref()).map(|(_, wave)| wave.clone());
        let bars = shelf::fitted(wave.as_deref().map_or(&[], |wave| wave), count);
        let (at, (begin, end)) = (self.now_at(), self.part.unwrap_or((0, long)));
        for (i, loud) in bars.into_iter().enumerate() {
            let here = ((i as f32 + 0.5) * STEP / area.w * long as f32) as i64;
            let color = if here < begin || here > end { theme::shade(24) } else if here <= at { theme::accent() } else { theme::shade(80) };
            bar(c, area, i, loud, color);
        }
        self.can_press(Rect { x: area.x - REACH, w: area.w + 2.0 * REACH, ..area }, Hot::Wave);
        let place = |at: i64| area.x + (at as f32 / long as f32).clamp(0.0, 1.0) * area.w;
        c.fill(Rect::new(place(at) - 1.0, area.y, 2.0, area.h), 1.0, theme::accent());
        if self.part.is_some() {
            c.stroke(Rect::new(place(begin), area.y - 1.0, place(end) - place(begin), area.h + 2.0), 6.0, 2.0, theme::accent());
            for at in [begin, end] {
                let grip = Rect::around(place(at), area.centre().1, 10.0, 26.0);
                c.fill(grip, 5.0, theme::accent());
                c.fill(Rect::around(grip.centre().0, grip.centre().1, 2.0, 10.0), 1.0, theme::WHITE);
            }
        }
        let y = area.bottom() + 15.0;
        self.text.draw(c, &kit::length((at / SECOND) as u64), SMALL, (area.x, y), Align::Left, theme::ink());
        self.text.draw(c, &kit::length(rounded(long)), SMALL, (area.right(), y), Align::Right, theme::muted());
    }

    fn draw_choice(&mut self, c: &mut Canvas, area: Rect) {
        let Some((begin, end)) = self.part else { return };
        let words = format!("{} of {}", tenths(end - begin), tenths(self.long()));
        self.text.draw_fit(c, &words, SMALL, (area.x, area.centre().1), area.w - 220.0, theme::muted());
        for (x, wide, name, hot, is_main) in [(area.right() - 118.0, 118.0, "Save as a copy", Hot::KeepPart, true), (area.right() - 200.0, 74.0, "Cancel", Hot::WholeAgain, false)] {
            let pill = Rect::new(x, area.y, wide, 32.0);
            c.fill(pill, 16.0, if is_main { theme::accent() } else { theme::page() });
            self.hover(c, pill, 16.0, hot);
            self.text.draw(c, name, Style::ui(12.5, 600), pill.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
        }
    }
}

fn bar(c: &mut Canvas, area: Rect, i: usize, loud: f32, color: Color) {
    // As ears do, soft sounds are given more room than they have by number.
    let tall = (loud.sqrt() * area.h).max(3.0);
    c.fill(Rect::around(area.x + (i as f32 + 0.5) * STEP, area.centre().1, 3.0, tall), 1.5, color);
}

/// Whole seconds, but never none.
fn rounded(long: i64) -> u64 {
    ((long + SECOND / 2) / SECOND).max(1) as u64
}

/// `1:05.3`
fn tenths(long: i64) -> String {
    let all = long.max(0) / (SECOND / 10);
    format!("{}.{}", kit::length(all as u64 / 10), all % 10)
}

/// How it looks, for checks: `ready`, `list`, `cut` or `locked`.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new();
    view.wanted = Wanted { computer: kind == "list", microphone: true, id: None };
    let names = [("Interview with Sam", 1_934), ("Recording 3", 42), ("Idea for the song", 75), ("Recording", 5)];
    view.all = names.iter().map(|(name, _)| Taped { path: format!("{name}.m4a").into(), when: 134_000_000_000_000_000 }).collect();
    let (asks, told) = (std::sync::mpsc::channel().0, std::sync::mpsc::channel().1);
    let wave: Vec<f32> = (0..1500).map(|i| ((i as f32 / 9.0).sin() * (i as f32 / 70.0).cos()).abs() * 0.7 + 0.02).collect();
    let lengths = names.iter().map(|(name, seconds)| (format!("{name}.m4a").into(), seconds * SECOND)).collect();
    view.shelf = Some(Shelf::made(asks, told, lengths, Some(("Idea for the song.m4a".into(), Arc::new(wave)))));
    if kind == "list" || kind == "cut" {
        (view.open, view.at) = (Some("Idea for the song.m4a".into()), 28 * SECOND);
    }
    if kind == "cut" {
        view.part = Some((12 * SECOND, 51 * SECOND));
    }
    if kind == "locked" {
        (view.problem, view.is_locked) = (Some("Windows does not let programs use the microphone".into()), true);
    }
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wishes_come_back_as_they_were_written() {
        for wanted in [Wanted { computer: true, microphone: false, id: None }, Wanted { computer: true, microphone: true, id: Some("{0.0.1}.{a b}".into()) }, Wanted { computer: false, microphone: true, id: None }] {
            assert_eq!(Wanted::parse(&wanted.write()), wanted);
        }
        assert_eq!(Wanted::parse("").ears(), [Ear::Microphone(None)]);
    }

    #[test]
    fn lengths_are_written_out() {
        assert_eq!((tenths(65 * SECOND + SECOND / 3), rounded(3), rounded(SECOND * 8 / 5)), ("1:05.3".into(), 1, 2));
    }

    #[test]
    fn every_look_is_drawn() {
        for kind in ["ready", "list", "cut", "locked"] {
            for (w, h) in [(360, 420), (440, 660), (1200, 900)] {
                picture(kind, w, h, 1.0);
            }
        }
    }
}
