//! The window: what the camera sees, and the buttons below it.

use crate::eye::{cameras, Camera, Eye, News, Order, Quality, Source};
use crate::frame::Sight;
use kit::popup::{self, Item, Mark};
use kit::tape::Ear;
use kit::window::{key_down, Pointer};
use kit::{rgba, theme, Align, Button, Canvas, Color, Event, Hit, Rect, Spring, Sprite, Style, Text, Win};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use windows::core::{w, Error, HSTRING};
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::{MF_E_HW_MFT_FAILED_START_STREAMING, MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{FOLDERID_CameraRoll, FOLDERID_Pictures, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 80;
const NEWS: u32 = START + 1;
/// Looks for a camera again while there is none.
const SEARCH: usize = 1;
/// Counts down, and counts a film up.
const TICK: usize = 2;
const HEADER: f32 = 48.0;
const BAR: f32 = 104.0;
const EDGE: f32 = 16.0;
const ROUND: f32 = 14.0;
const SMALL: Style = Style::ui(12.5, 450);
const STRONG: Style = Style::ui(13.0, 600);
const DELAYS: [u32; 4] = [0, 3, 5, 10];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Maximise,
    Minimise,
    Options,
    Shoot,
    Photos,
    Films,
    Delay,
    Pause,
    Last,
    Code,
    Allow,
}

/// What the user has chosen.
#[derive(Clone, PartialEq, Debug)]
struct Taste {
    camera: String,
    quality: Option<Quality>,
    is_mirrored: bool,
    films: bool,
    has_sound: bool,
    delay: u32,
}

impl Taste {
    fn file() -> PathBuf {
        kit::settings::folder().join("camera.txt")
    }

    fn parse(text: &str) -> Self {
        let value = |name: &str| text.lines().find_map(|line| line.split_once(' ').filter(|(own, _)| *own == name)).map(|(_, value)| value);
        let numbers = value("quality").map(|value| value.split(' ').filter_map(|part| part.parse().ok()).collect::<Vec<u32>>());
        Self {
            camera: value("camera").unwrap_or_default().into(),
            quality: numbers.filter(|numbers| numbers.len() == 3).map(|numbers| Quality { w: numbers[0], h: numbers[1], speed: numbers[2] }),
            is_mirrored: value("mirror") != Some("0"),
            films: value("films") == Some("1"),
            has_sound: value("sound") != Some("0"),
            delay: value("delay").and_then(|value| value.parse().ok()).filter(|delay| DELAYS.contains(delay)).unwrap_or(0),
        }
    }

    fn write(&self) -> String {
        let quality = self.quality.map_or(String::new(), |own| format!("quality {} {} {}\n", own.w, own.h, own.speed));
        format!("camera {}\n{quality}mirror {}\nfilms {}\nsound {}\ndelay {}\n", self.camera, self.is_mirrored as u8, self.films as u8, self.has_sound as u8, self.delay)
    }
}

/// What the camera does.
enum State {
    /// It is being looked for, or started.
    Starts,
    On,
    /// Why not, and whether Windows' settings are the reason.
    Off(String, bool),
}

struct Filming {
    is_paused: bool,
    has_sound: bool,
}

pub struct View {
    taste: Taste,
    /// A film that is looked at instead of a camera, for checks.
    instead: Option<PathBuf>,
    eye: Option<Eye>,
    state: State,
    cameras: Vec<Camera>,
    quality: Option<Quality>,
    qualities: Vec<Quality>,
    sight: Sight,
    /// The picture lies here, in the screen's own pixels.
    room: (usize, usize),
    filming: Option<Filming>,
    /// When the photo is taken or the film begins.
    due: Option<Instant>,
    /// The newest photo or film, with a small picture of it.
    last: Option<(PathBuf, Sprite)>,
    code: Option<String>,
    problem: Option<String>,
    is_leaving: bool,
    flash: Spring,
    maximised: bool,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    text: Text,
}

/// Where Windows' camera keeps them too. The folder is only known by its name once it is there.
fn roll() -> PathBuf {
    let made = || Some(kit::folder::known(&FOLDERID_Pictures)?.join("Camera Roll"));
    kit::folder::known(&FOLDERID_CameraRoll).or_else(made).unwrap_or_default()
}

impl View {
    pub fn new(instead: Option<PathBuf>) -> Self {
        Self {
            taste: Taste::parse(&std::fs::read_to_string(Taste::file()).unwrap_or_default()),
            instead,
            eye: None,
            state: State::Starts,
            cameras: Vec::new(),
            quality: None,
            qualities: Vec::new(),
            sight: Sight::default(),
            room: (0, 0),
            filming: None,
            due: None,
            last: None,
            code: None,
            problem: None,
            is_leaving: false,
            flash: Spring::default(),
            maximised: false,
            over: None,
            held: None,
            hot: Vec::new(),
            glow: HashMap::new(),
            text: Text::new(),
        }
    }

    /// Turns the camera on, the chosen one if it is there.
    fn look(&mut self, win: Win) {
        self.sleep();
        self.cameras = cameras();
        let camera = self.cameras.iter().find(|camera| camera.link == self.taste.camera).or(self.cameras.first());
        let source = self.instead.clone().map(Source::Film).or(camera.map(|camera| Source::Camera(camera.link.clone())));
        match source {
            Some(source) => {
                self.state = State::Starts;
                let eye = Eye::open(win, NEWS, source, self.taste.quality);
                eye.room(self.room.0, self.room.1);
                self.eye = Some(eye);
                win.stop_timer(SEARCH);
            }
            None => {
                self.state = State::Off("No camera was found".into(), false);
                win.timer(SEARCH, 3000, 500);
            }
        }
    }

    /// Turns the camera off.
    fn sleep(&mut self) {
        (self.eye, self.code, self.due, self.sight, self.state) = (None, None, None, Sight::default(), State::Starts);
    }

    fn keep(&self) {
        let _ = std::fs::write(Taste::file(), self.taste.write());
    }

    fn is_on(&self) -> bool {
        matches!(self.state, State::On)
    }

    fn hear(&mut self, win: Win) {
        while let Some(news) = self.eye.as_ref().and_then(Eye::news) {
            match news {
                News::On(quality, all) => (self.state, self.quality, self.qualities) = (State::On, Some(quality), all),
                News::Films(has_sound) => self.filming = Some(Filming { is_paused: false, has_sound }),
                News::Code(code) => self.code = code,
                News::Kept(path, Ok(())) => self.kept(win, path),
                News::Kept(path, Err(error)) => {
                    let _ = std::fs::remove_file(path);
                    self.filming = None;
                    self.problem = Some(format!("Could not save it: {}", error.message()));
                }
                News::Off(error) => {
                    self.sleep();
                    self.filming = None;
                    self.state = off(&error);
                    win.timer(SEARCH, 3000, 500);
                }
            }
            if self.is_leaving && self.filming.is_none() {
                return kit::window::quit();
            }
        }
        if let Some(sight) = self.eye.as_ref().and_then(Eye::sight) {
            self.sight = sight;
        }
        self.wind(win);
    }

    fn kept(&mut self, _: Win, path: PathBuf) {
        if is_film(&path) {
            self.filming = None;
        }
        self.last = Some((path, small(&self.sight)));
        self.problem = None;
    }

    fn wind(&self, win: Win) {
        match (self.due.is_some(), self.filming.is_some()) {
            (false, false) => win.stop_timer(TICK),
            (true, _) => win.timer(TICK, 50, 0),
            _ => win.timer(TICK, 250, 50),
        }
        unsafe { SetThreadExecutionState(if self.filming.is_some() { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS }) };
    }

    fn shoot(&mut self) {
        if self.filming.is_some() {
            return self.order(Order::EndFilm);
        }
        if self.due.take().is_some() || !self.is_on() {
            return;
        }
        match self.taste.delay {
            0 => self.take(),
            delay => self.due = Some(Instant::now() + Duration::from_secs(delay as u64)),
        }
    }

    fn take(&mut self) {
        self.problem = None;
        let stamp = kit::clock::local(kit::clock::now());
        let name = format!("{}-{:02}-{:02} {:02}.{:02}.{:02}", stamp.wYear, stamp.wMonth, stamp.wDay, stamp.wHour, stamp.wMinute, stamp.wSecond);
        if self.taste.films {
            let ear = self.taste.has_sound.then_some(Ear::Microphone(None));
            self.order(Order::Film(kit::folder::free(&roll(), &name, "mp4"), ear));
        } else {
            self.order(Order::Photo(kit::folder::free(&roll(), &name, "jpg")));
            self.flash.jump(1.0);
            self.flash.to = 0.0;
        }
    }

    fn order(&self, order: Order) {
        if let Some(eye) = &self.eye {
            eye.order(order);
        }
    }

    fn options(&mut self, win: Win) {
        const MIRROR: u32 = 1;
        const SOUND: u32 = 2;
        const FOLDER: u32 = 3;
        const CAMERA: u32 = 100;
        const QUALITY: u32 = 200;
        let now = self.cameras.iter().position(|camera| camera.link == self.taste.camera).unwrap_or(0);
        let mut items: Vec<Item> = self.cameras.iter().zip(CAMERA..).enumerate().map(|(i, (camera, id))| Item::new(id, camera.name.as_str()).mark(Mark::Dot, i == now)).collect();
        if !items.is_empty() {
            items.push(Item::line());
        }
        if self.qualities.len() > 1 {
            let inside = self.qualities.iter().zip(QUALITY..).map(|(quality, id)| Item::new(id, quality.words()).mark(Mark::Dot, Some(*quality) == self.quality)).collect();
            items.push(Item::new(0, "Quality").glyph("\u{E9E9}").with(inside));
        }
        items.push(Item::new(MIRROR, "Show it like a mirror").mark(Mark::Tick, self.taste.is_mirrored));
        items.push(Item::new(SOUND, "Films with sound").mark(Mark::Tick, self.taste.has_sound));
        items.push(Item::line());
        items.push(Item::new(FOLDER, "Show the folder").glyph("\u{E8B7}"));
        let Some(area) = self.area(Hot::Options) else { return };
        match popup::show(win, win.screen(area.x, area.bottom() + 4.0), items) {
            Some(MIRROR) => self.taste.is_mirrored ^= true,
            Some(SOUND) => self.taste.has_sound ^= true,
            Some(FOLDER) => return show_roll(),
            Some(id) if id >= QUALITY => {
                self.taste.quality = self.qualities.get((id - QUALITY) as usize).copied();
                self.look(win);
            }
            Some(id) if id >= CAMERA => {
                let Some(camera) = self.cameras.get((id - CAMERA) as usize) else { return };
                (self.taste.camera, self.taste.quality) = (camera.link.clone(), None);
                self.look(win);
            }
            _ => return,
        }
        self.keep();
    }

    fn pick_delay(&mut self, win: Win) {
        let items = DELAYS.iter().zip(1..).map(|(delay, id)| Item::new(id, if *delay == 0 { "At once".into() } else { format!("After {delay} seconds") }).mark(Mark::Dot, *delay == self.taste.delay)).collect();
        let Some(area) = self.area(Hot::Delay) else { return };
        if let Some(id) = popup::show(win, win.screen(area.x, area.y - 4.0), items) {
            self.taste.delay = DELAYS[id as usize - 1];
            self.keep();
        }
    }

    fn close(&mut self) {
        if self.filming.is_some() {
            self.is_leaving = true;
            return self.order(Order::EndFilm);
        }
        self.eye = None;
        kit::window::quit();
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => return self.close(),
            Hot::Maximise => win.command(if self.maximised { SC_RESTORE } else { SC_MAXIMIZE }),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Options => self.options(win),
            Hot::Shoot => self.shoot(),
            Hot::Photos | Hot::Films => {
                (self.taste.films, self.due) = (hot == Hot::Films, None);
                self.keep();
            }
            Hot::Delay => self.pick_delay(win),
            Hot::Pause => {
                if let Some(filming) = &mut self.filming {
                    filming.is_paused ^= true;
                    let on = filming.is_paused;
                    self.order(Order::Pause(on));
                }
            }
            Hot::Last => match &self.last {
                Some((path, _)) => start(if is_film(path) { "kplay.exe" } else { "kview.exe" }, path),
                None => show_roll(),
            },
            Hot::Code => self.follow_code(),
            Hot::Allow => {
                if let Some(settings) = kit::sibling("ksettings.exe") {
                    let _ = std::process::Command::new(settings).arg("privacy").spawn();
                }
            }
        }
        self.wind(win);
    }

    /// Opens a link that a code holds, and copies anything else.
    fn follow_code(&mut self) {
        let Some(code) = self.code.take() else { return };
        if is_link(&code) {
            unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(code.trim()), None, None, SW_SHOWNORMAL) };
        } else {
            kit::input::copy(&code);
        }
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        match key {
            VK_SPACE | VK_RETURN => self.press(win, Hot::Shoot),
            VK_ESCAPE => self.due = None,
            VK_TAB if self.filming.is_none() => self.press(win, if self.taste.films { Hot::Photos } else { Hot::Films }),
            VK_P if self.filming.is_some() => self.press(win, Hot::Pause),
            VK_W if key_down(VK_CONTROL) => self.close(),
            _ => {}
        }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn area(&self, hot: Hot) -> Option<Rect> {
        self.hot.iter().find(|(_, own)| *own == hot).map(|(area, _)| *area)
    }
}

