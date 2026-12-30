//! Films a part of the screen: a thread that watches and writes, and the small sign with the buttons.

use crate::eye::Eye;
use crate::grab::{moved, Shot};
use crate::mix::Mixer;
use crate::press::{Press, SECOND};
use crate::save;
use crate::wishes::Wishes;
use kit::sound::{Frame, Listener, RATE};
use kit::window::Pointer;
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::Result;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_LITE, MF_VERSION};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Sent by the thread when the film is written, with whether that went well.
const DONE: u32 = WM_APP + 31;
/// Asks for the end, also from another copy of this program.
pub const STOP: u32 = WM_APP + 32;

#[derive(Default)]
struct Orders {
    stop: AtomicBool,
    pause: AtomicBool,
    /// Milliseconds that are on the film.
    filmed: AtomicU64,
}

/// A clock that stands still during pauses.
struct Clock {
    begin: Instant,
    away: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn at(&self, moment: Instant) -> Duration {
        self.since.map_or(moment, |since| since.min(moment)).saturating_duration_since(self.begin).saturating_sub(self.away)
    }

    fn pause(&mut self, on: bool) {
        match (on, self.since) {
            (true, None) => self.since = Some(Instant::now()),
            (false, Some(since)) => {
                self.away += since.elapsed();
                self.since = None;
            }
            _ => {}
        }
    }
}

/// Wakes a thread at even steps, more exactly than sleeping would.
struct Beat {
    timer: HANDLE,
    step: Duration,
    next: Instant,
}

impl Beat {
    fn new(step: Duration) -> Result<Self> {
        let timer = unsafe { CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0)? };
        Ok(Self { timer, step, next: Instant::now() })
    }

    fn wait(&mut self) {
        self.next += self.step;
        let now = Instant::now();
        // Far behind, such as after the computer slept: begin anew instead of rushing.
        if now > self.next + self.step * 4 {
            self.next = now;
        }
        let left = -((self.next - now.min(self.next)).as_nanos() as i64 / 100);
        if left < 0 {
            unsafe {
                let _ = SetWaitableTimer(self.timer, &left, 0, None, None, false);
                WaitForSingleObject(self.timer, 1000);
            }
        }
    }
}

impl Drop for Beat {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.timer) };
    }
}

type Heard = (usize, Instant, Vec<Frame>);

/// Listens on a thread of its own until the film ends.
fn listen(source: usize, orders: &Arc<Orders>, send: Sender<Heard>) {
    let orders = orders.clone();
    std::thread::spawn(move || {
        kit::sound::join_audio();
        let open = || match source {
            0 => Listener::others(),
            _ => Listener::microphone(&kit::sound::default_id(true).unwrap_or_default()),
        };
        let mut listener = open();
        while !orders.stop.load(Relaxed) {
            let heard = listener.as_ref().map(|listener| listener.hear(|frames| _ = send.send((source, Instant::now(), frames.to_vec()))));
            if !matches!(heard, Ok(Ok(()))) {
                // Unplugged, or there is none yet.
                std::thread::sleep(Duration::from_millis(500));
                listener = open();
            }
        }
    });
}

