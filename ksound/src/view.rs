//! The window: the board, the mix and the equaliser.

use crate::board::{Again, Board, Key, Sound, AGAIN, MOST};
use crate::engine::{Choice, Engine, Hearing};
use crate::hook::{self, Problem};
use crate::native::{self, Item};
use crate::tone::{Tone, BANDS, MOST_BASS, MOST_BOOST, REACH};
use crate::{apps, decode, device};
use kit::{rgba, theme, Align, Button, Canvas, Event, Hit, Input, Magnet, Rect, Spring, Style, Text, View, Win};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, WM_APP, WM_ENDSESSION, WM_HOTKEY};

pub const WIDTH: i32 = 860;
pub const HEIGHT: i32 = 540;

/// Redraws moving sound, looks after the microphone, and saves a moment after the last change.
const TICK: usize = 1;
pub const SECOND: usize = 2;
const SAVE: usize = 3;
/// Looks whether what was in the way of going live is solved.
const HELP: usize = 4;
const NEWS: u32 = WM_APP + 1;

const HEADER: f32 = 60.0;
const FOOTER: f32 = 76.0;
const EDGE: f32 = 22.0;
const GAP: f32 = 12.0;
const PAD_WIDTH: f32 = 148.0;
const PAD_HEIGHT: f32 = 78.0;

const STRONG: Style = Style::ui(13.5, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(12.0, 400);

/// The part of a volume slider below normal loudness; the rest is boost.
const NORMAL: f32 = 0.6;

/// The equaliser's drawing shows this many dB, from `LOWEST` up.
const LOWEST: f32 = -16.0;
const SPAN: f32 = 40.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Board,
    Mix,
    Tone,
}

const PAGES: [(Page, &str, &str); 3] =
    [(Page::Board, "Board", "\u{F0E2}"), (Page::Mix, "Mix", "\u{E720}"), (Page::Tone, "Equalizer", "\u{E9E9}")];

impl Page {
    pub fn named(name: &str) -> Self {
        PAGES.iter().find(|(_, title, _)| title.eq_ignore_ascii_case(name)).map_or(Self::Board, |page| page.0)
    }
}

const APP: usize = 0;
const EAR: usize = 3;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Knob {
    Level(usize),
    Bass,
    Boost,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    /// The words in the header, while they tell about something that can be helped.
    Status,
    Page(usize),
    Live,
    StopAll,
    Pad(usize),
    StopPad(usize),
    Add,
    Slider(Knob),
    Switch(usize),
    Pick(usize),
    Dot(usize),
    Reset,
}

/// What the mouse button went down on.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Slider(Knob, Rect),
    Dot { band: usize, y: f32, db: f32 },
    Pad { index: usize, x: f32, y: f32, moving: bool },
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    Pad(usize),
    StopAll,
}

/// Where a sound's tile is and how it reacts; lives next to the sound in the same order.
struct Pad {
    id: u64,
    x: Spring,
    y: Spring,
    glow: Spring,
    size: Spring,
    placed: bool,
}

/// What other threads have to say.
enum News {
    Files(Vec<PathBuf>),
    Length(PathBuf, Option<f32>),
}

pub struct Window {
    page: Page,
    board: Board,
    engine: Option<Engine>,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    held: Option<Held>,
    cursor: (f32, f32),
    magnet: Magnet,
    arrive: Spring,
    scroll: Spring,
    live: Spring,
    stop: Spring,
    switches: [Spring; 4],
    pads: Vec<Pad>,
    next_id: u64,
    keys: usize,
    renaming: Option<(usize, Input)>,
    asking: Option<Ask>,
    /// The letter of a key that was just taken as a shortcut still arrives and must be dropped.
    skip_letter: bool,
    find: String,
    note: Option<(String, Instant)>,
    problem: Option<Problem>,
    /// Solves it, which can take as long as the user needs.
    helping: Option<(Problem, std::thread::JoinHandle<Result<(), Problem>>)>,
    curve: Vec<f32>,
    playing: Vec<(u64, f32)>,
    levels: [f32; 4],
    hearing: Hearing,
    mic_in_use: bool,
    speaker_name: String,
    news: Arc<Mutex<Vec<News>>>,
    choosing: bool,
    ticking: bool,
    paused: bool,
    /// Another process waits to give the app its volume back, should this one be ended.
    guarded: bool,
}

impl Window {
    pub fn new(page: Page, board: Board, engine: Option<Engine>) -> Self {
        let on = |on: bool| Spring::at(on as u8 as f32);
        let mut window = Self {
            page,
            engine,
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            held: None,
            cursor: (0.0, 0.0),
            magnet: Magnet::default(),
            arrive: Spring { x: 0.0, v: 0.0, to: 1.0 },
            scroll: Spring::default(),
            live: on(board.live),
            stop: Spring::default(),
            switches: std::array::from_fn(|i| on(board.levels[i].on)),
            pads: Vec::new(),
            next_id: 0,
            keys: 0,
            renaming: None,
            asking: None,
            skip_letter: false,
            find: String::new(),
            note: None,
            problem: None,
            helping: None,
            curve: Vec::new(),
            playing: Vec::new(),
            levels: [0.0; 4],
            hearing: Hearing::Closed,
            mic_in_use: false,
            speaker_name: String::new(),
            news: Arc::default(),
            choosing: false,
            ticking: false,
            paused: false,
            guarded: false,
            board,
        };
        (0..window.board.sounds.len()).for_each(|_| window.add_pad());
        window.shape();
        window
    }

    /// Everything that needs the window to exist.
    fn begin(&mut self, win: Win) {
        native::accept_files(win);
        self.listen(win);
        self.name_speaker();
        if self.board.live {
            self.board.live = false;
            self.go_live(win);
        }
        self.apply();
        win.timer(SECOND, 1000, 300);
        self.measure(win);
    }

    fn add_pad(&mut self) {
        self.next_id += 1;
        let still = Spring::default();
        self.pads.push(Pad { id: self.next_id, x: still, y: still, glow: still, size: Spring::at(1.0), placed: false });
    }

    fn say(&mut self, note: impl Into<String>) {
        self.note = Some((note.into(), Instant::now()));
    }

    // Settings on their way to the engine and the disk.

    /// Whether the app is heard through here. With its row or the headphones switched off it
    /// plays for itself, as if the Soundboard was not there.
    fn hears_app(&self) -> bool {
        self.board.hear_app && self.board.levels[APP].on && self.board.levels[EAR].on
    }

    fn voice(&self) -> Option<f32> {
        self.board.live.then(|| self.board.levels[2].now())
    }

    fn apply(&mut self) {
        let board = &self.board;
        self.live.to = board.live as u8 as f32;
        for (switch, level) in self.switches.iter_mut().zip(&board.levels) {
            switch.to = level.on as u8 as f32;
        }
        if let Some(engine) = &self.engine {
            let (app, speaker) = (board.app.clone(), board.speaker.clone());
            let choice = Choice { tone: board.tone, app, speaker, hear_app: self.hears_app(), hear_board: board.levels[1].on };
            engine.set(choice, board.levels[APP].now(), board.levels[1].now(), board.levels[EAR].now(), self.voice());
        }
    }

    fn changed(&mut self, win: Win) {
        self.apply();
        win.timer(SAVE, 800, 200);
    }

    fn save(&mut self) {
        if self.engine.is_some() && self.board.save().is_err() {
            self.say("Your board could not be saved");
        }
    }

    fn shape(&mut self) {
        self.curve = self.board.tone.curve((0..=400).map(|i| hertz(i as f32 / 400.0)));
    }

