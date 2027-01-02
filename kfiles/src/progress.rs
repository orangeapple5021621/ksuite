//! A small window that shows how far a long piece of work is, and lets the user pause or stop it.

use kit::window::run_until;
use kit::{amount, scale, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_ESCAPE, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Shorter work is done before anybody could read about it.
const QUIET: Duration = Duration::from_millis(600);
const WIDE: f32 = 440.0;
const TALL: f32 = 176.0;
const PAD: f32 = 24.0;
const LOOK: usize = 1;
const EVERY: u32 = 200;
/// The speed is that of the last few seconds.
const BACK: Duration = Duration::from_secs(4);
const TITLE: Style = Style::ui(15.0, 600);
const PLAIN: Style = Style::ui(12.5, 400);
const LABEL: Style = Style::ui(12.5, 600);

#[derive(Default)]
struct State {
    done: AtomicU64,
    total: AtomicU64,
    /// How many files are done, and of how many.
    count: AtomicU64,
    counts: AtomicU64,
    name: Mutex<String>,
    stops: AtomicBool,
    rests: Mutex<bool>,
    goes_on: Condvar,
    has_ended: Mutex<bool>,
    ends: Condvar,
    window: AtomicIsize,
}

impl State {
    fn rests(&self) -> bool {
        *self.rests.lock().unwrap()
    }

    fn rest(&self, on: bool) {
        *self.rests.lock().unwrap() = on;
        self.goes_on.notify_all();
    }

    fn stop(&self) {
        self.stops.store(true, Relaxed);
        self.rest(false);
    }

    fn has_ended(&self) -> bool {
        *self.has_ended.lock().unwrap()
    }
}

/// The window is there until this ends, with a thread of its own.
pub struct Progress {
    state: Arc<State>,
    window: Mutex<Option<JoinHandle<()>>>,
}

impl Progress {
    pub fn start(title: impl Into<String>) -> Self {
        let (state, title) = (Arc::<State>::default(), title.into());
        let shared = state.clone();
        let window = std::thread::spawn(move || {
            let ended = shared.has_ended.lock().unwrap();
            let (ended, _) = shared.ends.wait_timeout_while(ended, QUIET, |ended| !*ended).unwrap();
            let is_over = *ended;
            drop(ended);
            if !is_over {
                show(title, shared);
            }
        });
        Self { state, window: Mutex::new(Some(window)) }
    }

    /// How much there is to do, in bytes.
    pub fn expect(&self, total: u64) {
        self.state.total.store(total, Relaxed);
    }

    /// What is being worked on.
    pub fn name(&self, name: &str) {
        name.clone_into(&mut self.state.name.lock().unwrap());
    }

    /// So much more is done. Waits while the user has paused it, and returns false once it shall stop.
    pub fn add(&self, bytes: u64) -> bool {
        self.state.done.fetch_add(bytes, Relaxed);
        self.goes_on()
    }

    /// How far it is all in all, in bytes and in files.
    pub fn set(&self, bytes: (u64, u64), files: (u64, u64)) {
        for (place, value) in [(&self.state.done, bytes.0), (&self.state.total, bytes.1), (&self.state.count, files.0), (&self.state.counts, files.1)] {
            place.store(value, Relaxed);
        }
    }

    #[cfg(windows)]
    pub fn rests(&self) -> bool {
        self.state.rests()
    }

    pub fn is_stopped(&self) -> bool {
        self.state.stops.load(Relaxed)
    }

    pub fn goes_on(&self) -> bool {
        drop(self.state.goes_on.wait_while(self.state.rests.lock().unwrap(), |rests| *rests).unwrap());
        !self.is_stopped()
    }

    /// Closes the window, even if somebody still holds on to this.
    pub fn end(&self) {
        *self.state.has_ended.lock().unwrap() = true;
        self.state.ends.notify_all();
        let window = self.state.window.load(Relaxed);
        if window != 0 {
            Win { hwnd: HWND(window as *mut _) }.post(WM_NULL, 0, 0);
        }
        let _ = self.window.lock().unwrap().take().map(JoinHandle::join);
    }
}

impl Drop for Progress {
    fn drop(&mut self) {
        self.end();
    }
}

fn show(title: String, state: Arc<State>) {
    let sheet = Sheet::new(title.clone(), state.clone());
    let Ok(win) = Win::small(&title, WIDE as i32, TALL as i32, None, Box::new(sheet)) else { return };
    state.window.store(win.hwnd.0 as isize, Relaxed);
    win.timer(LOOK, EVERY, 20);
    win.show(SW_SHOWNORMAL);
    run_until(|| state.has_ended());
    win.close();
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Rest,
    Stop,
    Minimise,
}

struct Sheet {
    title: String,
    state: Arc<State>,
    text: Text,
    /// How much was done at which moment.
    past: VecDeque<(Instant, u64)>,
    bar: Spring,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    held: Option<Hot>,
}

/// About how long something takes that goes on at this speed.
fn left(bytes: u64, speed: f64) -> String {
    let seconds = (bytes as f64 / speed.max(1.0)).ceil() as u64;
    match seconds {
        0..=4 => "a few seconds left".into(),
        5..=59 => format!("{} seconds left", seconds.div_ceil(5) * 5),
        60..=3599 => format!("{} min left", seconds.div_ceil(60)),
        _ => format!("{} h {} min left", seconds / 3600, seconds % 3600 / 60),
    }
}

impl Sheet {
    fn new(title: String, state: Arc<State>) -> Self {
        Self { title, state, text: Text::new(), past: VecDeque::new(), bar: Spring::default(), hot: Vec::new(), over: None, held: None }
    }

    fn look(&mut self, now: Instant) {
        let done = self.state.done.load(Relaxed);
        if self.state.rests() {
            return self.past.clear();
        }
        self.past.push_back((now, done));
        while self.past.front().is_some_and(|(at, _)| now - *at > BACK) {
            self.past.pop_front();
        }
    }

    /// In bytes for each second.
    fn speed(&self) -> Option<f64> {
        let ((from, before), (to, after)) = (self.past.front()?, self.past.back()?);
        let time = (*to - *from).as_secs_f64();
        (time > 0.5 && after > before).then(|| (after - before) as f64 / time)
    }

    /// How much of it is done, of one.
    fn part(&self) -> f32 {
        let part = |done: &AtomicU64, total: &AtomicU64| (done.load(Relaxed) as f64 / total.load(Relaxed).max(1) as f64).min(1.0) as f32;
        if self.state.total.load(Relaxed) > 0 { part(&self.state.done, &self.state.total) } else { part(&self.state.count, &self.state.counts) }
    }

    fn about(&self) -> String {
        if self.state.stops.load(Relaxed) {
            return "Stopping\u{2026}".into();
        }
        let [done, total, count, counts] = [&self.state.done, &self.state.total, &self.state.count, &self.state.counts].map(|value| value.load(Relaxed));
        let mut about = match (total, counts) {
            (0, 0) => return String::new(),
            (0, _) => format!("{} of {counts}", count.min(counts)),
            _ => format!("{} of {}", amount(done.min(total)), amount(total)),
        };
        if self.state.rests() {
            about += "  \u{00B7}  paused";
        } else if let Some(speed) = self.speed() {
            about += &format!("  \u{00B7}  {}/s  \u{00B7}  {}", amount(speed as u64), left(total.saturating_sub(done), speed));
        }
        about
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        self.bar.to = self.part();
        let moving = self.bar.step(dt, 0.3, 1.0);
        c.clear(theme::card());
        self.hot.clear();
        let wide = WIDE - PAD * 2.0;
        self.text.draw_fit(c, &self.title.clone(), TITLE, (PAD, 34.0), wide - 30.0, theme::ink());
        let area = Rect::around(WIDE - PAD - 4.0, 32.0, 30.0, 30.0);
        if self.over == Some(Hot::Minimise) {
            c.fill(area, 8.0, theme::hover());
        }
        self.text.draw(c, "\u{E921}", Style::icon(10.0), area.centre(), Align::Centre, theme::muted());
        self.hot.push((area, Hot::Minimise));
        let name = self.state.name.lock().unwrap().clone();
        self.text.draw_fit(c, &name, PLAIN, (PAD, 60.0), wide, theme::muted());
        let line = Rect::new(PAD, 82.0, wide, 6.0);
        c.fill(line, 3.0, theme::hover());
        let part = Rect { w: (line.w * self.bar.x.clamp(0.0, 1.0)).max(6.0), ..line };
        c.fill(part, 3.0, if self.state.rests() { theme::faint() } else { theme::accent() });
        let about = self.about();
        self.text.draw_fit(c, &about, PLAIN, (PAD, 106.0), wide, theme::ink());
        let mut x = WIDE - PAD;
        for (label, hot) in [("Stop", Hot::Stop), (if self.state.rests() { "Go on" } else { "Pause" }, Hot::Rest)] {
            let area = Rect::new(x - 84.0, TALL - PAD - 28.0, 84.0, 32.0);
            c.fill(area, 9.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
            self.text.draw(c, label, LABEL, area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
            x = area.x - 10.0;
        }
        moving
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Rest | Hot::Stop if self.state.stops.load(Relaxed) => {}
            Hot::Rest => self.state.rest(!self.state.rests()),
            Hot::Stop => self.state.stop(),
            Hot::Minimise => _ = win.command(SC_MINIMIZE),
        }
    }
}

impl View for Sheet {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Timer(LOOK) => self.look(Instant::now()),
            Event::Move(x, y) => self.over = self.at(x, y),
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) => self.held = self.at(x, y),
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Key(key) if VIRTUAL_KEY(key) == VK_SPACE => self.press(win, Hot::Rest),
            Event::Key(key) if VIRTUAL_KEY(key) == VK_ESCAPE => self.press(win, Hot::Stop),
            Event::Close => self.press(win, Hot::Stop),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if self.at(x, y).is_some() { Hit::Client } else { Hit::Drag }
    }
}