/// Films until it is told to stop. `area` is the part of the screen, in its own pixels.
fn run(path: &Path, screen: HMONITOR, area: RECT, wishes: &Wishes, orders: &Arc<Orders>, first: impl FnOnce(Shot)) -> Result<()> {
    /// Sound is written this much later, so that all of it has arrived.
    const LATE: u64 = RATE as u64 / 5;
    /// A film goes on when nothing moves.
    const STILL: Duration = Duration::from_millis(500);
    let eye = Eye::open(screen, true)?;
    let has_sound = wishes.sound || wishes.microphone;
    let press = Press::new(path, &eye.device, area, wishes.speed, has_sound)?;
    let (send, heard): (Sender<Heard>, Receiver<Heard>) = channel();
    [wishes.sound, wishes.microphone].into_iter().enumerate().filter(|(_, on)| *on).for_each(|(source, _)| listen(source, orders, send.clone()));
    let mut look = eye.wait()?;
    first(eye.fetch(&look, area)?);
    let mut clock = Clock { begin: Instant::now(), away: Duration::ZERO, since: None };
    let (mut mixer, mut written) = (Mixer::default(), 0u64);
    let mut beat = Beat::new(Duration::from_secs(1) / wishes.speed)?;
    let long = SECOND / wishes.speed as i64;
    let time = |at: Duration| (at.as_nanos() / 100) as i64;
    press.picture(&look.texture, 0, long)?;
    let mut last = Duration::ZERO;
    loop {
        beat.wait();
        let is_over = orders.stop.load(Relaxed);
        let is_away = clock.since.is_some();
        clock.pause(orders.pause.load(Relaxed) && !is_over);
        let now = clock.at(Instant::now());
        orders.filmed.store(now.as_millis() as u64, Relaxed);
        for (source, then, frames) in heard.try_iter().filter(|_| !is_away) {
            mixer.add(source, (clock.at(then).as_secs_f64() * RATE as f64) as u64, &frames);
        }
        let new = eye.look();
        let is_new = new.is_some();
        look = new.unwrap_or(look);
        if now > last && (is_new || is_over || now - last >= STILL) {
            press.picture(&look.texture, time(now), long)?;
            last = now;
        }
        if has_sound {
            let until = (now.as_secs_f64() * RATE as f64) as u64;
            let until = if is_over { until } else { until.saturating_sub(LATE) };
            // In lumps, as every one costs a call.
            if until >= written + RATE as u64 / 20 || is_over {
                press.sound(&mixer.take(until), written as i64 * SECOND / RATE as i64)?;
                written = written.max(until);
            }
        }
        if is_over {
            break;
        }
    }
    press.finish()
}

/// Where the area lies on its screen, and which that is.
fn on_screen(area: RECT) -> (HMONITOR, RECT) {
    let screen = kit::window::monitor_at(POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 });
    let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetMonitorInfoW(screen, &mut about) };
    let whole = about.rcMonitor;
    (screen, moved(crate::grab::both(area, whole), -whole.left, -whole.top))
}

const SHADE: f32 = 24.0;
const PILL: (f32, f32) = (214.0, 44.0);
const TICK: usize = 1;

pub struct Film {
    orders: Arc<Orders>,
    path: PathBuf,
    first: Option<Receiver<Shot>>,
    text: Text,
    seen: Spring,
    over: Option<usize>,
    /// It is being written to its end.
    ends: bool,
    /// Not wanted any more.
    is_lost: bool,
    edges: Vec<Win>,
    after: Option<Box<dyn FnOnce(Option<(PathBuf, Shot)>)>>,
}