    fn name_speaker(&mut self) {
        let wanted = if self.board.speaker.is_empty() { device::default_id(false) } else { Some(self.board.speaker.clone()) };
        let all = device::speakers();
        self.speaker_name = all.into_iter().find(|(id, _)| Some(id) == wanted.as_ref()).map_or("Not connected".into(), |found| found.1);
    }

    fn listen(&mut self, win: Win) {
        let mut keys = vec![self.board.stop_key];
        keys.extend(self.board.sounds.iter().map(|sound| sound.key));
        if self.asking.is_some() {
            // Every key must reach the window while it waits for one.
            keys.fill(None);
        }
        let taken = native::listen(win, self.keys, &keys);
        self.keys = keys.len();
        if let Some(key) = taken {
            self.say(format!("{} is already used by another app", native::key_name(key)));
        }
    }

    // The board.

    fn is_playing(&self, index: usize) -> bool {
        self.pads.get(index).is_some_and(|pad| self.playing.iter().any(|(id, _)| *id == pad.id))
    }

    fn look(&mut self) {
        let Some(engine) = &self.engine else { return };
        self.playing = engine.playing();
        self.levels = engine.levels();
        self.hearing = engine.hearing();
        self.mic_in_use = engine.mic_in_use();
    }

    fn play(&mut self, win: Win, index: usize) {
        self.look();
        let (Some(sound), Some(engine)) = (self.board.sounds.get(index), &self.engine) else { return };
        let (id, on) = (self.pads[index].id, self.is_playing(index));
        if on && sound.again != Again::Layer {
            engine.stop(Some(id));
        }
        if !(on && sound.again == Again::Stop) {
            if !sound.path.exists() {
                let note = format!("{} is no longer where it was", sound.name);
                return self.say(note);
            }
            engine.play(id, sound.path.clone(), sound.volume, sound.repeat);
        }
        self.pads[index].size.v -= 1.6;
        self.look();
        self.tick(win);
    }

    fn stop(&mut self, index: Option<usize>) {
        if let Some(engine) = &self.engine {
            engine.stop(index.map(|index| self.pads[index].id));
        }
        self.look();
    }

    fn add(&mut self, win: Win, paths: Vec<PathBuf>) {
        let mut files = Vec::new();
        paths.iter().for_each(|path| gather(path, 0, &mut files));
        let new: Vec<PathBuf> = files.into_iter().filter(|path| self.board.sounds.iter().all(|sound| sound.path != *path)).collect();
        if new.is_empty() {
            return self.say("No new sounds in there");
        }
        for path in new {
            self.board.sounds.push(Sound::new(path));
            self.add_pad();
        }
        if self.page != Page::Board {
            self.go(Page::Board);
        }
        self.find.clear();
        self.scroll.to = f32::MAX;
        self.measure(win);
        self.changed(win);
    }

    /// Finds out how long new sounds are, away from the window.
    fn measure(&self, win: Win) {
        let unknown: Vec<PathBuf> = self.board.sounds.iter().filter(|sound| sound.seconds == 0.0 && sound.path.exists()).map(|sound| sound.path.clone()).collect();
        if unknown.is_empty() || self.engine.is_none() {
            return;
        }
        self.away(win, move |tell| {
            for path in unknown {
                let seconds = decode::seconds(&path);
                tell(News::Length(path, seconds));
            }
        });
    }

    /// Runs `job` on a thread of its own; what it tells arrives as an event.
    fn away(&self, win: Win, job: impl FnOnce(&dyn Fn(News)) + Send + 'static) {
        let (news, hwnd) = (self.news.clone(), win.hwnd.0 as usize);
        std::thread::spawn(move || {
            job(&|item| {
                news.lock().unwrap_or_else(|broken| broken.into_inner()).push(item);
                Win { hwnd: windows::Win32::Foundation::HWND(hwnd as *mut _) }.post(NEWS, 0, 0);
            });
        });
    }

    fn hear_news(&mut self, win: Win) {
        let news = std::mem::take(&mut *self.news.lock().unwrap_or_else(|broken| broken.into_inner()));
        for item in news {
            match item {
                News::Files(paths) => {
                    self.choosing = false;
                    if !paths.is_empty() {
                        self.add(win, paths);
                    }
                }
                News::Length(path, seconds) => {
                    let Some(index) = self.board.sounds.iter().position(|sound| sound.path == path) else { continue };
                    match seconds {
                        Some(seconds) => self.board.sounds[index].seconds = seconds,
                        None => {
                            let name = self.board.sounds[index].name.clone();
                            self.remove(win, index);
                            self.say(format!("{name} is not a sound that can be played"));
                        }
                    }
                    win.timer(SAVE, 800, 200);
                }
            }
        }
    }

    fn remove(&mut self, win: Win, index: usize) {
        self.stop(Some(index));
        (self.renaming, self.asking, self.held, self.over) = (None, None, None, None);
        self.board.sounds.remove(index);
        self.pads.remove(index);
        self.listen(win);
        self.changed(win);
    }

    fn pad_menu(&mut self, win: Win, index: usize, x: f32, y: f32) {
        const VOLUMES: [f32; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];
        let sound = &self.board.sounds[index];
        let row = |number: usize, text: &str| Item::Row(number, text.into(), false);
        let volume = |(i, v): (usize, &f32)| Item::Row(20 + i, format!("{:.0}%", v * 100.0), sound.volume == *v);
        let again = |(i, (again, _, text)): (usize, &(Again, &str, &str))| Item::Row(30 + i, text.to_string(), sound.again == *again);
        let items = [
            row(1, "Rename"),
            row(2, if sound.key.is_some() { "Change key" } else { "Set a key" }),
            Item::More("Volume", VOLUMES.iter().enumerate().map(volume).collect()),
            Item::More("When pressed again", AGAIN.iter().enumerate().map(again).collect()),
            Item::Row(3, "Repeat".into(), sound.repeat),
            Item::Line,
            row(4, "Show in folder"),
            row(5, "Remove from board"),
        ];
        let picked = native::menu(win, &items, x, y);
        let sound = &mut self.board.sounds[index];
        match picked {
            1 => return self.renaming = Some((index, Input::new(&sound.name, sound.name.len()))),
            2 => return self.ask(win, Ask::Pad(index)),
            3 => sound.repeat = !sound.repeat,
            4 => return native::show_in_folder(&sound.path),
            5 => return self.remove(win, index),
            20..30 => sound.volume = VOLUMES[picked - 20],
            30..33 => sound.again = AGAIN[picked - 30].0,
            _ => return,
        }
        let (volume, repeat) = (sound.volume, sound.repeat);
        if let Some(engine) = &self.engine {
            engine.change(self.pads[index].id, volume, repeat);
        }
        self.changed(win);
    }

    fn board_menu(&mut self, win: Win, x: f32, y: f32) {
        let key = self.board.stop_key.map_or("Set a key for Stop all".into(), |key| format!("Stop all is on {}", native::key_name(key)));
        match native::menu(win, &[Item::Row(1, "Add sounds".into(), false), Item::Row(2, key, false)], x, y) {
            1 => self.choose(win),
            2 => self.ask(win, Ask::StopAll),
            _ => {}
        }
    }

    fn choose(&mut self, win: Win) {
        if std::mem::replace(&mut self.choosing, true) {
            return;
        }
        let owner = win.hwnd.0 as usize;
        self.away(win, move |tell| tell(News::Files(native::choose(owner))));
    }

    fn finish_renaming(&mut self, win: Win) {
        if let Some((index, input)) = self.renaming.take() {
            let name = input.text().trim();
            if !name.is_empty() && name != self.board.sounds[index].name {
                self.board.sounds[index].name = name.into();
                self.changed(win);
            }
        }
    }

    fn ask(&mut self, win: Win, ask: Ask) {
        self.asking = Some(ask);
        self.listen(win);
    }

