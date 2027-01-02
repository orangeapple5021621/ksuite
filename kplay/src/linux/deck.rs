//! Plays one file on a thread of its own. The sound says what time it is, and the pictures of a film follow it.

use crate::news::{News, NEWS};
use crate::sound::{self, Sound};
use crate::words::{self, Line};
use crate::{files, sun};
use kit::ffmpeg::{self, Running, Tool};
use kit::songs::{Piped, Song, Source};
use kit::sound::{default_id, Frame, Speaker, IN_STORE};
use kit::Win;
use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use super::film::{self, Picture};
use super::probe::{self, About};
use super::stretch::Stretch;
use windows::Win32::Foundation::HWND;

pub struct State {
    pub plays: bool,
    pub has_ended: bool,
    /// Where it shall go.
    pub goal: Option<Duration>,
    /// Which of its sounds is heard, and which one shall be.
    pub sound: usize,
    pub wanted_sound: Option<usize>,
    pub volume: f32,
    pub speed: f32,
    pub about: About,
    pub is_open: bool,
    /// Where it was, and since when it goes on from there. It stands still without that.
    at: Duration,
    since: Option<Instant>,
    /// Counts how often it went somewhere else.
    turn: u32,
    /// Since when the sound waits for the first picture.
    waits: Option<Instant>,
    film_is_over: bool,
    /// How much room there is for the film, and since when.
    area: (u32, u32),
    sized: Instant,
    words: Option<u32>,
    lines: Vec<Line>,
    pub said: String,
}

impl State {
    pub fn now(&self) -> Duration {
        self.goal.unwrap_or_else(|| self.at + self.since.map_or(Duration::ZERO, |since| since.elapsed().mul_f32(self.speed)))
    }
}

/// How the pictures are wanted: from where on, and how large.
#[derive(Clone, PartialEq)]
pub struct Turn {
    number: u32,
    pub from: Duration,
    pub size: (u32, u32),
}

pub enum When {
    Now,
    TooLate,
    /// It went somewhere else, or is to be larger or smaller.
    Never,
}

pub struct Deck {
    pub path: PathBuf,
    window: isize,
    ticket: isize,
    /// Rings at the one who tells other programs what plays.
    bell: Arc<UnixStream>,
    state: Mutex<State>,
    change: Condvar,
    is_over: AtomicBool,
    tools: Mutex<Vec<Weak<Mutex<std::process::Child>>>>,
    pub picture: Mutex<Picture>,
    /// The window has shown the last picture.
    pub is_seen: AtomicBool,
}

/// What is new for the one who plays.
struct Orders {
    sound: Option<usize>,
    plays: bool,
    speed: f32,
    volume: f32,
}

/// How long it may take until the window has settled on a size.
const SETTLED: Duration = Duration::from_millis(250);

