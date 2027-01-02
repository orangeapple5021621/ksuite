//! Windows, input and the frame loop where there is no Windows. Nothing runs while nothing moves.

use crate::canvas::{Canvas, Rect};
use crate::scale;
pub use crate::view::{Button, Event, Glass, Hit, Pointer, View};
use rustix::event::{eventfd, poll, EventfdFlags, PollFd, PollFlags, Timespec};
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use super::keeper;
use super::keys::Held;
use super::post::{self, Letter, Post};
use super::rim::ROUND;
use super::screen::{connect, Duty, Edge, Id, Load, Make, Monitor, News, Paths, Plan, Screen, State, TEXTS};
pub use super::screen::{Drag, Fall, TEXT};
use windows::core::{Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// How near to its edge a window is pulled larger.
const EDGE: f32 = 6.0;
const TWICE: Duration = Duration::from_millis(450);
/// How long a picture may take to be wanted before the next is drawn anyway.
const IMPATIENCE: Duration = Duration::from_millis(120);
/// How often a window hears of files that are held still over it.
const STILL: Duration = Duration::from_millis(60);
/// How a list of files is called among programs.
pub const FILES: &str = "text/uri-list";

struct Timer {
    id: usize,
    every: Duration,
    next: Instant,
}

struct Slot {
    win: Win,
    id: Id,
    make: Make,
    owner: Option<Id>,
    view: RefCell<Box<dyn View>>,
    canvas: RefCell<Option<Canvas>>,
    waiting: RefCell<VecDeque<Event>>,
    handed: RefCell<VecDeque<String>>,
    taker: RefCell<Option<Taker>>,
    sign: RefCell<Option<String>>,
    timers: RefCell<Vec<Timer>>,
    scale: Cell<f32>,
    at: Cell<(i32, i32)>,
    size: Cell<(i32, i32)>,
    state: Cell<State>,
    shown: Cell<bool>,
    dirty: Cell<bool>,
    last_frame: Cell<Option<Instant>>,
    /// Since when the display owes an answer to the last picture.
    owed: Cell<Option<Instant>>,
    hiding: Cell<bool>,
    last_press: Cell<Option<(Instant, f32, f32)>>,
    /// The button went down on the one that makes the window large.
    on_maximise: Cell<bool>,
    pointer: Cell<Option<(Pointer, Edge)>>,
    is_brief: Cell<bool>,
    /// Lies behind everything. A click on it is one beside all other windows.
    is_ground: Cell<bool>,
    /// Counts in real pixels, whatever the scale of its screen.
    is_exact: Cell<bool>,
}

/// Hears of files that are dragged over a window.
type Taker = Rc<dyn Fn(Drag) -> Fall>;

thread_local! {
    static SLOTS: RefCell<Vec<Rc<Slot>>> = const { RefCell::new(Vec::new()) };
    static SCREEN: RefCell<Option<Box<dyn Screen>>> = const { RefCell::new(None) };
    static POST: RefCell<Option<Post>> = const { RefCell::new(None) };
    static LATER: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    static KEYS: Cell<Option<HWND>> = const { Cell::new(None) };
    /// The button of the mouse that is held.
    static PRESSED: Cell<Option<Button>> = const { Cell::new(None) };
    /// What is written on the key that was pressed last.
    static SIGN: Cell<Option<char>> = const { Cell::new(None) };
    static HELD: Cell<Held> = const { Cell::new(Held::NOTHING) };
    static ENDS: Cell<bool> = const { Cell::new(false) };
    static FRONT: Cell<Option<Id>> = const { Cell::new(None) };
    static MONITORS: RefCell<Vec<Monitor>> = const { RefCell::new(Vec::new()) };
    /// What was dropped on windows, each time under a number of its own.
    static DROPPED: RefCell<Vec<Vec<PathBuf>>> = const { RefCell::new(Vec::new()) };
    /// The files that are over a window now, and when it heard of them last.
    static HOVER: RefCell<Option<(Id, f32, f32, Paths, Instant)>> = const { RefCell::new(None) };
    /// Waits for an answer that no window of this program gives.
    static ASKED: Cell<Option<Id>> = const { Cell::new(None) };
    /// Is asked about every press of a button, and says whether the window under it may have it.
    static WATCH: Cell<Option<Watch>> = const { Cell::new(None) };
}

pub(crate) type Watch = fn(Option<HWND>, Button) -> bool;

/// What other threads have to say to windows.
static POSTED: Mutex<Vec<(usize, Event)>> = Mutex::new(Vec::new());
/// What another thread has copied. Only the one with the windows can give it to others.
static COPIED: Mutex<Option<Vec<(String, Vec<u8>)>>> = Mutex::new(None);

fn bell() -> &'static OwnedFd {
    static BELL: OnceLock<OwnedFd> = OnceLock::new();
    BELL.get_or_init(|| eventfd(0, EventfdFlags::NONBLOCK | EventfdFlags::CLOEXEC).expect("no more files can be opened"))
}

fn slot(hwnd: HWND) -> Option<Rc<Slot>> {
    SLOTS.with_borrow(|slots| slots.iter().find(|s| s.win.hwnd == hwnd).cloned())
}

fn by_id(id: Id) -> Option<Rc<Slot>> {
    SLOTS.with_borrow(|slots| slots.iter().find(|s| s.id == id).cloned())
}

fn on_screen<T>(job: impl FnOnce(&mut dyn Screen) -> T) -> Option<T> {
    SCREEN.with_borrow_mut(|screen| screen.as_mut().map(|screen| job(&mut **screen)))
}

/// How a window was before it filled the screen.
pub type Before = State;

/// A window of this program.
#[derive(Clone, Copy, PartialEq)]
pub struct Win {
    pub hwnd: HWND,
}

pub fn init() {
    if SCREEN.with_borrow(Option::is_some) {
        return;
    }
    let screen = connect();
    if screen.is_none() {
        eprintln!("There is no display to show windows on.");
    }
    SCREEN.set(screen);
    POST.with_borrow_mut(|post| *post = post.take().or_else(Post::open));
    look_at_monitors();
}

fn look_at_monitors() {
    MONITORS.set(on_screen(|screen| screen.monitors()).unwrap_or_default());
}