    fn answer(&mut self, win: Win, ask: Ask, code: u16) {
        self.skip_letter = true;
        let key = match VIRTUAL_KEY(code) {
            VK_ESCAPE => {
                self.asking = None;
                return self.listen(win);
            }
            VK_BACK | VK_DELETE => None,
            _ => match native::pressed(code) {
                None => return,
                Some(key) if native::blocks_typing(key) => {
                    return self.say(format!("{} is needed for typing. Add Ctrl or Alt, or use F keys or the number pad", native::key_name(key)));
                }
                key => key,
            },
        };
        // A key does one thing, so it leaves whatever had it before.
        if key.is_some() {
            self.board.sounds.iter_mut().map(|sound| &mut sound.key).chain([&mut self.board.stop_key]).filter(|old| **old == key).for_each(|old| *old = None);
        }
        match ask {
            Ask::Pad(index) => self.board.sounds[index].key = key,
            Ask::StopAll => self.board.stop_key = key,
        }
        self.asking = None;
        self.listen(win);
        self.changed(win);
    }

    // The rest of the window.

    fn go(&mut self, page: Page) {
        self.page = page;
        self.arrive = Spring { x: 0.0, v: 0.0, to: 1.0 };
        (self.renaming, self.asking, self.note) = (None, None, None);
        self.find.clear();
        if page == Page::Mix && self.engine.is_some() {
            self.name_speaker();
        }
    }

    fn go_live(&mut self, win: Win) {
        if !self.board.live {
            if self.helping.is_some() {
                return;
            }
            self.problem = hook::attach().err();
            match self.problem {
                Some(Problem::NotOnYet) => return self.help(win, Problem::NotOnYet),
                Some(_) => return self.go(Page::Mix),
                None => {}
            }
        }
        self.board.live = !self.board.live;
        self.changed(win);
        self.check();
    }

    fn check(&mut self) {
        let voice = self.voice();
        if let Some(engine) = &mut self.engine {
            engine.check(voice);
            if engine.holds_app() && !self.guarded {
                self.guarded = native::start_guard();
            }
        }
        self.look();
    }

    fn pick(&mut self, win: Win, row: usize, x: f32, y: f32) {
        if row == APP {
            let mut files = vec![apps::SPOTIFY.to_string()];
            files.extend(apps::with_sound().into_iter().chain([self.board.app.clone()]));
            let mut known = Vec::new();
            files.retain(|file| !known.contains(file) && { known.push(file.clone()); true });
            let mut items: Vec<Item> = files.iter().enumerate().map(|(i, file)| Item::Row(i + 1, apps::title(file), *file == self.board.app)).collect();
            let hear = files.len() + 1;
            items.extend([Item::Line, Item::Row(hear, "Hear it with your changes".into(), self.board.hear_app)]);
            match native::menu(win, &items, x, y) {
                0 => return,
                picked if picked == hear => self.board.hear_app = !self.board.hear_app,
                picked => self.board.app = files.swap_remove(picked - 1),
            }
        } else {
            let all = device::speakers();
            let mut items = vec![Item::Row(1, "Same as Windows".into(), self.board.speaker.is_empty()), Item::Line];
            items.extend(all.iter().enumerate().map(|(i, (id, name))| Item::Row(i + 2, name.clone(), *id == self.board.speaker)));
            match native::menu(win, &items, x, y) {
                0 => return,
                picked => self.board.speaker = picked.checked_sub(2).map_or(String::new(), |i| all[i].0.clone()),
            }
            self.name_speaker();
        }
        self.changed(win);
    }

    fn value(&self, knob: Knob) -> f32 {
        match knob {
            Knob::Level(row) => place_of(self.board.levels[row].volume),
            Knob::Bass => self.board.tone.bass / MOST_BASS,
            Knob::Boost => self.board.tone.boost / MOST_BOOST,
        }
    }

    fn turn(&mut self, knob: Knob, place: f32) {
        let place = place.clamp(0.0, 1.0);
        match knob {
            Knob::Level(row) => self.board.levels[row] = crate::board::Level { volume: volume_at(place), on: true },
            Knob::Bass => self.board.tone.bass = (place * MOST_BASS).round(),
            Knob::Boost => self.board.tone.boost = (place * MOST_BOOST).round(),
        }
        self.shape();
    }