impl Deck {
    pub fn new(path: &Path, win: Win, ticket: isize, bell: Arc<UnixStream>, volume: f32, area: (u32, u32)) -> Self {
        let state = State {
            plays: false,
            has_ended: false,
            goal: None,
            sound: 0,
            wanted_sound: None,
            volume,
            speed: 1.0,
            about: About::default(),
            is_open: false,
            at: Duration::ZERO,
            since: None,
            turn: 0,
            waits: None,
            film_is_over: false,
            area,
            sized: Instant::now(),
            words: None,
            lines: Vec::new(),
            said: String::new(),
        };
        Self {
            path: path.into(),
            window: win.hwnd.0 as isize,
            ticket,
            bell,
            state: Mutex::new(state),
            change: Condvar::new(),
            is_over: AtomicBool::new(false),
            tools: Mutex::default(),
            picture: Mutex::default(),
            is_seen: AtomicBool::new(true),
        }
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// Lets the state be changed, and wakes up those who wait for that.
    pub fn change<T>(&self, how: impl FnOnce(&mut State) -> T) -> T {
        let result = how(&mut self.state());
        self.change.notify_all();
        result
    }

    pub fn tell(&self, news: News) {
        if self.is_over.load(SeqCst) {
            return;
        }
        Win { hwnd: HWND(self.window as *mut _) }.post(NEWS, news as usize, self.ticket);
        if matches!(news, News::Opened | News::State | News::Ended | News::There) {
            let _ = (&*self.bell).write(&[1]);
        }
    }

    fn watch_over(&self, tool: &Running) {
        let mut tools = self.tools.lock().unwrap();
        tools.retain(|tool| tool.strong_count() > 0);
        tools.push(Arc::downgrade(tool));
        // It may have been closed just before.
        if self.is_over.load(SeqCst) {
            ffmpeg::end(tool);
        }
    }

    /// Starts something that this deck can end.
    pub fn start(&self, command: Command) -> Option<Tool> {
        Tool::start(command, &|tool| self.watch_over(tool))
    }

    fn piped(self: &Arc<Self>, sound: usize) -> Box<dyn Source> {
        let deck = self.clone();
        Box::new(Piped::new(&self.path, sound, Box::new(move |tool| deck.watch_over(tool))))
    }

    pub fn end(&self) {
        self.is_over.store(true, SeqCst);
        self.change.notify_all();
        self.tools.lock().unwrap().iter().filter_map(Weak::upgrade).for_each(|tool| ffmpeg::end(&tool));
    }

    pub fn go(&self, to: Duration) {
        self.change(|state| (state.goal, state.has_ended) = (Some(to), false));
    }

    // ---- the film ----

    pub fn place(&self, area: (u32, u32)) {
        self.change(|state| {
            if state.area != area {
                (state.area, state.sized) = (area, Instant::now());
            }
        });
    }

    fn size(state: &State) -> Option<(u32, u32)> {
        let (film, (w, h)) = (state.about.film?, state.area);
        let grow = (w as f32 / film.w as f32).min(h as f32 / film.h as f32);
        (w > 0 && h > 0).then(|| [film.w, film.h].map(|long| (long as f32 * grow).round().max(1.0) as u32).into())
    }

    /// Waits until pictures are wanted, other ones than before. None if it is over.
    pub fn next_turn(&self, before: Option<&Turn>) -> Option<Turn> {
        let mut state = self.state();
        loop {
            if self.is_over.load(SeqCst) {
                return None;
            }
            let wanted = Self::size(&state).map(|size| Turn { number: state.turn, from: state.now(), size });
            let is_new = |turn: &Turn| before.is_none_or(|before| before.number != turn.number || before.size != turn.size && state.sized.elapsed() >= SETTLED);
            if let Some(turn) = wanted.filter(is_new) {
                return Some(turn);
            }
            state = self.change.wait_timeout(state, SETTLED).unwrap().0;
        }
    }

    /// Waits until it is time for a picture.
    pub fn when(&self, turn: &Turn, count: u64, rate: f32) -> When {
        /// Even a PC that is too slow for a film shows something of it.
        const AT_LEAST: u64 = 6;
        let due = turn.from + Duration::from_secs_f64(count as f64 / rate as f64);
        let mut state = self.state();
        loop {
            let has_size = state.sized.elapsed() < SETTLED || Self::size(&state) == Some(turn.size);
            if self.is_over.load(SeqCst) || state.turn != turn.number || !has_size {
                return When::Never;
            }
            let now = state.now();
            if count == 0 || now >= due {
                let is_late = now.saturating_sub(due).as_secs_f32() > 1.5 / rate;
                return if is_late && count % AT_LEAST != 0 { When::TooLate } else { When::Now };
            }
            let wait = if state.since.is_some() { (due - now).div_f32(state.speed).min(SETTLED) } else { SETTLED };
            state = self.change.wait_timeout(state, wait).unwrap().0;
        }
    }

    pub fn show(&self, picture: &mut Picture, turn: &Turn) {
        std::mem::swap(&mut *self.picture.lock().unwrap(), picture);
        if self.is_seen.swap(false, SeqCst) {
            self.tell(News::Picture);
        }
        self.arrive(turn);
    }

    /// The first picture of a turn is there, or there is none.
    fn arrive(&self, turn: &Turn) {
        if self.change(|state| state.turn == turn.number && state.waits.take().is_some()) {
            self.tell(News::There);
        }
    }

    pub fn film_is_over(&self, turn: &Turn) {
        self.change(|state| state.film_is_over |= state.turn == turn.number);
        self.arrive(turn);
    }

    // ---- what is said ----

    pub fn show_words(self: &Arc<Self>, which: Option<u32>) {
        self.change(|state| (state.words, state.lines, state.said) = (which, Vec::new(), String::new()));
        if let Some(which) = which {
            let deck = self.clone();
            std::thread::spawn(move || film::read_words(deck, which));
        }
    }

    /// False if nobody wants them any more.
    pub fn take_words(&self, which: u32, lines: Vec<Line>) -> bool {
        self.change(|state| {
            let is_wanted = state.words == Some(which);
            if is_wanted {
                state.lines = lines;
            }
            is_wanted
        })
    }

    pub fn set_speed(&self, speed: f32) {
        self.change(|state| {
            // So far it went at another one.
            (state.at, state.since) = (state.now(), state.since.map(|_| Instant::now()));
            state.speed = speed;
        });
    }

    fn speak(&self) {
        let has_changed = {
            let mut state = self.state();
            if state.words.is_none() {
                return;
            }
            let (said, _) = words::said(&state.lines, state.now());
            let has_changed = said != state.said;
            state.said = said;
            has_changed
        };
        if has_changed {
            self.tell(News::Said);
        }
    }

    // ---- the sound ----

    fn open(self: &Arc<Self>) -> Option<Box<dyn Source>> {
        let own = |source: Box<dyn Source>, length| (source, About { length, sounds: vec![String::new()], ..About::default() });
        let song = || match () {
            _ if files::is_far(&self.path) => None,
            _ if files::is_from_sun(&self.path) => sun::Song::open(&self.path).map(|song| {
                let length = Sound::length(&song);
                own(Box::new(song), length)
            }),
            _ if files::is_song(&self.path) => Song::open(&self.path).map(|song| {
                let length = song.length;
                own(Box::new(song), length)
            }),
            _ => None,
        };
        let (source, about) = song().or_else(|| {
            let mut said = String::new();
            self.start(probe::command(&self.path)?)?.read_to_string(&mut said).ok()?;
            let about = About::read(&said)?;
            let source: Box<dyn Source> = if about.sounds.is_empty() { Box::new(Silence) } else { self.piped(0) };
            Some((source, about))
        })?;
        self.change(|state| {
            state.waits = about.film.map(|_| Instant::now());
            (state.about, state.is_open) = (about, true);
        });
        Some(source)
    }

    /// Waits until there is something to do, which includes to stop if it `played` so far. None if it is over.
    fn orders(&self, played: bool) -> Option<Orders> {
        /// A film that is this slow is heard before it is seen.
        const PATIENCE: Duration = Duration::from_secs(6);
        let mut state = self.state();
        loop {
            if self.is_over.load(SeqCst) {
                return None;
            }
            let waits = state.waits.is_some_and(|since| since.elapsed() < PATIENCE);
            let plays = state.plays && !state.has_ended && !waits;
            if state.goal.is_some() || state.wanted_sound.is_some() || plays || played {
                if !plays {
                    (state.at, state.since) = (state.now(), None);
                }
                return Some(Orders { sound: state.wanted_sound.take(), plays, speed: state.speed, volume: state.volume });
            }
            state = self.change.wait_timeout(state, Duration::from_secs(1)).unwrap().0;
        }
    }

    pub fn run(self: Arc<Self>) {
        let Some(mut source) = self.open() else {
            self.state().plays = false;
            return self.tell(News::Failed);
        };
        let film = self.state().about.film;
        if let Some(film) = film {
            let deck = self.clone();
            std::thread::spawn(move || film::show(deck, film));
        }
        self.tell(News::Opened);
        let mut hand = Hand::new(source.rate());
        while let Some(orders) = self.orders(hand.plays) {
            if let Some(sound) = orders.sound.filter(|sound| *sound < self.state().about.sounds.len()) {
                source = self.piped(sound);
                self.change(|state| {
                    state.sound = sound;
                    state.goal.get_or_insert(state.now());
                });
            }
            let goal = self.state().goal;
            if let Some(goal) = goal {
                source.go(goal);
                hand.go(goal);
                self.change(|state| {
                    // By now it may be another one.
                    if state.goal == Some(goal) {
                        state.goal = None;
                    }
                    (state.at, state.since, state.film_is_over) = (goal, None, false);
                    state.turn += 1;
                    state.waits = film.map(|_| Instant::now());
                });
                if film.is_none() {
                    self.tell(News::There);
                }
                continue;
            }
            if !orders.plays {
                hand.rest();
                continue;
            }
            let place = hand.play(&mut *source, orders.speed, orders.volume);
            let is_done = self.change(|state| {
                if state.goal.is_some() {
                    return false;
                }
                (state.at, state.since) = (place, Some(Instant::now()));
                let length = state.about.length;
                (hand.is_done() || source.is_silent()) && (film.is_none() || state.film_is_over || !length.is_zero() && place >= length)
            });
            self.speak();
            if is_done {
                // What was handed over last is still to be heard.
                std::thread::sleep(hand.delay());
                let has_ended = self.change(|state| {
                    let has_ended = state.goal.is_none();
                    if has_ended {
                        (state.has_ended, state.since) = (true, None);
                        state.at = state.at.max(state.about.length);
                    }
                    has_ended
                });
                if has_ended {
                    self.tell(News::Ended);
                }
            }
        }
    }
}

enum Out {
    Speaker(Speaker),
    /// Time goes on, too, where nothing can be heard.
    Nowhere(Instant),
}

/// Hands sound to the speakers.
struct Hand {
    rate: u32,
    out: Option<Out>,
    plays: bool,
    stretch: Stretch,
    ready: VecDeque<Frame>,
    /// The sound is over, and for how long there was none since.
    is_over: bool,
    silent: Duration,
    loud: Option<f32>,
}

impl Hand {
    fn new(rate: u32) -> Self {
        Self { rate, out: None, plays: false, stretch: Stretch::new(rate), ready: VecDeque::new(), is_over: false, silent: Duration::ZERO, loud: None }
    }