/// Lets every open program of the suite follow a change of the settings.
pub fn announce() {
    post::announce();
}

/// The menus of the suite are its own here.
pub(crate) fn darken_menus(_: bool) {}

/// `KSUITE_STILL=1` shows everything without animations.
pub fn may_animate() -> bool {
    std::env::var_os("KSUITE_STILL").is_none()
}

/// The system takes back what is not used by itself.
pub fn trim_memory() {}

impl Win {
    /// A borderless window with per-pixel transparency. Starts hidden.
    pub fn overlay(title: &str, extra: WINDOW_EX_STYLE, view: Box<dyn View>) -> Result<Self> {
        let make = match WATCH.get() {
            _ if !extra.contains(WS_EX_NOACTIVATE) => Make::Overlay,
            Some(_) => Make::Menu,
            None => Make::Card,
        };
        let win = Self::create(title, (0, 0, 1, 1), make, scale::now(), None, view)?;
        if extra.contains(WS_EX_TRANSPARENT) {
            win.assign(Duty::Ghost);
        }
        Ok(win)
    }

    /// Covers a whole screen, bars and all, and takes everything that is typed. Its view counts in real pixels.
    pub fn sheet(title: &str, _: WINDOW_EX_STYLE, area: RECT, view: Box<dyn View>) -> Result<Self> {
        let middle = POINT { x: (area.left + area.right) / 2, y: (area.top + area.bottom) / 2 };
        let win = Self::create(title, (0, 0, 1, 1), Make::Overlay, monitor_under(middle).scale, None, view)?;
        if let Some(slot) = slot(win.hwnd) {
            slot.is_exact.set(true);
            slot.scale.set(1.0);
        }
        win.place(area.left, area.top, area.right - area.left, area.bottom - area.top);
        Ok(win)
    }

    /// A normal resizable window whose title bar the view draws itself.
    pub fn framed(title: &str, w: i32, h: i32, view: Box<dyn View>) -> Result<Self> {
        let monitor = monitor_under(pointer());
        let real = |long: i32| (long as f32 * monitor.scale) as i32;
        let (w, h) = (real(w).min(monitor.work.w as i32 - 40), real(h).min(monitor.work.h as i32 - 40));
        let at = monitor.work.centre();
        Self::create(title, (at.0 as i32 - w / 2, at.1 as i32 - h / 2, w, h), Make::Framed, monitor.scale, None, view)
    }

    /// A window of a fixed size for a question, in the middle of `owner`, which waits until it is gone.
    pub fn small(title: &str, w: i32, h: i32, owner: Option<Win>, view: Box<dyn View>) -> Result<Self> {
        let owner = owner.filter(|owner| owner.visible() && !owner.minimised()).and_then(|owner| slot(owner.hwnd));
        let (area, scale) = match &owner {
            Some(owner) => (owner.area(), owner.scale.get()),
            None => {
                let monitor = monitor_under(pointer());
                (monitor.work, monitor.scale)
            }
        };
        let (w, h) = ((w as f32 * scale).round() as i32, (h as f32 * scale).round() as i32);
        let at = area.centre();
        Self::create(title, (at.0 as i32 - w / 2, at.1 as i32 - h / 2, w, h), Make::Small, scale, owner.map(|owner| owner.id), view)
    }

    fn create(title: &str, place: (i32, i32, i32, i32), make: Make, scale: f32, owner: Option<Id>, view: Box<dyn View>) -> Result<Self> {
        thread_local! {
            static COUNT: Cell<Id> = const { Cell::new(0) };
        }
        let id = COUNT.get() + 1;
        COUNT.set(id);
        let win = Self { hwnd: HWND(id as usize as *mut _) };
        let least = scale::at(scale, || view.least());
        let least = ((least.0 as f32 * scale) as i32, (least.1 as f32 * scale) as i32);
        on_screen(|screen| screen.create(id, &Plan { make, title, place, least, scale, owner })).ok_or("there is no display")?;
        let slot = Slot {
            win,
            id,
            make,
            owner,
            view: RefCell::new(view),
            canvas: RefCell::default(),
            waiting: RefCell::default(),
            handed: RefCell::default(),
            taker: RefCell::default(),
            sign: RefCell::default(),
            timers: RefCell::default(),
            scale: Cell::new(scale),
            at: Cell::new((place.0, place.1)),
            size: Cell::new((place.2, place.3)),
            state: Cell::default(),
            shown: Cell::new(false),
            dirty: Cell::new(true),
            last_frame: Cell::new(None),
            owed: Cell::new(None),
            hiding: Cell::new(false),
            last_press: Cell::new(None),
            on_maximise: Cell::new(false),
            pointer: Cell::new(None),
            is_brief: Cell::new(false),
            is_ground: Cell::new(false),
            is_exact: Cell::new(false),
        };
        SLOTS.with_borrow_mut(|slots| slots.push(Rc::new(slot)));
        Ok(win)
    }

    /// Here the desktop decides how windows come and go.
    pub fn lively(self, _: PCWSTR) {}