    fn bend(&mut self, band: usize, db: f32) {
        let db = (db.clamp(-REACH, REACH) * 2.0).round() / 2.0;
        self.board.tone.bands[band] = if db.abs() < 0.6 { 0.0 } else { db };
        self.shape();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn down(&mut self, win: Win, x: f32, y: f32) {
        self.finish_renaming(win);
        if self.asking.take().is_some() {
            self.listen(win);
        }
        self.held = match self.at(x, y) {
            Some(Hot::Slider(knob)) => self.hot.iter().find(|(_, hot)| *hot == Hot::Slider(knob)).map(|(area, _)| Held::Slider(knob, area.inset(8.0))),
            Some(Hot::Dot(band)) => Some(Held::Dot { band, y, db: self.board.tone.bands[band] }),
            Some(Hot::Pad(index)) => Some(Held::Pad { index, x, y, moving: false }),
            _ => None,
        };
        if self.held.is_some() {
            win.capture(true);
            self.drag(win, x, y);
        }
    }

    fn drag(&mut self, win: Win, x: f32, y: f32) {
        match self.held {
            Some(Held::Slider(knob, area)) => {
                self.turn(knob, (x - area.x) / area.w);
                self.changed(win);
            }
            Some(Held::Dot { band, y: from, db }) => {
                self.bend(band, db + (from - y) / self.graph_area(win.size()).h * SPAN);
                self.changed(win);
            }
            Some(Held::Pad { index, x: from_x, y: from_y, moving }) => {
                if !moving && (x - from_x).hypot(y - from_y) < 7.0 || !self.find.is_empty() {
                    return;
                }
                let (w, h) = win.size();
                let to = self.slot_at(body(w, h), x, y).min(self.pads.len() - 1);
                if to != index {
                    let (sound, pad) = (self.board.sounds.remove(index), self.pads.remove(index));
                    self.board.sounds.insert(to, sound);
                    self.pads.insert(to, pad);
                    win.timer(SAVE, 800, 200);
                }
                self.held = Some(Held::Pad { index: to, x: from_x, y: from_y, moving: true });
            }
            None => {}
        }
    }

    fn up(&mut self, win: Win, x: f32, y: f32) {
        let held = self.held.take();
        if held.is_some() {
            win.capture(false);
        }
        match (held, self.at(x, y)) {
            (Some(Held::Pad { moving: true, .. }), _) => self.listen(win),
            (Some(Held::Pad { index, .. }), Some(Hot::Pad(over))) if index == over => self.play(win, index),
            (Some(_), _) | (_, None) => {}
            (None, Some(hot)) => self.click(win, hot, x, y),
        }
    }

    fn click(&mut self, win: Win, hot: Hot, x: f32, y: f32) {
        match hot {
            Hot::Close => self.quit(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Status => self.solvable().into_iter().for_each(|problem| self.help(win, problem)),
            Hot::Page(i) => self.go(PAGES[i].0),
            Hot::Live => self.go_live(win),
            Hot::StopAll => self.stop(None),
            Hot::StopPad(index) => self.stop(Some(index)),
            Hot::Add => self.choose(win),
            Hot::Switch(row) => {
                self.board.levels[row].on = !self.board.levels[row].on;
                self.changed(win);
            }
            Hot::Pick(row) => self.pick(win, row, x, y),
            Hot::Reset => {
                self.board.tone = Tone::default();
                self.shape();
                self.changed(win);
            }
            Hot::Pad(_) | Hot::Slider(_) | Hot::Dot(_) => {}
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        self.skip_letter = false;
        if let Some(ask) = self.asking {
            return self.answer(win, ask, key);
        }
        if let Some((_, input)) = &mut self.renaming {
            match VIRTUAL_KEY(key) {
                VK_RETURN => self.finish_renaming(win),
                VK_ESCAPE => self.renaming = None,
                _ => _ = input.key(key),
            }
            return;
        }
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if !self.find.is_empty() => self.find.clear(),
            VK_ESCAPE => self.stop(None),
            VK_BACK => _ = self.find.pop(),
            VK_RETURN if !self.find.is_empty() => {
                if let Some(first) = self.shown().first().copied() {
                    self.play(win, first);
                }
            }
            VK_TAB => {
                let at = PAGES.iter().position(|(page, ..)| *page == self.page).unwrap_or(0);
                let step = if kit::window::key_down(VK_SHIFT) { PAGES.len() - 1 } else { 1 };
                self.go(PAGES[(at + step) % PAGES.len()].0);
            }
            _ => {}
        }
    }

    fn letter(&mut self, letter: char) {
        if std::mem::take(&mut self.skip_letter) || self.asking.is_some() || letter.is_control() {
            return;
        }
        match &mut self.renaming {
            Some((_, input)) => input.char(letter),
            None if self.page == Page::Board => {
                self.find.push(letter);
                self.note = None;
                self.scroll.to = 0.0;
            }
            None => {}
        }
    }

    fn quit(&mut self) {
        self.save();
        self.engine = None;
        kit::window::quit();
    }

    /// Redraws thirty times a second, but only while there is sound to show.
    fn tick(&mut self, win: Win) {
        let sound = !self.playing.is_empty() || self.page == Page::Mix && self.levels.iter().any(|level| *level > 0.002);
        let wanted = sound && !self.paused;
        if wanted != self.ticking {
            self.ticking = wanted;
            if wanted { win.timer(TICK, 33, 0) } else { win.stop_timer(TICK) }
        }
    }
}

impl View for Window {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, 1, _) => self.begin(win),
            Event::User(NEWS, ..) => self.hear_news(win),
            Event::User(WM_HOTKEY, id, _) => match native::heard(id) {
                0 => self.stop(None),
                sound => self.play(win, sound - 1),
            },
            Event::Timer(TICK) => {
                self.look();
                self.tick(win);
            }
            Event::Timer(HELP) => self.follow_help(win),
            Event::Timer(SECOND) => {
                let before = (self.hearing, self.mic_in_use, self.note.is_some());
                self.check();
                self.note.take_if(|(_, since)| since.elapsed().as_secs() >= 5);
                self.tick(win);
                if self.paused || before == (self.hearing, self.mic_in_use, self.note.is_some()) {
                    return;
                }
            }
            Event::Timer(SAVE) => {
                win.stop_timer(SAVE);
                self.save();
                return;
            }
            Event::Shown(false) => {
                self.paused = true;
                self.tick(win);
                kit::window::trim_memory();
                return;
            }
            Event::Shown(true) | Event::Resized => {
                self.paused = false;
                self.pads.iter_mut().for_each(|pad| pad.placed = false);
                self.tick(win);
            }
            Event::Move(x, y) => {
                self.cursor = (x, y);
                self.over = self.at(x, y);
                self.magnet.follow(x, y, matches!(self.over, Some(Hot::Page(_))));
                self.drag(win, x, y);
            }
            Event::Leave => {
                self.over = None;
                self.magnet.release();
            }
            Event::Down(Button::Left, x, y) => self.down(win, x, y),
            Event::Double(x, y) => match self.at(x, y) {
                Some(Hot::Dot(band)) => {
                    self.bend(band, 0.0);
                    self.changed(win);
                }
                _ => self.down(win, x, y),
            },
            Event::Up(Button::Left, x, y) => self.up(win, x, y),
            Event::Up(Button::Right, x, y) => match self.at(x, y) {
                Some(Hot::Pad(index) | Hot::StopPad(index)) => self.pad_menu(win, index, x, y),
                Some(Hot::StopAll) => self.ask(win, Ask::StopAll),
                None | Some(Hot::Add) if self.page == Page::Board => self.board_menu(win, x, y),
                _ => {}
            },
            Event::Wheel(turns) => match self.over {
                Some(Hot::Slider(knob)) => {
                    self.turn(knob, self.value(knob) + turns * 0.03);
                    self.changed(win);
                }
                _ => self.scroll.to -= turns * (PAD_HEIGHT + GAP),
            },
            Event::Key(key) => self.key(win, key),
            Event::Char(letter) => self.letter(letter),
            Event::Dropped(files) => self.add(win, native::dropped(files)),
            Event::Close | Event::User(WM_ENDSESSION, ..) => self.quit(),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }
}

/// Starts the window's own work once Windows has made it.
pub fn begin(win: Win) {
    win.tell(Event::User(NEWS, 1, 0));
}