fn is_film(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending == "mp4")
}

/// Only what a browser opens: a code must not start programs.
fn is_link(code: &str) -> bool {
    let code = code.trim().to_lowercase();
    code.starts_with("https://") || code.starts_with("http://")
}

fn start(program: &str, path: &Path) {
    if let Some(program) = kit::sibling(program) {
        let _ = std::process::Command::new(program).arg(path).spawn();
    }
}

fn show_roll() {
    let roll = roll();
    let _ = std::fs::create_dir_all(&roll);
    start("kfiles.exe", &roll);
}

/// What to say when a camera does not start.
fn off(error: &Error) -> State {
    match error.code() {
        E_ACCESSDENIED => State::Off("Windows does not let programs use the camera".into(), true),
        MF_E_HW_MFT_FAILED_START_STREAMING | MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED => State::Off("Another program is using the camera".into(), false),
        _ => State::Off(format!("The camera does not start: {}", error.message()), false),
    }
}

/// The middle of a picture, as a small square.
fn small(sight: &Sight) -> Sprite {
    const SIZE: usize = 128;
    let side = sight.w.min(sight.h);
    if side == 0 {
        return Sprite::new(1, vec![0]);
    }
    let (left, top) = ((sight.w - side) / 2, (sight.h - side) / 2);
    let px = (0..SIZE * SIZE).map(|i| sight.px[(top + i / SIZE * side / SIZE) * sight.w + left + i % SIZE * side / SIZE]).collect();
    Sprite::new(SIZE, px)
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => self.look(win),
            Event::User(NEWS, ..) => {
                self.hear(win);
                if self.is_leaving && self.filming.is_none() {
                    return;
                }
            }
            Event::User(WM_COPYDATA, ..) => {
                while win.handed().is_some() {}
                win.focus();
            }
            Event::Timer(SEARCH) if self.eye.is_none() && !win.minimised() => {
                // Those that failed are tried again, and new ones are found.
                if !cameras().is_empty() {
                    self.look(win);
                }
            }
            Event::Timer(TICK) => {
                if self.due.is_some_and(|due| Instant::now() >= due) {
                    self.due = None;
                    self.take();
                }
                self.wind(win);
            }
            Event::Resized => {
                self.maximised = win.maximised();
                // Nobody is watched by a window that nobody sees.
                if win.minimised() && self.filming.is_none() {
                    self.sleep();
                } else if !win.minimised() && self.eye.is_none() && matches!(self.state, State::Starts) {
                    self.look(win);
                }
            }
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
                    if hot == Hot::Close {
                        return;
                    }
                }
            }
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Close => return self.close(),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        let moving = self.draw(c, dt);
        self.eye.iter().for_each(|eye| eye.room(self.room.0, self.room.1));
        moving
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        match self.at(x, y) {
            Some(Hot::Maximise) => Hit::Maximise,
            None if y < HEADER => Hit::Drag,
            _ => Hit::Client,
        }
    }

    fn pointer(&self) -> Pointer {
        Pointer::Arrow
    }

    fn least(&self) -> (i32, i32) {
        (480, 400)
    }
}