    /// What lies behind a window shows wherever its picture is not solid. Some desktops blur it if they are asked.
    pub fn glass(self, glass: Glass) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.glass(slot.id, glass == Glass::Frosted));
        }
        self.redraw();
    }

    pub fn redraw(self) {
        if let Some(slot) = slot(self.hwnd) {
            slot.dirty.set(true);
        }
    }

    /// Puts the window somewhere on the screen, in real pixels.
    pub fn place(self, x: i32, y: i32, w: i32, h: i32) {
        let Some(slot) = slot(self.hwnd) else { return };
        if !slot.is_exact.get() {
            slot.scale.set(monitor_under(POINT { x: x + w / 2, y: y + h / 2 }).scale);
        }
        slot.at.set((x, y));
        slot.size.set((w, h));
        slot.dirty.set(true);
        on_screen(|screen| screen.place(slot.id, x, y, w, h));
    }

    /// Makes the window a strip along the top of a screen that other windows leave free. It has to be hidden still.
    pub fn claim_top(self, screen: Rect, height: i32) {
        self.place(screen.x as i32, screen.y as i32, screen.w as i32, height);
        self.assign(Duty::Strip);
    }

    /// Puts the window behind all others, over a whole screen. It has to be hidden still.
    pub fn claim_ground(self, screen: Rect) {
        self.place(screen.x as i32, screen.y as i32, screen.w as i32, screen.h as i32);
        slot(self.hwnd).iter().for_each(|slot| slot.is_ground.set(true));
        self.assign(Duty::Ground);
    }

    fn assign(self, duty: Duty) {
        slot(self.hwnd).map(|slot| on_screen(|screen| screen.assign(slot.id, duty)));
    }

    /// Whether the window is only there for a moment: `Active(false)` comes with a click anywhere else then, even where
    /// no other window takes the keyboard from it.
    pub fn be_brief(self, on: bool) {
        let Some(slot) = slot(self.hwnd).filter(|slot| slot.is_brief.replace(on) != on) else { return };
        on_screen(|screen| screen.surround(slot.id, on));
        slot.dirty.set(true);
        if on && self.visible() {
            end_brief(Some(self));
        }
    }

    /// Puts the window on a screen of this scale, in the measures that `screen_at` gives for it.
    pub fn lay(self, at: Rect, scale: f32) {
        // Dividing and multiplying again can end a hair below a whole pixel.
        let real = |long: f32| (long * scale + 0.01).floor() as i32;
        self.place(real(at.x), real(at.y), real(at.w), real(at.h));
    }

    pub fn scale(self) -> f32 {
        slot(self.hwnd).map_or_else(scale::now, |slot| slot.scale.get())
    }

    pub fn show(self, how: SHOW_WINDOW_CMD) {
        if how == SW_HIDE {
            return self.hide();
        }
        let Some(slot) = slot(self.hwnd) else { return };
        slot.last_frame.set(None);
        slot.hiding.set(false);
        slot.dirty.set(true);
        slot.owed.set(None);
        let was_shown = slot.shown.replace(true);
        on_screen(|screen| {
            screen.show(slot.id);
            if how == SW_SHOWMAXIMIZED {
                screen.set_state(slot.id, State { maximised: true, ..slot.state.get() });
            }
        });
        if !was_shown && slot.is_brief.get() {
            end_brief(Some(self));
        }
        if !was_shown {
            slot.send(Event::Shown(true));
        }
        slot.render();
    }

    /// Hides the window and frees its bitmap.
    pub fn hide(self) {
        let Some(slot) = slot(self.hwnd) else { return };
        on_screen(|screen| screen.hide(slot.id));
        match slot.canvas.try_borrow_mut() {
            Ok(mut canvas) => *canvas = None,
            Err(_) => slot.hiding.set(true),
        }
        if slot.shown.replace(false) {
            slot.send(Event::Shown(false));
        }
    }

    pub fn vanish(self) {
        self.hide();
    }

    /// Brings the window to the front and gives it the keyboard.
    pub fn focus(self) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.focus(slot.id));
        }
    }

    /// Says how wide the clear edge around this menu is, in real pixels.
    pub(crate) fn air(self, wide: i32) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.air(slot.id, wide));
        }
    }

    /// Keeps the window above all others.
    pub fn stay_on_top(self, on: bool) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.stay_on_top(slot.id, on));
        }
    }

    pub fn size(self) -> (f32, f32) {
        let ((w, h), scale) = (self.real_size(), self.scale());
        ((w as f32 / scale).ceil(), (h as f32 / scale).ceil())
    }

    /// The size in real pixels.
    pub fn real_size(self) -> (i32, i32) {
        slot(self.hwnd).map_or((0, 0), |slot| slot.size.get())
    }

    /// What `framed` has to be given for a window as large as this one is now.
    pub fn outer_size(self) -> (i32, i32) {
        let ((w, h), scale) = (self.real_size(), self.scale());
        ((w as f32 / scale).round() as i32, (h as f32 / scale).round() as i32)
    }

    /// Where it is on the screens, as far as the display tells.
    pub fn area(self) -> Option<RECT> {
        let slot = slot(self.hwnd)?;
        let ((x, y), (w, h)) = (slot.at.get(), slot.size.get());
        Some(RECT { left: x, top: y, right: x + w, bottom: y + h })
    }

    pub fn visible(self) -> bool {
        slot(self.hwnd).is_some_and(|slot| slot.shown.get())
    }

    pub fn minimised(self) -> bool {
        slot(self.hwnd).is_some_and(|slot| slot.state.get().minimised)
    }

    pub fn maximised(self) -> bool {
        slot(self.hwnd).is_some_and(|slot| slot.state.get().maximised)
    }

    pub fn command(self, command: u32) {
        let Some(slot) = slot(self.hwnd) else { return };
        let now = slot.state.get();
        let state = match command & 0xFFF0 {
            SC_MINIMIZE => State { minimised: true, ..now },
            SC_MAXIMIZE => State { maximised: true, minimised: false, ..now },
            SC_RESTORE => State { maximised: now.maximised && now.minimised, minimised: false, ..now },
            SC_CLOSE => return self.ask_to_close(),
            SC_MOVE => {
                on_screen(|screen| screen.drag(slot.id));
                return;
            }
            _ => return,
        };
        on_screen(|screen| screen.set_state(slot.id, state));
    }

    /// Any thread may do this.
    pub fn post(self, message: u32, w: usize, l: isize) {
        say(self, Event::User(message, w, l));
    }

    pub fn timer(self, id: usize, ms: u32, _slack: u32) {
        let Some(slot) = slot(self.hwnd) else { return };
        let every = Duration::from_millis(ms.max(1) as u64);
        let mut timers = slot.timers.borrow_mut();
        timers.retain(|timer| timer.id != id);
        timers.push(Timer { id, every, next: Instant::now() + every });
    }

    pub fn stop_timer(self, id: usize) {
        if let Some(slot) = slot(self.hwnd) {
            slot.timers.borrow_mut().retain(|timer| timer.id != id);
        }
    }

    /// Lets other copies of this program find it, as `hand_over` does.
    pub fn sign(self, mark: PCWSTR) {
        let (Some(slot), sign) = (slot(self.hwnd), unsafe { mark.text() }) else { return };
        post::show(&sign);
        slot.sign.replace(Some(sign));
    }

    pub fn title(self, title: &str) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.title(slot.id, title));
        }
    }

    /// While a button is held, the display sends its moves to the window it went down in anyway.
    pub fn capture(self, _: bool) {}

    /// Where a place in the window is on the screen, in real pixels.
    pub fn screen(self, x: f32, y: f32) -> POINT {
        let Some(slot) = slot(self.hwnd) else { return POINT::default() };
        let (scale, at) = (slot.scale.get(), slot.at.get());
        POINT { x: at.0 + (x * scale) as i32, y: at.1 + (y * scale) as i32 }
    }

    /// Where a place on the screen, in real pixels, is in the window.
    pub fn inside(self, point: POINT) -> (f32, f32) {
        let Some(slot) = slot(self.hwnd) else { return (0.0, 0.0) };
        let (scale, at) = (slot.scale.get(), slot.at.get());
        ((point.x - at.0) as f32 / scale, (point.y - at.1) as f32 / scale)
    }

    /// Fills the whole screen with the window and returns how it was before.
    pub fn fill_screen(self) -> Before {
        let Some(slot) = slot(self.hwnd) else { return State::default() };
        let before = slot.state.get();
        on_screen(|screen| screen.set_state(slot.id, State { full: true, ..before }));
        before
    }

    pub fn leave_screen(self, before: &Before) {
        if let Some(slot) = slot(self.hwnd) {
            on_screen(|screen| screen.set_state(slot.id, State { full: false, ..*before }));
        }
    }

    /// Hands the view an event straight away.
    pub fn tell(self, event: Event) {
        if let Some(slot) = slot(self.hwnd) {
            slot.send(event);
        }
    }

    /// The next text that another copy of this program has given.
    pub fn handed(self) -> Option<String> {
        slot(self.hwnd)?.handed.borrow_mut().pop_front()
    }

    /// Takes the window away without a word to its view.
    pub fn close(self) {
        let gone = SLOTS.with_borrow_mut(|slots| {
            let at = slots.iter().position(|slot| slot.win == self)?;
            Some(slots.remove(at))
        });
        if let Some(slot) = gone {
            super::signs::shows(self, PCWSTR::null(), None);
            slot.sign.take().iter().for_each(|sign| post::hide(sign));
            on_screen(|screen| screen.close(slot.id));
        }
    }

    /// Sends the view an `Event::Close`, as Alt+F4 does. What answers that has to end by itself, with `quit` or `close`.
    pub fn ask_to_close(self) {
        say(self, Event::Close);
    }
}