impl Window {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        self.stop.to = !self.playing.is_empty() as u8 as f32;
        let mut moving = self.arrive.step(dt, 0.38, 0.9) | self.magnet.step(dt, 0.8) | self.live.step(dt, 0.26, 0.9) | self.stop.step(dt, 0.26, 1.0);
        for switch in &mut self.switches {
            moving |= switch.step(dt, 0.26, 0.8);
        }
        c.clear(theme::page());
        self.hot.clear();
        let body = body(w, h);
        let lifted = Rect { y: body.y + (1.0 - self.arrive.x) * 14.0, ..body };
        match self.page {
            Page::Board => moving |= self.draw_board(c, body, lifted.y - body.y, dt),
            Page::Mix => self.draw_mix(c, lifted),
            Page::Tone => self.draw_tone(c, lifted),
        }
        self.header(c, w);
        self.footer(c, w, h);
        moving
    }

    /// What a click on the header's words can solve.
    fn solvable(&self) -> Option<Problem> {
        let told = self.page == Page::Mix && self.note.is_none() && self.asking.is_none() && self.helping.is_none();
        self.problem.filter(|problem| told && problem.has_remedy())
    }

    /// Goes live as soon as what was in the way is gone.
    fn follow_help(&mut self, win: Win) {
        let Some((_, help)) = self.helping.take_if(|(_, help)| help.is_finished()) else { return };
        win.stop_timer(HELP);
        self.problem = help.join().unwrap_or(Err(Problem::NoAccess)).err();
        match self.problem {
            None => self.go_live(win),
            Some(_) => self.go(Page::Mix),
        }
    }

    fn help(&mut self, win: Win, problem: Problem) {
        win.timer(HELP, 100, 50);
        self.helping = Some((problem, std::thread::spawn(move || problem.solve())));
    }

    fn status(&self) -> String {
        if let Some((note, _)) = &self.note {
            return note.clone();
        }
        if let Some((problem, _)) = &self.helping {
            return problem.words_meanwhile().into();
        }
        match self.page {
            _ if self.asking == Some(Ask::StopAll) => "Press a key for Stop all, or Backspace for none".into(),
            Page::Board if !self.find.is_empty() && self.shown().is_empty() => format!("{}, nothing found", self.find),
            Page::Board if !self.find.is_empty() => self.find.clone(),
            Page::Board => match self.board.sounds.len() {
                0 => String::new(),
                1 => "1 sound".into(),
                count => format!("{count} sounds"),
            },
            Page::Mix => match (self.problem, self.board.live, self.mic_in_use) {
                (Some(problem), ..) => problem.words(),
                (_, false, _) => "Only you hear this until you go live",
                (_, true, true) => "Live in your mic",
                (_, true, false) => "Live as soon as an app uses your mic",
            }
            .into(),
            Page::Tone => {
                let app = apps::title(&self.board.app);
                match (self.hears_app(), self.board.live) {
                    (true, true) => format!("You and your mic hear {app} like this"),
                    (true, false) => format!("You hear {app} like this"),
                    (false, true) => format!("Your mic hears {app} like this"),
                    (false, false) => "Shapes your sounds".into(),
                }
            }
        }
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let (_, title, glyph) = PAGES.iter().find(|(page, ..)| *page == self.page).unwrap();
        let y = HEADER / 2.0;
        let badge = Rect::around(EDGE + 15.0, y, 30.0, 30.0);
        c.fill(badge, 9.0, theme::ink());
        self.text.draw(c, glyph, Style::icon(15.0), badge.centre(), Align::Centre, theme::card());
        let x = badge.right() + 11.0;
        let wide = self.text.draw(c, title, Style::ui(15.5, 600), (x, y - 0.5), Align::Left, theme::ink());
        let status = self.status();
        if !status.is_empty() {
            let searching = self.page == Page::Board && self.note.is_none() && !self.find.is_empty();
            c.fill(Rect::new(x + wide + 14.0, y - 8.0, 1.0, 16.0), 0.0, theme::line().fade(1.6));
            let ink = match self.over {
                _ if searching => theme::ink(),
                Some(Hot::Status) => theme::accent().fade(0.75),
                _ if self.solvable().is_some() => theme::accent(),
                _ => theme::muted(),
            };
            let long = self.text.draw_fit(c, &status, PLAIN, (x + wide + 28.0, y), w - x - wide - 130.0, ink);
            if self.solvable().is_some() {
                self.hot.push((Rect::new(x + wide + 24.0, y - 14.0, long + 8.0, 28.0), Hot::Status));
            }
        }
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            let area = Rect::around(w - EDGE - 15.0 - i as f32 * 36.0, y, 32.0, 32.0);
            if self.over == Some(hot) {
                c.fill(area, 10.0, theme::hover());
            }
            self.text.draw(c, glyph, Style::icon(11.0), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
        }
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let y = h - FOOTER / 2.0;
        let on = self.live.x.clamp(0.0, 1.0);
        let label = if self.board.live { "Live" } else { "Go live" };
        let area = Rect::new(EDGE, y - 17.0, self.text.width(label, STRONG) + 48.0, 34.0);
        c.fill(area, 17.0, if self.over == Some(Hot::Live) { theme::press() } else { theme::hover() });
        c.fill(area, 17.0, theme::accent().fade(on));
        let ink = if self.board.live { theme::WHITE } else { theme::ink() };
        c.fill(Rect::around(area.x + 20.0, y, 8.0, 8.0), 4.0, if self.board.live { theme::WHITE } else { theme::faint() });
        self.text.draw(c, label, STRONG, (area.x + 32.0, y - 0.5), Align::Left, ink);
        self.hot.push((area, Hot::Live));

        let shown = self.stop.x.clamp(0.0, 1.0);
        if shown > 0.01 {
            let wide = self.text.width("Stop all", PLAIN) + 46.0;
            let area = Rect::new(w - EDGE - wide, y - 17.0 + (1.0 - shown) * 8.0, wide, 34.0);
            let fill = if self.over == Some(Hot::StopAll) { theme::press() } else { theme::hover() };
            c.fill(area, 17.0, fill.fade(shown));
            c.fill(Rect::around(area.x + 20.0, area.centre().1, 9.0, 9.0), 2.0, theme::ink().fade(shown));
            self.text.draw(c, "Stop all", PLAIN, (area.x + 32.0, area.centre().1 - 0.5), Align::Left, theme::ink().fade(shown));
            self.hot.push((area, Hot::StopAll));
        }

        let dock = Rect::around(w / 2.0, y, 164.0, 50.0);
        c.fill(dock, 25.0, theme::card());
        c.stroke(dock, 25.0, 1.0, theme::line());
        for (i, (page, _, glyph)) in PAGES.iter().enumerate() {
            let x = dock.x + 32.0 + i as f32 * 50.0;
            let pull = self.magnet.pull(x, y, 90.0, 4.0);
            let grown = 1.0 + 0.28 * pull.strength;
            let at = (x + pull.dx, y);
            let current = *page == self.page;
            if current {
                c.fill(Rect::around(at.0, at.1, 38.0 * grown, 38.0 * grown), 19.0 * grown, theme::ink());
            }
            let ink = if current { theme::card() } else { theme::ink() };
            self.text.draw_zoomed(c, glyph, Style::icon(17.0), at, grown, Align::Centre, ink);
            self.hot.push((Rect::around(x, y, 50.0, 50.0), Hot::Page(i)));
        }
    }

    // The board page.

    /// The sounds that match what was typed.
    fn shown(&self) -> Vec<usize> {
        let find = self.find.to_lowercase();
        (0..self.board.sounds.len()).filter(|i| self.board.sounds[*i].name.to_lowercase().contains(&find)).collect()
    }

    /// Where the tile at `slot` rests, before scrolling.
    fn slot(area: Rect, slot: usize) -> Rect {
        let across = columns(area);
        let wide = (area.w - GAP * (across - 1) as f32) / across as f32;
        let (column, row) = ((slot % across) as f32, (slot / across) as f32);
        Rect::new(area.x + column * (wide + GAP), area.y + row * (PAD_HEIGHT + GAP), wide, PAD_HEIGHT)
    }

    fn slot_at(&self, area: Rect, x: f32, y: f32) -> usize {
        let across = columns(area);
        let column = ((x - area.x) / (area.w / across as f32)).clamp(0.0, across as f32 - 1.0) as usize;
        let row = ((y - area.y + self.scroll.x) / (PAD_HEIGHT + GAP)).max(0.0) as usize;
        row * across + column
    }

    fn draw_board(&mut self, c: &mut Canvas, body: Rect, lift: f32, dt: f32) -> bool {
        let shown = self.shown();
        if self.board.sounds.is_empty() {
            self.draw_empty(c, Rect { y: body.y + lift, ..body });
            return false;
        }
        let slots = shown.len() + self.find.is_empty() as usize;
        let full = slots.div_ceil(columns(body)) as f32 * (PAD_HEIGHT + GAP) - GAP;
        self.scroll.to = self.scroll.to.clamp(0.0, (full - body.h).max(0.0));
        let mut moving = self.scroll.step(dt, 0.24, 1.0);
        let dragged = match self.held {
            Some(Held::Pad { index, moving: true, .. }) => Some(index),
            _ => None,
        };
        let hovered = match self.over {
            Some(Hot::Pad(index) | Hot::StopPad(index)) if dragged.is_none() => Some(index),
            _ => None,
        };
        let mut areas = Vec::with_capacity(shown.len());
        for (slot, index) in shown.iter().copied().enumerate() {
            let rest = Self::slot(body, slot);
            let cursor = self.cursor;
            let pad = &mut self.pads[index];
            (pad.x.to, pad.y.to) = (rest.x, rest.y);
            if Some(index) == dragged {
                (pad.x.x, pad.y.x) = (cursor.0 - rest.w / 2.0, cursor.1 - rest.h / 2.0 + self.scroll.x);
            } else if !std::mem::replace(&mut pad.placed, true) {
                (pad.x, pad.y) = (Spring::at(rest.x), Spring::at(rest.y));
            } else {
                moving |= pad.x.step(dt, 0.28, 0.85) | pad.y.step(dt, 0.28, 0.85);
            }
            pad.glow.to = (Some(index) == hovered || Some(index) == dragged) as u8 as f32;
            moving |= pad.glow.step(dt, 0.2, 1.0) | pad.size.step(dt, 0.3, 0.6);
            let area = Rect::new(pad.x.x, pad.y.x - self.scroll.x + lift, rest.w, rest.h);
            areas.push((index, area));
        }
        let window = Rect::new(0.0, HEADER - 4.0, c.w as f32, body.h + 8.0);
        c.clipped(window, |c| {
            for (index, area) in areas.iter().filter(|(index, area)| Some(*index) != dragged && area.bottom() > window.y && area.y < window.bottom()) {
                self.draw_pad(c, *index, *area);
            }
            if self.find.is_empty() {
                let rest = Self::slot(body, shown.len());
                let area = Rect { y: rest.y - self.scroll.x + lift, ..rest };
                let ink = if self.over == Some(Hot::Add) { theme::ink() } else { theme::faint() };
                c.stroke(area, 16.0, 1.0, theme::line().fade(1.4));
                self.text.draw(c, "\u{E710}", Style::icon(16.0), area.centre(), Align::Centre, ink);
                self.hot.push((area, Hot::Add));
            }
            if let Some((index, area)) = areas.iter().find(|(index, _)| Some(*index) == dragged) {
                self.draw_pad(c, *index, *area);
            }
        });
        // Tiles scrolled half out of view only react where they can be seen.
        for (area, _) in &mut self.hot {
            let (top, bottom) = (area.y.max(window.y), area.bottom().min(window.bottom()));
            (area.y, area.h) = (top, (bottom - top).max(0.0));
        }
        if full > body.h {
            let long = (body.h * body.h / full).max(28.0);
            let y = body.y + (body.h - long) * (self.scroll.x / (full - body.h)).clamp(0.0, 1.0);
            c.fill(Rect::new(c.w as f32 - 12.0, y, 4.0, long), 2.0, theme::shade(40));
        }
        moving
    }

    fn draw_empty(&mut self, c: &mut Canvas, area: Rect) {
        c.fill(area, 18.0, theme::card());
        c.stroke(area, 18.0, 1.0, theme::line());
        let (x, y) = area.centre();
        self.text.draw(c, "\u{E710}", Style::icon(20.0), (x, y - 34.0), Align::Centre, if self.over == Some(Hot::Add) { theme::accent() } else { theme::faint() });
        self.text.draw(c, "Drop sounds here", Style::ui(16.0, 600), (x, y + 2.0), Align::Centre, theme::ink());
        self.text.draw(c, "or click to choose files", PLAIN, (x, y + 27.0), Align::Centre, theme::muted());
        self.hot.push((area, Hot::Add));
    }

    fn draw_pad(&mut self, c: &mut Canvas, index: usize, rest: Rect) {
        let (sound, pad) = (&self.board.sounds[index], &self.pads[index]);
        let glow = pad.glow.x.clamp(0.0, 1.0);
        let area = Rect::around(rest.centre().0, rest.centre().1, rest.w * pad.size.x, rest.h * pad.size.x);
        if glow > 0.01 {
            c.shadow(Rect { y: area.y + 3.0, ..area }, 16.0, 12.0, rgba(0x000000, 26).fade(glow));
        }
        c.fill(area, 16.0, theme::card());
        let at = self.playing.iter().rev().find(|(id, _)| *id == pad.id).map(|(_, at)| *at);
        if let Some(at) = at {
            let part = if sound.seconds > 0.0 { (at / sound.seconds).clamp(0.0, 1.0) } else { 1.0 };
            c.clipped(Rect { w: area.w * part, ..area }, |c| c.fill(area, 16.0, theme::tint(0.16)));
        }
        let asking = self.asking == Some(Ask::Pad(index));
        let edge = if at.is_some() || asking { theme::accent().fade(0.7) } else { theme::line() };
        c.stroke(area, 16.0, 1.0, edge);

        let (left, right) = (area.x + 15.0, area.right() - 15.0);
        let (top, low) = (area.y + 27.0, area.bottom() - 23.0);
        self.hot.push((rest, Hot::Pad(index)));
        match &self.renaming {
            Some((renamed, input)) if *renamed == index => input.draw(c, &mut self.text, STRONG, Rect::new(left, top - 11.0, right - left, 22.0), theme::ink()),
            _ => _ = self.text.draw_fit(c, &sound.name, STRONG, (left, top - 0.5), right - left, theme::ink()),
        }
        if asking {
            self.text.draw(c, "Press a key", SMALL, (left, low - 0.5), Align::Left, theme::accent());
            return;
        }
        let time = match at {
            Some(at) if sound.seconds > 0.0 => clock((sound.seconds - at).max(0.0)),
            _ if sound.seconds > 0.0 => clock(sound.seconds),
            _ => String::new(),
        };
        let mut x = left + self.text.draw(c, &time, SMALL, (left, low - 0.5), Align::Left, if at.is_some() { theme::accent() } else { theme::muted() });
        if sound.repeat {
            self.text.draw(c, "\u{E8EE}", Style::icon(11.0), (x + 13.0, low), Align::Centre, theme::faint());
            x += 22.0;
        }
        if at.is_some() {
            let button = Rect::around(right - 5.0, low, 26.0, 26.0);
            if self.over == Some(Hot::StopPad(index)) {
                c.fill(button, 9.0, theme::hover());
            }
            c.fill(Rect::around(button.centre().0, low, 9.0, 9.0), 2.0, theme::accent());
            self.hot.push((button, Hot::StopPad(index)));
        } else if let Some(key) = sound.key {
            let name = self.text.fit(&native::key_name(key), SMALL, right - x - 10.0);
            self.text.draw(c, &name, SMALL, (right, low - 0.5), Align::Right, theme::faint());
        }
    }

    // The mix page.

    fn draw_mix(&mut self, c: &mut Canvas, body: Rect) {
        card(c, body);
        let used = self.board.levels[APP].on && self.board.live || self.hears_app();
        let app = match (used, self.hearing) {
            (false, _) => "Choose an app",
            (_, Hearing::Closed) => "Not open",
            (_, Hearing::Quiet) => "Quiet",
            (_, Hearing::Playing) => "Playing",
        };
        let rows = [
            ("\u{EC4F}", apps::title(&self.board.app), app.to_string()),
            ("\u{F0E2}", "Board".into(), "Your sounds".into()),
            ("\u{E720}", "My voice".into(), "Your mic".into()),
            ("\u{E7F6}", "Headphones".into(), self.speaker_name.clone()),
        ];
        let tall = body.h / rows.len() as f32;
        for (row, (glyph, title, under)) in rows.into_iter().enumerate() {
            let y = body.y + tall * (row as f32 + 0.5);
            if row > 0 {
                let edge = if row == EAR { 0.0 } else { 62.0 };
                c.fill(Rect::new(body.x + edge + 1.0, (y - tall / 2.0).round(), body.w - edge - 2.0, 1.0), 0.0, theme::line());
            }
            let level = self.board.levels[row];
            let ink = if level.on { theme::ink() } else { theme::faint() };
            self.text.draw(c, glyph, Style::icon(18.0), (body.x + 34.0, y), Align::Centre, ink);
            let x = body.x + 64.0;
            let slider = Rect::new(body.x + (body.w * 0.34).max(210.0), y - 16.0, 0.0, 32.0);
            let slider = Rect { w: body.right() - 142.0 - slider.x, ..slider };
            self.text.draw_fit(c, &title, STRONG, (x, y - 10.5), slider.x - x - 26.0, ink);
            let wide = self.text.draw_fit(c, &under, SMALL, (x, y + 10.0), slider.x - x - 40.0, theme::muted());
            if row == APP || row == EAR {
                let area = Rect::new(x - 8.0, y - 24.0, slider.x - x - 8.0, 48.0);
                let ink = if self.over == Some(Hot::Pick(row)) { theme::ink() } else { theme::faint() };
                self.text.draw(c, "\u{E70D}", Style::icon(8.0), (x + wide + 11.0, y + 11.0), Align::Centre, ink);
                self.hot.push((area, Hot::Pick(row)));
            }
            let sound = if level.on { self.levels[row] } else { 0.0 };
            self.draw_slider(c, slider, Knob::Level(row), Some(sound), level.on);
            let percent = format!("{:.0}%", level.volume * 100.0);
            let ink = if level.volume > 1.0 && level.on { theme::accent() } else { theme::muted() };
            self.text.draw(c, &percent, SMALL, (body.right() - 86.0, y - 0.5), Align::Right, ink);
            self.draw_switch(c, body.right() - 62.0, y, row);
        }
    }

    fn draw_switch(&mut self, c: &mut Canvas, x: f32, y: f32, row: usize) {
        let t = self.switches[row].x;
        let track = Rect::new(x, y - 11.0, 38.0, 22.0);
        c.fill(track, 11.0, theme::shade(34));
        c.fill(track, 11.0, theme::accent().fade(t.clamp(0.0, 1.0)));
        c.fill(Rect::around(track.x + 11.0 + 16.0 * t, y, 18.0, 18.0), 9.0, theme::WHITE);
        self.hot.push((track.inset(-8.0), Hot::Switch(row)));
    }

    /// `sound` fills the slider as far as it is loud right now; without it the fill is solid.
    fn draw_slider(&mut self, c: &mut Canvas, area: Rect, knob: Knob, sound: Option<f32>, on: bool) {
        let (place, y) = (self.value(knob), area.centre().1);
        let line = Rect::new(area.x, y - 3.0, area.w, 6.0);
        c.fill(line, 3.0, theme::shade(14));
        let ink = if on { theme::accent() } else { theme::faint() };
        let long = |part: f32| Rect { w: (line.w * place * part).max(6.0), ..line };
        match sound {
            Some(sound) => {
                c.fill(long(1.0), 3.0, ink.fade(0.32));
                // Ears hear in steps, so 50 dB are spread evenly along the slider.
                let heard = 1.0 + 20.0 * sound.max(1e-6).log10() / 50.0;
                if heard > 0.02 {
                    c.fill(long(heard.min(1.0)), 3.0, ink);
                }
                c.fill(Rect::around(line.x + line.w * NORMAL, y, 2.0, 6.0), 0.0, theme::card());
            }
            None if place > 0.0 => c.fill(long(1.0), 3.0, ink),
            None => {}
        }
        let active = self.over == Some(Hot::Slider(knob)) || matches!(self.held, Some(Held::Slider(held, _)) if held == knob);
        let size = if active { 18.0 } else { 16.0 };
        let dot = Rect::around(line.x + line.w * place, y, size, size);
        c.shadow(Rect { y: dot.y + 1.0, ..dot }, size / 2.0, 3.0, rgba(0x000000, 46));
        c.fill(dot, size / 2.0, theme::WHITE);
        self.hot.push((area.inset(-8.0), Hot::Slider(knob)));
    }

    // The equaliser page.

    fn graph_area(&self, (w, h): (f32, f32)) -> Rect {
        let body = body(w, h);
        Rect::new(body.x + 1.0, body.y + 34.0, body.w - 2.0, body.h - 154.0)
    }

    fn draw_tone(&mut self, c: &mut Canvas, body: Rect) {
        card(c, body);
        let lift = body.y - HEADER;
        let area = self.graph_area((c.w as f32, c.h as f32));
        let area = Rect { y: area.y + lift, ..area };
        let height = |db: f32| ((db - LOWEST) / SPAN).clamp(0.0, 1.0);
        c.fill(Rect::new(area.x + 23.0, (area.bottom() - area.h * height(0.0)).round(), area.w - 46.0, 1.0), 0.0, theme::line());
        let line: Vec<f32> = self.curve.iter().map(|db| height(*db)).collect();
        c.clipped(area, |c| c.graph(area, &line, 2.4, theme::accent()));

        for (band, middle) in BANDS.iter().enumerate() {
            let x = area.x + area.w * (band as f32 + 0.5) / BANDS.len() as f32;
            let place = (band as f32 + 0.5) / BANDS.len() as f32 * (line.len() - 1) as f32;
            let (low, high) = (line[place as usize], line[(place as usize + 1).min(line.len() - 1)]);
            let y = area.bottom() - area.h * (low + (high - low) * place.fract());
            let held = matches!(self.held, Some(Held::Dot { band: other, .. }) if other == band);
            let active = held || self.held.is_none() && self.over == Some(Hot::Dot(band));
            let size = if active { 18.0 } else { 14.0 };
            c.fill(Rect::around(x, y, size, size), size / 2.0, theme::card());
            c.stroke(Rect::around(x, y, size, size), size / 2.0, 2.4, theme::accent());
            if active {
                self.text.draw(c, &decibels(self.board.tone.bands[band]), Style::ui(12.0, 600), (x, (y - 22.0).max(body.y + 14.0)), Align::Centre, theme::ink());
            }
            let name = if *middle < 1000.0 { format!("{middle}") } else { format!("{}k", middle / 1000.0) };
            self.text.draw(c, &name, SMALL, (x, area.bottom() + 20.0), Align::Centre, theme::faint());
            self.hot.push((Rect::new(x - 26.0, area.y - 10.0, 52.0, area.h + 40.0), Hot::Dot(band)));
        }

        let y = body.bottom() - 42.0;
        c.fill(Rect::new(body.x + 1.0, y - 42.0, body.w - 2.0, 1.0), 0.0, theme::line());
        let half = body.w / 2.0;
        for (i, (name, knob, db)) in [("Bass", Knob::Bass, self.board.tone.bass), ("Boost", Knob::Boost, self.board.tone.boost)].into_iter().enumerate() {
            let x = body.x + half * i as f32;
            self.text.draw(c, name, STRONG, (x + 28.0, y - 0.5), Align::Left, theme::ink());
            self.draw_slider(c, Rect::new(x + 88.0, y - 16.0, half - 176.0, 32.0), knob, None, true);
            let ink = if db > 0.0 { theme::accent() } else { theme::muted() };
            self.text.draw(c, &decibels(db), SMALL, (x + half - 28.0, y - 0.5), Align::Right, ink);
        }

        if self.board.tone != Tone::default() {
            let wide = self.text.width("Reset", SMALL);
            let spot = Rect::new(body.right() - wide - 40.0, body.y + 12.0, wide + 24.0, 26.0);
            c.fill(spot, 13.0, if self.over == Some(Hot::Reset) { theme::press() } else { theme::hover() });
            self.text.draw(c, "Reset", SMALL, (spot.centre().0, spot.centre().1 - 0.5), Align::Centre, theme::ink());
            self.hot.push((spot, Hot::Reset));
        }
    }
}