/// How it looks.
impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let (over, mut moving) = (self.over, self.flash.step(dt, 0.35, 1.0));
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
        self.text.draw(c, "Camera", Style::ui(15.0, 600), (EDGE + 2.0, y), Align::Left, theme::ink());
        if self.filming.is_none() {
            self.icon(c, Rect::around(w - 134.0, y, 32.0, 32.0), "\u{E713}", 14.0, Hot::Options, theme::ink());
        }
        self.draw_sight(c, Rect::new(EDGE, HEADER, w - 2.0 * EDGE, h - HEADER - BAR));
        self.draw_bar(c, Rect::new(EDGE, h - BAR, w - 2.0 * EDGE, BAR));
        moving
    }

    fn hover(&mut self, c: &mut Canvas, area: Rect, radius: f32, hot: Hot) {
        let color = if self.held == Some(hot) && self.over == Some(hot) { theme::press() } else { theme::hover() };
        c.fill(area, radius, color.fade(self.glow.get(&hot).map_or(0.0, |glow| glow.x)));
        self.hot.push((area, hot));
    }

    fn icon(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot, ink: Color) {
        self.hover(c, area, area.h / 2.0 - if area.h > 34.0 { 0.0 } else { 7.0 }, hot);
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, ink);
    }

    fn draw_sight(&mut self, c: &mut Canvas, area: Rect) {
        let real = c.grow(area);
        self.room = (real.w.max(1.0) as usize, real.h.max(1.0) as usize);
        let (glyph, title, is_locked) = match &self.state {
            State::On if self.sight.w > 0 => return self.draw_picture(c, area),
            State::Off(why, is_locked) => ("\u{E722}", why.clone(), *is_locked),
            _ => ("\u{E722}", "Starting the camera".into(), false),
        };
        c.fill(area, ROUND, theme::card());
        let (x, y) = area.centre();
        self.text.draw(c, glyph, Style::icon(40.0), (x, y - 34.0), Align::Centre, theme::faint());
        self.text.draw(c, &title, Style::ui(15.0, 600), (x, y + 16.0), Align::Centre, theme::ink());
        if is_locked {
            let words = "Change that in Settings";
            let wide = self.text.width(words, SMALL) + 24.0;
            self.hover(c, Rect::around(x, y + 42.0, wide, 26.0), 9.0, Hot::Allow);
            self.text.draw(c, words, SMALL, (x, y + 42.0), Align::Centre, theme::accent());
        }
    }

    fn draw_picture(&mut self, c: &mut Canvas, area: Rect) {
        let real = c.grow(area);
        let (w, h) = (self.sight.w as f32, self.sight.h as f32);
        let by = (real.w / w).min(real.h / h);
        // While the window changes, the picture is still the old size for a moment.
        let sight = if (by - 1.0).abs() < 0.01 { None } else { Some(stretched(&self.sight, by)) };
        let sight = sight.as_ref().unwrap_or(&self.sight);
        let (w, h) = (sight.w, sight.h);
        let (x, y) = ((real.x + (real.w - w as f32) / 2.0) as i32, (real.y + (real.h - h as f32) / 2.0) as i32);
        let grown = real.w / area.w;
        let mut px = sight.px.clone();
        if self.taste.is_mirrored {
            px.chunks_exact_mut(w).for_each(<[u32]>::reverse);
        }
        round_off(&mut px, w, ROUND * grown);
        c.exactly(|c| c.pixels_over(&px, w as i32, x, y, 1.0));
        let shown = Rect::new(x as f32 / grown, y as f32 / grown, w as f32 / grown, h as f32 / grown);
        if self.flash.x > 0.01 {
            c.fill(shown, ROUND, theme::WHITE.fade(self.flash.x.min(1.0)));
        }
        if let Some(due) = self.due {
            let rest = due.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u32;
            c.fill(Rect::around(shown.centre().0, shown.centre().1, 130.0, 130.0), 65.0, rgba(0, 120));
            self.text.draw(c, &rest.to_string(), Style::ui(64.0, 600), shown.centre(), Align::Centre, theme::WHITE);
        }
        if let Some(filming) = &self.filming {
            let time = kit::length(self.eye.as_ref().map_or(0, Eye::filmed));
            let words = if filming.is_paused { format!("{time}  Paused") } else if filming.has_sound || !self.taste.has_sound { time } else { format!("{time}  Without sound") };
            let wide = self.text.width(&words, STRONG) + 40.0;
            let pill = Rect::around(shown.centre().0, shown.y + 26.0, wide, 30.0);
            c.fill(pill, 15.0, rgba(0, 150));
            c.fill(Rect::around(pill.x + 17.0, pill.centre().1, 9.0, 9.0), 4.5, if filming.is_paused { theme::WHITE.fade(0.5) } else { theme::danger() });
            self.text.draw(c, &words, STRONG, (pill.x + 28.0, pill.centre().1), Align::Left, theme::WHITE);
        } else if let Some(code) = self.code.clone() {
            self.draw_code(c, shown, &code);
        }
    }

    fn draw_code(&mut self, c: &mut Canvas, shown: Rect, code: &str) {
        let words = format!("{}  {}", if is_link(code) { "Open" } else { "Copy" }, code.trim().lines().next().unwrap_or_default());
        let wide = (self.text.width(&words, STRONG) + 58.0).min(shown.w - 32.0);
        let pill = Rect::around(shown.centre().0, shown.bottom() - 34.0, wide, 36.0);
        c.fill(pill, 18.0, theme::sheet());
        self.hover(c, pill, 18.0, Hot::Code);
        self.text.draw(c, "\u{ED14}", Style::icon(15.0), (pill.x + 22.0, pill.centre().1), Align::Centre, theme::accent());
        self.text.draw_fit(c, &words, STRONG, (pill.x + 40.0, pill.centre().1), wide - 56.0, theme::ink());
    }

    fn draw_bar(&mut self, c: &mut Canvas, bar: Rect) {
        let (x, y) = (bar.centre().0, bar.y + 50.0);
        let films = self.taste.films;
        self.draw_shutter(c, (x, y), films);
        if let Some(is_paused) = self.filming.as_ref().map(|filming| filming.is_paused) {
            self.icon(c, Rect::around(x + 76.0, y, 42.0, 42.0), if is_paused { "\u{E768}" } else { "\u{E769}" }, 16.0, Hot::Pause, theme::ink());
        } else {
            let area = Rect::new(bar.x, y - 19.0, 164.0, 38.0);
            c.fill(area, 19.0, theme::card());
            for (i, (hot, glyph, name)) in [(Hot::Photos, "\u{E722}", "Photo"), (Hot::Films, "\u{E714}", "Film")].into_iter().enumerate() {
                let tab = Rect::new(area.x + i as f32 * 82.0, area.y, 82.0, area.h).inset(3.0);
                let is_open = films == (hot == Hot::Films);
                if is_open {
                    c.fill(tab, 16.0, theme::tint(0.2));
                }
                self.hover(c, tab, 16.0, hot);
                let ink = if is_open { theme::ink() } else { theme::muted() };
                self.text.draw(c, glyph, Style::icon(14.0), (tab.x + 18.0, tab.centre().1), Align::Centre, if is_open { theme::accent() } else { ink });
                self.text.draw(c, name, Style::ui(12.5, if is_open { 600 } else { 500 }), (tab.x + 31.0, tab.centre().1), Align::Left, ink);
            }
            let ink = if self.taste.delay > 0 { theme::accent() } else { theme::ink() };
            let button = Rect::around(x + 76.0, y, 42.0, 42.0);
            self.icon(c, button, "\u{E916}", 17.0, Hot::Delay, ink);
            if self.taste.delay > 0 {
                self.text.draw(c, &self.taste.delay.to_string(), Style::ui(10.5, 700), (button.right() - 9.0, button.y + 11.0), Align::Centre, ink);
            }
        }
        let last = Rect::new(bar.right() - 52.0, y - 26.0, 52.0, 52.0);
        match &self.last {
            Some((_, picture)) => c.cover(picture, last, 12.0, 1.0),
            None => {
                c.fill(last, 12.0, theme::card());
                self.text.draw(c, "\u{E8B7}", Style::icon(17.0), last.centre(), Align::Centre, theme::muted());
            }
        }
        self.hover(c, last, 12.0, Hot::Last);
        if let Some(problem) = self.problem.clone() {
            self.text.draw_fit(c, &problem, SMALL, (bar.x, bar.bottom() - 10.0), bar.w, theme::danger());
        }
    }

    fn draw_shutter(&mut self, c: &mut Canvas, at: (f32, f32), films: bool) {
        let ring = Rect::around(at.0, at.1, 70.0, 70.0);
        let is_ready = self.is_on();
        c.stroke(ring, 35.0, 3.0, theme::shade(if is_ready { 60 } else { 28 }));
        let color = if films { theme::danger() } else { theme::accent() };
        let color = if is_ready { color } else { theme::shade(28) };
        if self.filming.is_some() {
            c.fill(Rect::around(at.0, at.1, 28.0, 28.0), 7.0, color);
        } else {
            c.fill(ring.inset(7.0), 28.0, color);
        }
        self.hover(c, ring.inset(7.0), 28.0, Hot::Shoot);
    }
}