/// Somebody turns to something else than the windows that are only there for a moment.
fn end_brief(but: Option<Win>) {
    let brief = SLOTS.with_borrow(|slots| slots.iter().filter(|slot| slot.is_brief.get() && Some(slot.win) != but && slot.win.visible()).cloned().collect::<Vec<_>>());
    brief.iter().for_each(|slot| slot.send(Event::Active(false)));
}

fn say(win: Win, event: Event) {
    if let Ok(mut posted) = POSTED.lock() {
        posted.push((win.hwnd.0 as usize, event));
    }
    let _ = rustix::io::write(bell(), &1u64.to_ne_bytes());
}

/// Goes to a window of this program.
pub fn switch_to(window: HWND) {
    let win = Win { hwnd: window };
    if win.minimised() {
        win.command(SC_RESTORE);
    }
    win.focus();
}

/// Gives text to a window of this program, which gets `User(WM_COPYDATA, …)` and then finds it in `handed`.
pub fn hand(window: HWND, text: &str) -> bool {
    slot(window).inspect(|slot| slot.take(text.into())).is_some()
}

/// Gives text to the window of this program that is open already, or is about to be. Returns false if there is none.
/// The window has to be marked with `sign`.
pub fn hand_over(mark: PCWSTR, text: &str) -> bool {
    post::hand_over(&unsafe { mark.text() }, text)
}

/// Gives text to whoever shows this mark now, without waiting for anybody. False if nobody does.
pub fn give(mark: PCWSTR, text: &str) -> bool {
    post::give(&unsafe { mark.text() }, text)
}

pub fn pointer() -> POINT {
    let (x, y) = on_screen(|screen| screen.pointer()).unwrap_or_default();
    POINT { x, y }
}

/// A place on the screen that the display calls `name`, as far as it has names for them.
pub fn place_on(name: &str) -> Option<POINT> {
    let (x, y) = on_screen(|screen| screen.named(name)).flatten()?.centre();
    Some(POINT { x: x as i32, y: y as i32 })
}

/// What the display calls the screen at this area, where it has names for them.
pub(crate) fn name_of(area: Rect) -> Option<String> {
    on_screen(|screen| screen.name_of(area)).flatten()
}

/// The screen that a place is on, or else the one nearest to it.
pub fn monitor_under(point: POINT) -> Monitor {
    let (x, y) = (point.x as f32, point.y as f32);
    let far = |area: &Rect| (area.x - x).max(x - area.right()).max(0.0) + (area.y - y).max(y - area.bottom()).max(0.0);
    let nowhere = Rect::new(0.0, 0.0, 1280.0, 800.0);
    MONITORS.with_borrow(|all| all.iter().min_by(|a, b| far(&a.area).total_cmp(&far(&b.area))).copied())
        .unwrap_or(Monitor { area: nowhere, work: nowhere, scale: scale::now(), rate: 60.0 })
}

/// The working area (without bars) of the monitor under the cursor, in real pixels.
pub fn monitor_at_cursor() -> Rect {
    monitor_under(pointer()).work
}

/// The area of the screen at `point`, which is real, in the measures of a screen at 100 %, and its scale.
pub fn screen_at(point: POINT, work: bool) -> (Rect, f32) {
    let Monitor { area, work: inner, scale, .. } = monitor_under(point);
    let area = if work { inner } else { area };
    (Rect::new(area.x / scale, area.y / scale, area.w / scale, area.h / scale), scale)
}

/// The working area of the screen at `point` in real pixels, and its scale.
pub fn work_at(point: POINT) -> (Rect, f32) {
    let monitor = monitor_under(point);
    (monitor.work, monitor.scale)
}