fn body(w: f32, h: f32) -> Rect {
    Rect::new(EDGE, HEADER, w - EDGE * 2.0, h - HEADER - FOOTER)
}

fn columns(area: Rect) -> usize {
    (((area.w + GAP) / (PAD_WIDTH + GAP)) as usize).max(1)
}

fn card(c: &mut Canvas, r: Rect) {
    c.fill(r, 18.0, theme::card());
    c.stroke(r, 18.0, 1.0, theme::line());
}

/// The sound files behind something that was dropped, looking a few folders deep.
fn gather(path: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if !path.is_dir() {
        if decode::is_sound(path) {
            found.push(path.into());
        }
        return;
    }
    let mut inside: Vec<PathBuf> = std::fs::read_dir(path).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    inside.sort();
    inside.iter().filter(|path| depth < 3 || !path.is_dir()).take_while(|_| found.len() < 500).collect::<Vec<_>>().into_iter().for_each(|path| gather(path, depth + 1, found));
}

fn volume_at(place: f32) -> f32 {
    let volume = if place <= NORMAL { place / NORMAL } else { 1.0 + (place - NORMAL) / (1.0 - NORMAL) * (MOST - 1.0) };
    let rounded = (volume * 20.0).round() / 20.0;
    // Normal loudness is easy to find again.
    if (place - NORMAL).abs() < 0.02 { 1.0 } else { rounded }
}