impl Film {
    /// Films a part of the screen, and runs `after` with the film once it is written.
    pub fn start(area: RECT, wishes: Wishes, after: impl FnOnce(Option<(PathBuf, Shot)>) + 'static) -> Result<()> {
        let folder = save::films();
        let _ = std::fs::create_dir_all(&folder);
        let (path, orders) = (save::name(&folder, "Screen Recording", "mp4"), Arc::new(Orders::default()));
        let (send, first) = channel();
        let edges = edges(area);
        let film = Self {
            orders: orders.clone(),
            path: path.clone(),
            first: Some(first),
            text: Text::new(),
            seen: Spring { to: 1.0, ..Default::default() },
            over: None,
            ends: false,
            is_lost: false,
            edges,
            after: Some(Box::new(after)),
        };
        let win = Win::overlay("ksnip film", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(film))?;
        let _ = unsafe { SetWindowDisplayAffinity(win.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        let (place, scale) = sign_place(area);
        win.lay(place, scale);
        win.show(SW_SHOWNA);
        win.timer(TICK, 250, 50);
        let window = win.hwnd.0 as isize;
        let (screen, part) = on_screen(area);
        let screen = screen.0 as isize;
        std::thread::spawn(move || {
            let filmed = crate::with_com(|| unsafe {
                MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
                let filmed = run(&path, HMONITOR(screen as *mut _), part, &wishes, &orders, |shot| _ = send.send(shot));
                orders.stop.store(true, Relaxed);
                let _ = MFShutdown();
                filmed
            });
            Win { hwnd: HWND(window as *mut _) }.post(DONE, filmed.is_ok() as usize, 0);
        });
        Ok(())
    }

    fn stop(&mut self, win: Win) {
        self.orders.stop.store(true, Relaxed);
        self.ends = true;
        win.redraw();
    }

    fn button(i: usize) -> Rect {
        Rect::new(SHADE + PILL.0 - 118.0 + i as f32 * 38.0, SHADE + 5.0, 34.0, 34.0)
    }

    fn press(&mut self, win: Win, i: usize) {
        match i {
            0 => _ = self.orders.pause.fetch_xor(true, Relaxed),
            1 => {
                self.is_lost = true;
                self.stop(win);
            }
            _ => self.stop(win),
        }
    }

    fn done(&mut self, win: Win, is_whole: bool) {
        win.hide();
        self.edges.drain(..).for_each(|edge| edge.close());
        let shot = self.first.take().and_then(|first| first.try_recv().ok());
        if self.is_lost || !is_whole {
            let _ = std::fs::remove_file(&self.path);
        }
        let film = shot.filter(|_| is_whole && !self.is_lost).map(|shot| (self.path.clone(), shot));
        if let Some(after) = self.after.take() {
            let is_lost = self.is_lost;
            kit::window::later(move || match film {
                None if !is_lost => _ = crate::note::Note::show("\u{E783}", "The film could not be written", None, move || after(None)),
                film => after(film),
            });
        }
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let pill = Rect::new(SHADE, SHADE, PILL.0, PILL.1);
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, PILL.1 / 2.0, 13.0, rgba(0x000000, 70).fade(seen));
        c.fill(pill, PILL.1 / 2.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, PILL.1 / 2.0, 1.0, theme::shade(22).fade(seen));
        let y = pill.centre().1;
        let filmed = self.orders.filmed.load(Relaxed) / 1000;
        let is_away = self.orders.pause.load(Relaxed);
        let dot = if is_away || self.ends { theme::faint() } else { theme::danger() };
        c.fill(Rect::around(pill.x + 21.0, y, 10.0, 10.0), 5.0, dot.fade(seen));
        let words = if self.ends { "Saving".into() } else { clock(filmed) };
        self.text.draw(c, &words, Style::ui(14.0, 600), (pill.x + 35.0, y - 0.5), Align::Left, theme::ink().fade(seen));
        if self.ends {
            return;
        }
        for (i, glyph) in [if is_away { "\u{E768}" } else { "\u{E769}" }, "\u{E74D}", "\u{E71A}"].into_iter().enumerate() {
            let (place, over) = (Self::button(i), self.over == Some(i));
            let is_stop = i == 2;
            if is_stop || over {
                let paint = if is_stop { theme::danger().fade(if over { 1.0 } else { 0.9 }) } else { theme::hover() };
                c.fill(place, 17.0, paint.fade(seen));
            }
            if is_stop {
                c.fill(Rect::around(place.centre().0, place.centre().1, 11.0, 11.0), 2.5, theme::WHITE.fade(seen));
            } else {
                self.text.draw(c, glyph, Style::icon(15.0), place.centre(), Align::Centre, theme::ink().fade(seen));
            }
        }
    }
}

pub fn clock(seconds: u64) -> String {
    if seconds < 3600 { format!("{}:{:02}", seconds / 60, seconds % 60) } else { format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) }
}

impl View for Film {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => {
                let over = (0..3).find(|i| !self.ends && Self::button(*i).has(x, y));
                if self.over != over {
                    self.over = over;
                    win.redraw();
                }
            }
            Event::Leave => {
                self.over = None;
                win.redraw();
            }
            Event::Up(Button::Left, x, y) if !self.ends => {
                if let Some(i) = (0..3).find(|i| Self::button(*i).has(x, y)) {
                    self.press(win, i);
                }
                win.redraw();
            }
            Event::Timer(TICK) => win.redraw(),
            Event::User(STOP, ..) | Event::Close | Event::User(WM_ENDSESSION, ..) => self.stop(win),
            Event::User(DONE, is_whole, _) => self.done(win, is_whole != 0),
            _ => {}
        }
    }

    fn frame(&mut self, _: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.seen.step(dt, 0.26, 0.9);
        self.draw(canvas);
        moving
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let pill = Rect::new(SHADE, SHADE, PILL.0, PILL.1);
        if pill.has(x, y) && x < Self::button(0).x { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        Pointer::Arrow
    }
}