/// The area of every screen, in real pixels.
pub fn screens() -> Vec<RECT> {
    let real = |area: Rect| RECT { left: area.x as i32, top: area.y as i32, right: area.right() as i32, bottom: area.bottom() as i32 };
    MONITORS.with_borrow(|all| all.iter().map(|one| real(one.area)).collect())
}

pub(crate) fn monitors() -> Vec<Monitor> {
    MONITORS.with_borrow(Clone::clone)
}

pub(crate) fn largest_scale() -> f32 {
    MONITORS.with_borrow(|all| all.iter().map(|one| one.scale).fold(scale::now(), f32::max))
}

/// Changes the pointer at once. Its next move asks the view again.
pub fn point_with(pointer: Pointer) {
    for slot in SLOTS.with_borrow(Clone::clone) {
        if slot.pointer.get().is_some() {
            slot.point_with(pointer, (0, 0));
        }
    }
}

/// Keys of the keyboard, and the buttons of the mouse as long as this program has heard of them.
pub fn key_down(key: VIRTUAL_KEY) -> bool {
    if let Some(button) = match key {
        VK_LBUTTON => Some(Button::Left),
        VK_RBUTTON => Some(Button::Right),
        VK_MBUTTON => Some(Button::Middle),
        _ => None,
    } {
        return PRESSED.get() == Some(button);
    }
    HELD.get().has(key)
}

/// The letter on the key that was pressed last, whatever was held with it besides Shift.
pub fn pressed_letter() -> Option<char> {
    SIGN.get()
}

/// Whether `claim_top` can do anything. Not every display on Wayland lets programs put strips and menus where they like.
pub fn can_claim() -> bool {
    on_screen(|screen| screen.can_claim()).unwrap_or(false)
}

/// Some displays leave it to their own menus which windows stay above the others.
pub fn can_stay_on_top() -> bool {
    on_screen(|screen| screen.can_stay_on_top()).unwrap_or(false)
}

pub fn copy(text: &str) {
    copy_as(vec![(TEXT, text.into())]);
}

pub fn paste() -> Option<String> {
    let bytes = paste_first(&TEXTS)?;
    Some(String::from_utf8_lossy(&bytes).replace("\r\n", "\n"))
}

/// Puts the same thing on the clipboard in several ways, such as a picture and the file it is from.
pub fn copy_as(what: Vec<(&str, Vec<u8>)>) {
    let what = what.into_iter().map(|(kind, bytes)| (kind.to_string(), bytes)).collect();
    if let Ok(mut copied) = COPIED.lock() {
        *copied = Some(what);
    }
    if SCREEN.with_borrow(Option::is_some) {
        take_copied();
    } else {
        let _ = rustix::io::write(bell(), &1u64.to_ne_bytes());
    }
}

fn take_copied() {
    if let Some(what) = COPIED.lock().ok().and_then(|mut copied| copied.take()) {
        on_screen(|screen| screen.copy(std::sync::Arc::new(what)));
    }
}

/// What the clipboard holds, in every way that it can be had.
pub fn on_clipboard() -> Vec<String> {
    on_screen(|screen| screen.kinds()).unwrap_or_default()
}

/// The clipboard in the first of these ways that there is.
pub fn paste_first(kinds: &[&str]) -> Option<Vec<u8>> {
    let there = on_clipboard();
    let kind = kinds.iter().find(|kind| there.iter().any(|own| own == *kind))?;
    on_screen(|screen| screen.paste(kind)).flatten()
}

/// The files that were let go over a window, by the number that came with `Event::Dropped`.
pub fn dropped(number: usize) -> Vec<PathBuf> {
    DROPPED.with_borrow_mut(|all| all.get_mut(number).map(std::mem::take)).unwrap_or_default()
}

/// Lets `with` hear of files that are dragged over this window, again and again as long as they are there. It says what
/// letting go of them would do, and does it once that happens. Without it they come as `Event::Dropped`.
pub fn take_drags(win: Win, with: impl Fn(Drag) -> Fall + 'static) {
    if let Some(slot) = slot(win.hwnd) {
        slot.taker.replace(Some(Rc::new(with)));
    }
}

/// Lets the user drag files to another window, of this program or any other. Returns once they have let go.
pub fn drag(win: Win, paths: &[PathBuf], picture: Option<&Canvas>) {
    let Some(slot) = slot(win.hwnd) else { return };
    let names = paths.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>().join("\n");
    let what = vec![(FILES.to_string(), super::uri::of_paths(paths).into_bytes()), (TEXT.to_string(), names.into_bytes())];
    let load = Load { paths: Paths::new(paths.to_vec()), what: std::sync::Arc::new(what) };
    if on_screen(|screen| screen.carry(slot.id, load, picture)).unwrap_or(false) {
        run_until(|| !on_screen(|screen| screen.is_carrying()).unwrap_or(false));
        PRESSED.set(None);
    }
}

/// What lets a program that this window starts come to the front. `program` is the name that the desktop knows it by.
pub fn pass(win: Win, program: &str) -> Option<String> {
    let slot = slot(win.hwnd)?;
    on_screen(|screen| screen.pass(slot.id, program)).flatten()
}

/// The same from whichever window of this program is in front.
pub(crate) fn front_pass(program: &str) -> Option<String> {
    pass(Win { hwnd: front() }, program)
}

pub(crate) fn watch(with: Option<Watch>) {
    WATCH.set(with);
    on_screen(|screen| screen.menus(with.is_some()));
}

pub(crate) fn front() -> HWND {
    FRONT.get().and_then(by_id).map(|slot| slot.win.hwnd).unwrap_or_default()
}

impl Slot {
    fn take(&self, text: String) {
        self.handed.borrow_mut().push_back(text);
        self.send(Event::User(WM_COPYDATA, 0, 0));
    }