fn place_of(volume: f32) -> f32 {
    if volume <= 1.0 { volume * NORMAL } else { NORMAL + (volume - 1.0) / (MOST - 1.0) * (1.0 - NORMAL) }
}

/// The tone at a place on the equaliser, from 0 at the left to 1 at the right.
fn hertz(place: f32) -> f32 {
    let at = (place * BANDS.len() as f32 - 0.5).clamp(-0.5, BANDS.len() as f32 - 0.5);
    let band = (at.floor().max(0.0) as usize).min(BANDS.len() - 2);
    let (low, high) = (BANDS[band].ln(), BANDS[band + 1].ln());
    (low + (high - low) * (at - band as f32)).exp()
}

fn decibels(db: f32) -> String {
    if db == 0.0 { "0 dB".into() } else { format!("{db:+} dB") }
}

fn clock(seconds: f32) -> String {
    let seconds = seconds.round().max(1.0) as u32;
    match seconds / 3600 {
        0 => format!("{}:{:02}", seconds / 60, seconds % 60),
        hours => format!("{hours}:{:02}:{:02}", seconds / 60 % 60, seconds % 60),
    }
}

/// `--shot PAGE FILE`: draws a page with made-up contents, without opening a window or any device.
pub fn shot(page: &str, path: &str) {
    kit::settings::Settings::load();
    let mut board = Board { live: page != "empty", ..Default::default() };
    if page != "empty" {
        let names = [("Air horn", 2.1), ("Bruh", 1.2), ("Vine boom", 1.6), ("Rizz", 8.4), ("Crickets in an empty room at night", 12.0), ("Bass drop", 6.3), ("Sad violin", 9.8), ("Airport announcement", 4.0), ("Night drive mix", 3754.0), ("Taco bell", 1.9), ("Applause", 7.0)];
        board.sounds = names.iter().map(|(name, seconds)| Sound { seconds: *seconds, ..Sound::new(format!("C:\\{name}.mp3").into()) }).collect();
        board.sounds[0].key = Some(Key { code: VK_NUMPAD1.0, with: 0 });
        board.sounds[2].key = Some(Key { code: VK_F6.0, with: 0 });
        board.sounds[9].key = Some(Key { code: VK_B.0, with: (MOD_CONTROL | MOD_SHIFT).0 });
        board.sounds[7].repeat = true;
        board.levels[0].volume = 1.8;
        board.levels[2].on = false;
        board.tone = Tone { bands: [4.0, 2.0, -3.0, 0.0, 1.5, 3.0, 5.0], bass: 9.0, boost: 6.0 };
    }
    let mut window = Window::new(Page::named(page), board, None);
    window.speaker_name = "Speakers (2- Focusrite USB Audio)".into();
    (window.hearing, window.mic_in_use, window.levels) = (Hearing::Playing, true, [0.5, 0.08, 0.2, 0.08]);
    if page != "empty" {
        window.playing = vec![(6, 2.6)];
    }
    let mut canvas = Canvas::new(WIDTH, HEIGHT);
    window.draw(&mut canvas, 0.0);
    window.over = Some(match window.page {
        Page::Board => Hot::Pad(1),
        Page::Mix => Hot::Slider(Knob::Level(APP)),
        Page::Tone => Hot::Dot(2),
    });
    while window.draw(&mut canvas, 1.0 / 60.0) {}
    let _ = canvas.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(count: usize) -> Board {
        let sounds = (0..count).map(|i| Sound { seconds: 3.0, ..Sound::new(format!("C:\\sound {i}.mp3").into()) }).collect();
        Board { sounds, ..Default::default() }
    }

    #[test]
    fn sliders_go_back_to_where_they_were_put() {
        for volume in [0.0, 0.25, 0.5, 1.0, 1.5, 2.0, 4.0] {
            assert!((volume_at(place_of(volume)) - volume).abs() < 0.001, "{volume}");
        }
        assert_eq!(volume_at(NORMAL + 0.015), 1.0);
    }

    #[test]
    fn the_equaliser_runs_from_low_to_high() {
        for (i, middle) in BANDS.iter().enumerate() {
            let place = (i as f32 + 0.5) / BANDS.len() as f32;
            assert!((hertz(place) / middle - 1.0).abs() < 0.01);
        }
        assert!((0..100).all(|i| hertz(i as f32 / 100.0) < hertz((i + 1) as f32 / 100.0)));
        assert!(hertz(0.0) > 20.0 && hertz(1.0) < 24_000.0);
    }

    #[test]
    fn times_and_decibels_read_well() {
        assert_eq!([0.4, 61.0, 3754.0].map(clock), ["0:01", "1:01", "1:02:34"]);
        assert_eq!([0.0, 6.0, -2.5].map(decibels), ["0 dB", "+6 dB", "-2.5 dB"]);
    }

    fn draws_at_any_size(page: Page) {
        for count in [0, 1, 60] {
            let mut window = Window::new(page, full(count), None);
            for (w, h) in [(620, 420), (860, 540), (1900, 1000)] {
                let mut canvas = Canvas::new(w, h);
                window.pads.iter_mut().for_each(|pad| pad.placed = false);
                for scroll in [-500.0, 200.0, 1e9] {
                    window.scroll.to = scroll;
                    (0..40).for_each(|_| _ = window.draw(&mut canvas, 0.03));
                    let inside = |r: &Rect| r.h == 0.0 || r.x > -1.0 && r.right() < w as f32 + 1.0 && r.y > -1.0 && r.bottom() < h as f32 + 1.0;
                    let outside = window.hot.iter().find(|(r, _)| !inside(r));
                    assert!(outside.is_none(), "{page:?} with {count}: {:?} leaves a {w}x{h} window", outside.map(|found| found.1));
                }
            }
        }
    }

    #[test]
    fn the_board_draws_at_any_size() {
        draws_at_any_size(Page::Board);
    }

    #[test]
    fn the_mix_draws_at_any_size() {
        draws_at_any_size(Page::Mix);
    }

    #[test]
    fn the_equaliser_draws_at_any_size() {
        draws_at_any_size(Page::Tone);
    }

    #[test]
    fn typing_finds_sounds() {
        let mut window = Window::new(Page::Board, full(12), None);
        "ND 1".chars().for_each(|letter| window.letter(letter));
        assert_eq!(window.shown(), [1, 10, 11]);
        window.say("something else");
        window.letter('x');
        assert_eq!(window.status(), "ND 1x, nothing found");
        window.asking = Some(Ask::Pad(0));
        window.letter('y');
        assert_eq!(window.find, "ND 1x", "a letter pressed as a shortcut is not a search");
    }

    /// `cargo test -p ksound cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn frame_cost() {
        for page in [Page::Board, Page::Mix, Page::Tone] {
            let mut window = Window::new(page, full(20), None);
            let mut canvas = Canvas::new(WIDTH, HEIGHT);
            (0..60).for_each(|_| _ = window.draw(&mut canvas, 0.03));
            let start = Instant::now();
            (0..200).for_each(|_| _ = window.draw(&mut canvas, 0.005));
            println!("{page:?}: {:.2} ms a frame", start.elapsed().as_secs_f64() * 5.0);
        }
    }
}