/// Below the area if there is room, or else in it.
fn sign_place(area: RECT) -> (Rect, f32) {
    let (screen, scale) = kit::window::screen_at(POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 }, true);
    let (w, h) = (PILL.0 + SHADE * 2.0, PILL.1 + SHADE * 2.0);
    let (middle, bottom) = ((area.left + area.right) as f32 / 2.0 / scale, area.bottom as f32 / scale);
    let x = (middle - w / 2.0).clamp(screen.x, (screen.right() - w).max(screen.x));
    let y = if bottom + 8.0 + PILL.1 < screen.bottom() { bottom + 8.0 - SHADE } else { bottom.min(screen.bottom()) - PILL.1 - 18.0 - SHADE };
    (Rect::new(x.round(), y.round(), w, h), scale)
}

struct Edge;

impl View for Edge {
    fn event(&mut self, _: Win, _: Event) {}

    fn frame(&mut self, _: Win, canvas: &mut Canvas, _: f32) -> bool {
        canvas.clear(theme::danger());
        false
    }
}

/// A thin line around what is filmed, which is not on the film itself.
fn edges(area: RECT) -> Vec<Win> {
    let (screen, part) = on_screen(area);
    let whole = kit::window::monitor_area(screen, false);
    let long = (2.0 * kit::scale::of_monitor(screen)).round().max(1.0) as i32;
    let (w, h) = (area.right - area.left, area.bottom - area.top);
    if (part.right - part.left) as f32 >= whole.w && (part.bottom - part.top) as f32 >= whole.h {
        return Vec::new();
    }
    let places = [(area.left - long, area.top - long, w + long * 2, long), (area.left - long, area.bottom, w + long * 2, long), (area.left - long, area.top, long, h), (area.right, area.top, long, h)];
    let made = places.into_iter().filter_map(|(x, y, w, h)| {
        let win = Win::overlay("ksnip edge", WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, Box::new(Edge)).ok()?;
        let _ = unsafe { SetWindowDisplayAffinity(win.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        win.place(x, y, w, h);
        win.show(SW_SHOWNA);
        Some(win)
    });
    made.collect()
}

/// `--shot film-sign`
pub fn picture() -> Canvas {
    let mut film = Film { orders: Arc::default(), path: PathBuf::new(), first: None, text: Text::new(), seen: Spring::at(1.0), over: Some(0), ends: false, is_lost: false, edges: Vec::new(), after: None };
    film.orders.filmed.store(83_000, Relaxed);
    let mut canvas = Canvas::new((PILL.0 + SHADE * 2.0) as i32, (PILL.1 + SHADE * 2.0) as i32);
    film.draw(&mut canvas);
    canvas
}

/// `--film-for SECONDS X Y W H OUT.mp4`: films without any window, to measure it.
pub fn film_for(seconds: f32, area: RECT, out: &Path, wishes: &Wishes) -> Result<()> {
    let orders = Arc::new(Orders::default());
    let end = orders.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs_f32(seconds));
        end.stop.store(true, Relaxed);
    });
    let (screen, part) = on_screen(area);
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE)? };
    run(out, screen, part, wishes, &orders, |_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_are_not_on_the_film() {
        let begin = Instant::now() - Duration::from_secs(10);
        let mut clock = Clock { begin, away: Duration::from_secs(2), since: Some(begin + Duration::from_secs(6)) };
        assert_eq!(clock.at(begin + Duration::from_secs(8)), Duration::from_secs(4));
        assert_eq!(clock.at(begin + Duration::from_secs(5)), Duration::from_secs(3));
        clock.pause(false);
        let now = clock.at(Instant::now()).as_secs_f32();
        assert!((now - 4.0).abs() < 0.1, "{now}");
        assert_eq!([0, 61, 3725].map(super::clock), ["0:00", "1:01", "1:02:05"]);
    }

    #[test]
    fn beats_are_even() {
        let mut beat = Beat::new(Duration::from_millis(10)).unwrap();
        let begin = Instant::now();
        (0..20).for_each(|_| beat.wait());
        let took = begin.elapsed().as_millis();
        assert!((190..280).contains(&took), "{took}");
    }
}