    /// Says what would become of the files, or does it.
    fn take_drag(&self, drag: Drag) -> Fall {
        if question_of(self.id).is_some() || ASKED.get() == Some(self.id) {
            return Fall::Nothing;
        }
        let (scale, taker) = (self.scale.get(), self.taker.borrow().clone());
        let drag = match drag {
            Drag::Over { x, y, paths } => Drag::Over { x: x / scale, y: y / scale, paths },
            Drag::Fell { x, y, paths, how } => Drag::Fell { x: x / scale, y: y / scale, paths, how },
            Drag::Gone => Drag::Gone,
        };
        match (taker, drag) {
            (Some(taker), drag) => return taker(drag),
            (None, Drag::Fell { paths, .. }) => {
                let number = DROPPED.with_borrow_mut(|all| {
                    all.push(paths.to_vec());
                    all.len() - 1
                });
                self.send(Event::Dropped(number));
            }
            _ => {}
        }
        Fall::Copy
    }

    fn area(&self) -> Rect {
        let ((x, y), (w, h)) = (self.at.get(), self.size.get());
        Rect::new(x as f32, y as f32, w as f32, h as f32)
    }

    /// Delivers an event, or keeps it for later if the view is busy handling another.
    fn send(&self, event: Event) {
        let mut waiting = self.waiting.borrow_mut();
        match (waiting.back_mut(), event) {
            // Only where the mouse is by now matters.
            (Some(last @ Event::Move(..)), Event::Move(..)) => *last = event,
            _ => waiting.push_back(event),
        }
        drop(waiting);
        self.deliver();
    }

    fn deliver(&self) {
        let Ok(mut view) = self.view.try_borrow_mut() else { return };
        loop {
            let next = self.waiting.borrow_mut().pop_front();
            let Some(event) = next else { return };
            scale::at(self.scale.get(), || view.event(self.win, event));
        }
    }

    /// Asks the view something, unless it is busy.
    fn ask<T>(&self, question: impl FnOnce(&dyn View) -> T) -> Option<T> {
        let view = self.view.try_borrow().ok()?;
        Some(scale::at(self.scale.get(), || question(&**view)))
    }

    fn is_plain(&self) -> bool {
        self.make == Make::Framed && self.state.get() == State::default()
    }

    /// Returns true if another frame is needed straight away.
    fn render(&self) -> bool {
        let moving = self.draw();
        self.deliver();
        moving
    }

    fn draw(&self) -> bool {
        let (w, h) = self.size.get();
        let (Ok(mut view), Ok(mut canvas)) = (self.view.try_borrow_mut(), self.canvas.try_borrow_mut()) else { return false };
        if w <= 0 || h <= 0 || !self.shown.get() {
            return false;
        }
        let scale = self.scale.get();
        if canvas.as_ref().is_none_or(|c| (c.real_size(), c.scale) != ((w, h), scale)) {
            *canvas = Some(Canvas::with_margin(w, h, 0, scale));
        }
        let Some(target) = canvas.as_mut() else { return false };
        let now = Instant::now();
        let dt = self.last_frame.get().map_or(1.0 / 240.0, |t| (now - t).as_secs_f32().min(0.05));
        self.dirty.set(false);
        let moving = scale::at(scale, || view.frame(self.win, target, dt));
        if self.hiding.take() {
            *canvas = None;
            self.last_frame.set(None);
            return false;
        }
        self.last_frame.set(moving.then_some(now));
        if matches!(self.make, Make::Framed | Make::Small) && !self.state.get().fills() && on_screen(|screen| screen.blends()).unwrap_or(false) {
            target.round_off(ROUND);
        }
        let answers = on_screen(|screen| screen.present(self.id, target)).unwrap_or(false);
        self.owed.set(answers.then_some(now));
        moving || self.dirty.get()
    }

    /// The side of the window that is pulled at this place.
    fn edge(&self, x: f32, y: f32) -> Edge {
        if !self.is_plain() {
            return (0, 0);
        }
        let ((w, h), near) = (self.size.get(), EDGE * self.scale.get());
        let side = |at: f32, long: i32| if at < near { -1 } else if at >= long as f32 - near { 1 } else { 0 };
        (side(x, w), side(y, h))
    }

    fn point_with(&self, pointer: Pointer, edge: Edge) {
        if self.pointer.replace(Some((pointer, edge))) != Some((pointer, edge)) {
            on_screen(|screen| screen.point_with(self.id, pointer, edge));
        }
    }

    fn press(&self, button: Button, px: f32, py: f32) {
        let (x, y) = (px / self.scale.get(), py / self.scale.get());
        if button != Button::Left {
            return self.send(Event::Down(button, x, y));
        }
        let now = Instant::now();
        let near = 4.0 * self.scale.get();
        let again = self.last_press.get().is_some_and(|(at, lx, ly)| now - at < TWICE && (px - lx).abs() <= near && (py - ly).abs() <= near);
        self.last_press.set((!again).then_some((now, px, py)));
        let edge = self.edge(px, py);
        if edge != (0, 0) {
            on_screen(|screen| screen.pull(self.id, edge));
            return;
        }
        match self.ask(|view| view.hit(x, y)) {
            Some(Hit::Maximise) => self.on_maximise.set(true),
            Some(Hit::Drag) if again && self.make == Make::Framed => self.switch_size(),
            Some(Hit::Drag) => _ = on_screen(|screen| screen.drag(self.id)),
            _ if again => self.send(Event::Double(x, y)),
            _ => self.send(Event::Down(button, x, y)),
        }
    }

    fn release(&self, button: Button, px: f32, py: f32) {
        let (x, y) = (px / self.scale.get(), py / self.scale.get());
        if button == Button::Left && self.on_maximise.take() {
            if self.ask(|view| view.hit(x, y)) == Some(Hit::Maximise) {
                self.switch_size();
            }
            return;
        }
        self.send(Event::Up(button, x, y));
    }

    fn switch_size(&self) {
        self.win.command(if self.state.get().maximised { SC_RESTORE } else { SC_MAXIMIZE });
    }

    fn moved(&self, px: f32, py: f32) {
        let (x, y) = (px / self.scale.get(), py / self.scale.get());
        self.send(Event::Move(x, y));
        let edge = self.edge(px, py);
        self.point_with(self.ask(|view| view.pointer()).unwrap_or(Pointer::Arrow), edge);
    }

    /// The next of its timers that is due, as often as it is asked.
    fn due(&self, now: Instant) -> Option<usize> {
        let mut timers = self.timers.borrow_mut();
        let timer = timers.iter_mut().find(|timer| timer.next <= now)?;
        timer.next = now + timer.every;
        Some(timer.id)
    }