fn stretched(sight: &Sight, by: f32) -> Sight {
    let (w, h) = (((sight.w as f32 * by) as usize).max(1), ((sight.h as f32 * by) as usize).max(1));
    let px = (0..w * h).map(|i| sight.px[i / w * sight.h / h * sight.w + i % w * sight.w / w]).collect();
    Sight { w, h, px }
}

/// Takes the corners off a picture.
fn round_off(px: &mut [u32], w: usize, radius: f32) {
    let h = px.len() / w.max(1);
    let reach = (radius.ceil() as usize).min(w / 2).min(h / 2);
    for y in 0..reach {
        for x in 0..reach {
            let (dx, dy) = (radius - x as f32 - 0.5, radius - y as f32 - 0.5);
            let part = (radius + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
            if part < 1.0 {
                for at in [y * w + x, y * w + w - 1 - x, (h - 1 - y) * w + x, (h - 1 - y) * w + w - 1 - x] {
                    let part = (part * 256.0) as u32;
                    px[at] = [24, 16, 8, 0].iter().fold(0, |sum, shift| sum | ((px[at] >> shift & 255) * part >> 8) << shift);
                }
            }
        }
    }
}

/// How it looks, for checks: `on`, `films`, `code`, `none` or `locked`.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    let mut view = View::new(None);
    view.taste = Taste { films: kind == "films", delay: 3, ..Taste::parse("") };
    let mut canvas = Canvas::with_margin((w as f32 * scale) as i32, (h as f32 * scale) as i32, 0, scale);
    view.draw(&mut canvas, 1.0);
    let sight = |w: usize, h: usize| Sight { w, h, px: (0..w * h).map(|i| 0xFF00_0000 | ((i % w * 255 / w) as u32) << 16 | 0x80 << 8 | (i / w * 255 / h) as u32).collect() };
    match kind {
        "none" => view.state = State::Off("No camera was found".into(), false),
        "locked" => view.state = off(&E_ACCESSDENIED.into()),
        _ => {
            (view.state, view.sight) = (State::On, sight(view.room.1 * 16 / 9, view.room.1));
            view.filming = (kind == "films").then_some(Filming { is_paused: false, has_sound: true });
            view.code = (kind == "code").then(|| "https://example.com/menu".into());
            view.last = Some(("x.jpg".into(), small(&view.sight)));
        }
    }
    view.draw(&mut canvas, 1.0);
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tastes_come_back_as_they_were_written() {
        let taste = Taste { camera: r"\\?\usb#vid_1#{a b}\global".into(), quality: Some(Quality { w: 1280, h: 720, speed: 60 }), is_mirrored: false, films: true, has_sound: false, delay: 10 };
        assert_eq!(Taste::parse(&taste.write()), taste);
        let plain = Taste::parse("delay 7\nquality 1 2");
        assert_eq!((plain.delay, plain.quality, plain.is_mirrored, plain.has_sound, plain.films), (0, None, true, true, false));
    }

    #[test]
    fn codes_open_only_in_a_browser() {
        assert!(is_link("https://example.com") && is_link(" HTTP://example.com"));
        assert!(!is_link("file:///C:/x.exe") && !is_link("ms-settings:") && !is_link("WIFI:S:home;;"));
    }

    #[test]
    fn every_look_is_drawn() {
        for kind in ["on", "films", "code", "none", "locked"] {
            for (w, h) in [(480, 400), (900, 660), (1920, 1080)] {
                picture(kind, w, h, 1.0);
            }
        }
    }
}