    fn go(&mut self, to: Duration) {
        if let Some(Out::Speaker(speaker)) = &self.out {
            let _ = speaker.forget();
        }
        self.stretch.go(to);
        self.ready.clear();
        (self.is_over, self.silent) = (false, Duration::ZERO);
    }

    fn is_done(&self) -> bool {
        self.is_over && self.ready.is_empty()
    }

    /// How long it takes from here to the ear.
    fn delay(&self) -> Duration {
        if matches!(self.out, Some(Out::Speaker(_))) { IN_STORE } else { Duration::ZERO }
    }

    fn rest(&mut self) {
        self.plays = false;
        if let Some(Out::Speaker(speaker)) = &self.out {
            let _ = speaker.pause(true);
        }
    }

    /// Plays the next piece and says where it is by now.
    fn play(&mut self, source: &mut dyn Source, speed: f32, volume: f32) -> Duration {
        const PIECE: Duration = Duration::from_millis(20);
        let nowhere = || Out::Nowhere(Instant::now());
        let out = self.out.take().unwrap_or_else(|| {
            let speaker = (!source.is_silent()).then(|| Speaker::for_music(&default_id(false).unwrap_or_default(), self.rate).ok()).flatten();
            speaker.map_or_else(nowhere, Out::Speaker)
        });
        let goes_on = std::mem::replace(&mut self.plays, true);
        self.out = match out {
            // If the speakers are gone, others are looked for.
            Out::Speaker(speaker) => {
                let plays = if goes_on { Ok(()) } else { speaker.pause(false) };
                plays.and_then(|_| speaker.play(|room| self.fill(room, source, speed, volume))).is_ok().then_some(Out::Speaker(speaker))
            }
            Out::Nowhere(last) => {
                std::thread::sleep(PIECE);
                let long = last.elapsed().min(PIECE * 4);
                self.fill(&mut vec![[0.0; 2]; (long.as_secs_f32() * self.rate as f32) as usize], source, speed, volume);
                Some(nowhere())
            }
        };
        let waiting = Duration::from_secs_f64(self.ready.len() as f64 / self.rate as f64) + self.delay();
        (self.stretch.place() + self.silent).saturating_sub(waiting.mul_f32(speed))
    }