    fn is_seen(&self) -> bool {
        self.shown.get() && !self.state.get().minimised
    }

    /// The display has not asked for another picture yet.
    fn has_to_wait(&self, now: Instant) -> bool {
        self.owed.get().is_some_and(|since| now - since < IMPATIENCE)
    }
}

/// Runs `job` from the message loop, when no view is in the middle of an event.
pub fn later(job: impl FnOnce() + 'static) {
    LATER.with_borrow_mut(|jobs| jobs.push(Box::new(job)));
}

/// For menus and drags, which run a message loop of their own. Here that is the same loop.
pub fn modal<T>(job: impl FnOnce() -> T) -> T {
    job()
}

/// Runs until `quit`. Animates once per screen refresh and sleeps otherwise.
pub fn run() {
    while turn(&|| false) {}
    let open = SLOTS.with_borrow(Clone::clone);
    open.iter().for_each(|slot| slot.win.close());
    take_copied();
    on_screen(|screen| {
        screen.take();
        keeper::leave_behind(screen);
    });
    POST.set(None);
}

/// Runs only until `done`, for a view that waits for an answer in the middle of an event.
pub fn run_until(done: impl Fn() -> bool) {
    while !done() {
        if !turn(&done) {
            return quit();
        }
    }
}

/// Lets a window wait for the answer to a question that somebody else asks. It goes on drawing, but takes no clicks.
pub fn while_asked(owner: HWND, is_answered: impl Fn() -> bool) {
    let before = ASKED.replace(slot(owner).map(|slot| slot.id));
    run_until(is_answered);
    ASKED.set(before);
}

/// How soon a second click has to come to belong to the first.
pub fn double_click() -> Duration {
    TWICE
}

/// Wakes the thread of the windows, from any other.
pub fn wake() {
    let _ = rustix::io::write(bell(), &1u64.to_ne_bytes());
}

/// Sends what is typed to another window than the one in front, and returns where it went before.
pub(crate) fn redirect_keys(to: Option<HWND>) -> Option<HWND> {
    KEYS.replace(to)
}

pub fn quit() {
    ENDS.set(true);
}

/// Handles what has come in, draws, and waits for more. Returns false once the program should end.
fn turn(done: &dyn Fn() -> bool) -> bool {
    let news = on_screen(|screen| screen.take()).unwrap_or_default();
    news.into_iter().for_each(hear);
    hover();
    read_post();
    take_copied();
    let posted = POSTED.lock().map(|mut posted| std::mem::take(&mut *posted)).unwrap_or_default();
    for (window, event) in posted {
        Win { hwnd: HWND(window as *mut _) }.tell(event);
    }
    let slots = SLOTS.with_borrow(Clone::clone);
    let now = Instant::now();
    for slot in &slots {
        // Each rings once at the most, and a view may stop any of them meanwhile.
        let count = slot.timers.borrow().len();
        for _ in 0..count {
            let Some(id) = slot.due(now) else { break };
            slot.send(Event::Timer(id));
        }
    }
    LATER.take().into_iter().for_each(|job| job());
    if ENDS.get() {
        return false;
    }
    if done() {
        return true;
    }
    let slots = SLOTS.with_borrow(Clone::clone);
    let mut moving = false;
    for slot in slots.iter().filter(|slot| slot.dirty.get() || slot.last_frame.get().is_some()) {
        if !slot.is_seen() {
            slot.last_frame.set(None);
        } else if slot.has_to_wait(now) {
            moving = true;
        } else {
            moving |= slot.render();
        }
    }
    wait(&slots, moving);
    true
}

/// What is held still over a window may still change what it does: a list scrolls, or somebody presses a key.
fn hover() {
    let Some((id, x, y, paths, _)) = HOVER.with_borrow_mut(|hover| hover.take_if(|(.., heard)| heard.elapsed() >= STILL)) else { return };
    hear(News::Drag(id, Drag::Over { x, y, paths }));
}

/// Sleeps until something comes in, a timer rings or the next picture is due.
fn wait(slots: &[Rc<Slot>], moving: bool) {
    let now = Instant::now();
    let rings = slots.iter().flat_map(|slot| slot.timers.borrow().iter().map(|timer| timer.next).collect::<Vec<_>>()).min();
    let picture = moving.then(|| {
        let waits = slots.iter().filter_map(|slot| slot.owed.get()).map(|since| since + IMPATIENCE).min();
        let rate = MONITORS.with_borrow(|all| all.iter().map(|one| one.rate).fold(60.0, f32::max));
        waits.unwrap_or(now + Duration::from_secs_f32(1.0 / rate))
    });
    let asks = on_screen(|screen| screen.settle()).flatten();
    let hover = HOVER.with_borrow(|hover| hover.as_ref().map(|(.., heard)| *heard + STILL));
    let has_more = !POSTED.lock().map(|posted| posted.is_empty()).unwrap_or(true) || LATER.with_borrow(|jobs| !jobs.is_empty());
    let until = if has_more { Some(now) } else { [rings, picture, asks, hover].into_iter().flatten().min() };
    let patience = until.map(|until| {
        let left = until.saturating_duration_since(now);
        Timespec { tv_sec: left.as_secs() as _, tv_nsec: left.subsec_nanos() as _ }
    });
    SCREEN.with_borrow(|screen| {
        POST.with_borrow(|post| {
            let bell = bell();
            let mut all = vec![PollFd::new(bell, PollFlags::IN)];
            all.extend(screen.iter().map(|screen| PollFd::from_borrowed_fd(screen.fd(), PollFlags::IN)));
            all.extend(post.iter().map(|post| PollFd::from_borrowed_fd(post.fd(), PollFlags::IN)));
            let _ = poll(&mut all, patience.as_ref());
            let _ = rustix::io::read(bell.as_fd(), &mut [0u8; 8]);
        });
    });
}