pub fn shot(out: &str) {
    let state = Arc::<State>::default();
    state.total.store(4_300_000_000, Relaxed);
    state.done.store(1_600_000_000, Relaxed);
    "Pictures\\2026\\holiday 0142.jpg".clone_into(&mut state.name.lock().unwrap());
    let mut sheet = Sheet::new("Copying 1,204 files".into(), state);
    let now = Instant::now();
    sheet.past = [(now, 1_400_000_000), (now + Duration::from_secs(2), 1_600_000_000)].into();
    let mut c = scale::at(1.0, || Canvas::new(WIDE as i32, TALL as i32));
    (0..60).for_each(|_| _ = sheet.draw(&mut c, 0.05));
    c.save(out).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_long_it_takes() {
        assert_eq!((left(100, 100.0), left(3_200, 100.0), left(100_000, 100.0)), ("a few seconds left".into(), "35 seconds left".into(), "17 min left".into()));
        assert_eq!(left(1_000_000, 100.0), "2 h 46 min left");
    }

    #[test]
    fn work_waits_while_it_is_paused_and_ends_when_it_is_stopped() {
        let progress = Progress::start("");
        assert!(progress.add(1));
        progress.state.rest(true);
        let state = progress.state.clone();
        let other = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            state.stop();
        });
        let begun = Instant::now();
        assert!(!progress.add(1) && begun.elapsed() > Duration::from_millis(40));
        other.join().unwrap();
    }
}