    fn fill(&mut self, room: &mut [Frame], source: &mut dyn Source, speed: f32, volume: f32) {
        let mut piece = Vec::new();
        while self.ready.len() < room.len() && !self.is_over {
            piece.clear();
            self.is_over = !self.stretch.more(speed, source, &mut piece);
            self.ready.extend(&piece);
        }
        // Another volume comes gently, or it would click.
        let (from, count) = (self.loud.replace(volume).unwrap_or(volume), room.len() as f32);
        let mut missing = 0;
        for (i, place) in room.iter_mut().enumerate() {
            let loud = from + (volume - from) * i as f32 / count;
            *place = self.ready.pop_front().map_or_else(|| {
                missing += 1;
                [0.0; 2]
            }, |frame| frame.map(|ear| ear * loud));
        }
        self.silent += Duration::from_secs_f64(missing as f64 / self.rate as f64).mul_f32(speed);
    }
}

/// For films without any sound.
struct Silence;

impl Source for Silence {
    fn rate(&self) -> u32 {
        kit::sound::RATE
    }

    fn go(&mut self, _: Duration) {}

    fn more(&mut self, out: &mut Vec<Frame>) -> bool {
        out.extend([[0.0; 2]; 960]);
        true
    }

    fn is_silent(&self) -> bool {
        true
    }
}

/// A song that is unpacked elsewhere in this program.
impl Source for sun::Song {
    fn rate(&self) -> u32 {
        sound::RATE as u32
    }

    fn go(&mut self, to: Duration) {
        Sound::go(self, to);
    }

    fn more(&mut self, out: &mut Vec<Frame>) -> bool {
        let mut room = [[0i16; 2]; 2048];
        let count = self.read(&mut room);
        out.extend(room[..count].iter().map(|moment| moment.map(|ear| ear as f32 / 32768.0)));
        count > 0
    }
}