fn read_post() {
    while let Some(letter) = POST.with_borrow(|post| post.as_ref().and_then(Post::take)) {
        match letter {
            Letter::News => {
                crate::settings::Settings::load();
                SLOTS.with_borrow(|slots| slots.iter().for_each(|slot| slot.dirty.set(true)));
            }
            Letter::Text { sign, pass, text } => {
                if !pass.is_empty() {
                    on_screen(|screen| screen.allow(&pass));
                }
                if let Some(win) = super::signs::window_of(&sign) {
                    win.focus();
                    continue;
                }
                let slots = SLOTS.with_borrow(Clone::clone);
                if let Some(slot) = slots.iter().find(|slot| slot.sign.borrow().as_ref() == Some(&sign)) {
                    slot.take(text);
                }
            }
        }
    }
}

/// Where keys go.
fn typed_in(id: Id) -> Option<Rc<Slot>> {
    KEYS.get().and_then(slot).or_else(|| by_id(id)).filter(|slot| question_of(slot.id).is_none() && ASKED.get() != Some(slot.id))
}

/// What has to be answered before this window goes on.
fn question_of(id: Id) -> Option<Rc<Slot>> {
    SLOTS.with_borrow(|slots| slots.iter().find(|slot| slot.owner == Some(id) && slot.shown.get()).cloned())
}

fn hear(news: News) {
    match news {
        News::Moved(id, x, y) => {
            if let Some(slot) = by_id(id).filter(|slot| slot.at.replace((x, y)) != (x, y)) {
                let scale = monitor_under(POINT { x: x + slot.size.get().0 / 2, y: y + slot.size.get().1 / 2 }).scale;
                if slot.make == Make::Framed && slot.scale.replace(scale) != scale {
                    slot.dirty.set(true);
                }
                slot.send(Event::User(WM_MOVE, 0, 0));
            }
        }
        News::Resized(id, w, h) => {
            if let Some(slot) = by_id(id).filter(|slot| slot.size.replace((w, h)) != (w, h)) {
                slot.dirty.set(true);
                slot.send(Event::Resized);
            }
        }
        News::Scale(id, scale) => {
            if let Some(slot) = by_id(id).filter(|slot| !slot.is_exact.get() && slot.scale.replace(scale) != scale) {
                slot.dirty.set(true);
                slot.send(Event::User(WM_DISPLAYCHANGE, 0, 0));
            }
        }
        News::State(id, state) => {
            let Some(slot) = by_id(id) else { return };
            let before = slot.state.replace(state);
            slot.dirty.set(true);
            if before.minimised != state.minimised {
                slot.send(Event::Shown(!state.minimised));
            }
            if (State { minimised: false, ..before }) != (State { minimised: false, ..state }) {
                slot.send(Event::Resized);
            }
        }
        News::Pointer(id, x, y) => by_id(id).iter().for_each(|slot| slot.moved(x, y)),
        News::Left(id) => {
            // As long as a button is held, no display takes the pointer away from a window.
            PRESSED.set(None);
            if let Some(slot) = by_id(id) {
                slot.pointer.set(None);
                slot.send(Event::Leave);
            }
        }
        News::Press(id, button, x, y) => {
            PRESSED.set(Some(button));
            if let Some(question) = question_of(id) {
                return question.win.focus();
            }
            if ASKED.get() == Some(id) {
                return;
            }
            let under = by_id(id).filter(|slot| {
                let ((w, h), beside) = (slot.size.get(), if slot.is_plain() { EDGE * slot.scale.get() } else { 0.0 });
                x >= -beside && y >= -beside && x < w as f32 + beside && y < h as f32 + beside
            });
            let may = WATCH.get().is_none_or(|watch| watch(under.as_ref().map(|slot| slot.win.hwnd), button));
            if under.as_ref().is_none_or(|slot| slot.is_ground.get()) && may {
                end_brief(None);
            }
            under.filter(|_| may).iter().for_each(|slot| slot.press(button, x, y));
        }
        News::Release(id, button, x, y) => {
            PRESSED.set(None);
            by_id(id).iter().for_each(|slot| slot.release(button, x, y));
        }
        News::Wheel(id, by) => by_id(id).iter().for_each(|slot| slot.send(Event::Wheel(by))),
        News::Held(held) => HELD.set(held),
        News::Key(id, key, sign) => {
            let Some(slot) = typed_in(id) else { return };
            SIGN.set(sign);
            if key == VK_F4 && key_down(VK_MENU) {
                return slot.win.ask_to_close();
            }
            slot.send(Event::Key(key.0));
        }
        News::Text(id, letter) => typed_in(id).iter().for_each(|slot| slot.send(Event::Char(letter))),
        News::Focus(id, on) => {
            if on {
                FRONT.set(Some(id));
            } else if FRONT.get() == Some(id) {
                FRONT.set(None);
            }
            by_id(id).iter().for_each(|slot| slot.send(Event::Active(on)));
        }
        News::Ready(id) => by_id(id).iter().for_each(|slot| slot.owed.set(None)),
        News::Paint(id) => by_id(id).iter().for_each(|slot| slot.dirty.set(true)),
        News::Close(id) => match question_of(id) {
            Some(question) => question.win.focus(),
            None => by_id(id).iter().filter(|_| ASKED.get() != Some(id)).for_each(|slot| slot.send(Event::Close)),
        },
        News::Dismissed => _ = WATCH.get().map(|watch| watch(None, Button::Left)),
        News::Drag(id, drag) => {
            let Some(slot) = by_id(id) else { return };
            let now = match &drag {
                Drag::Over { x, y, paths } => Some((id, *x, *y, paths.clone(), Instant::now())),
                _ => None,
            };
            let is_over = now.is_some();
            HOVER.set(now);
            let fall = slot.take_drag(drag);
            if is_over {
                on_screen(|screen| screen.answer(fall));
            }
        }
        News::Screens => {
            let shapes = || MONITORS.with_borrow(|all| all.iter().map(|one| (one.area, one.scale)).collect::<Vec<_>>());
            let before = shapes();
            look_at_monitors();
            // That a bar takes its room from a screen does not make it another one.
            if shapes() != before {
                let slots = SLOTS.with_borrow(Clone::clone);
                slots.iter().for_each(|slot| slot.send(Event::User(WM_DISPLAYCHANGE, 0, 0)));
            }
        }
    }
}
