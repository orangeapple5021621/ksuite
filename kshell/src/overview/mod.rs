//! Win+Tab: every open window at once. They glide apart from where they are, on each screen by itself, and
//! back together once one is chosen. The pictures are live, and the graphics card moves them.

mod layout;
mod stage;
mod swing;

use crate::keys::{self, Turn};
use crate::running::{self, Task};
use kit::window::{monitor_area, switch_to};
use kit::{rgb, rgba, scale, theme, Align, Canvas, Rect, Style, Text};
use layout::Way;
use stage::{Plate, Pose, Stage};
use std::cell::RefCell;
use std::time::Instant;
use swing::Feel;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::DirectComposition::IDCompositionGaussianBlurEffect;
use windows::Win32::Graphics::Dwm::{DwmFlush, DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("ksuite overview");
const GONE: usize = 1;
const WATCH: usize = 2;

const SPREAD: Feel = Feel(0.42, 0.86);
const GATHER: Feel = Feel(0.32, 0.98);
const POINT_OUT: Feel = Feel(0.24, 0.80);
const FADE: Feel = Feel(0.22, 0.98);

const BLUR: f32 = 22.0;
/// How much of the desktop's colours the paper over it hides.
const HAZE: f32 = 0.34;
const EDGE: f32 = 44.0;
const ROUND: f32 = 12.0;
/// The coloured frame around the chosen window.
const FRAME: f32 = 5.0;
const CROSS: f32 = 30.0;
/// Shadows are soft, so a quarter of the pixels is plenty.
const COARSE: f32 = 4.0;
const SHADOW: f32 = 15.0;
const WORDS: Style = Style::ui(13.0, 600);
const PILL: f32 = 30.0;

struct Card {
    task: Task,
    /// Where the window really is, or None while it is minimised. Like all places here it is measured
    /// from the corner of its screen, as if that were at 100 %.
    from: Option<Rect>,
    to: Rect,
    picture: Plate,
    shadow: Plate,
    title: Plate,
    /// The size its shadow and title were drawn for.
    drawn: Rect,
}

struct Screen {
    host: HWND,
    /// In real pixels.
    area: Rect,
    scale: f32,
    stage: Stage,
    desktop: Vec<(Plate, IDCompositionGaussianBlurEffect)>,
    haze: Plate,
    frame: Plate,
    cross: Plate,
    cards: Vec<Card>,
}

struct Overview {
    screens: Vec<Screen>,
    /// Screen and card.
    chosen: Option<(usize, usize)>,
    closing: bool,
    /// Animations are off in Windows.
    still: bool,
    /// Where the mouse was last. One that only rests there chooses nothing.
    mouse: POINT,
    /// The window that has the keyboard.
    front: HWND,
}

thread_local! {
    static OPEN: RefCell<Option<Overview>> = const { RefCell::new(None) };
}

pub fn is_possible() -> bool {
    stage::is_possible()
}

/// Win+Tab, or a key while everything is spread out.
pub fn key(turn: Option<Turn>) {
    let open = OPEN.with_borrow(|open| open.as_ref().map(|open| open.closing));
    match (open, turn) {
        (None, None) => open_up(),
        (Some(false), _) => OPEN.with_borrow_mut(|open| if let Some(open) = open { open.key(turn) }),
        _ => {}
    }
}

fn open_up() {
    let overview = Overview::new(running::list());
    keys::look(overview.is_some());
    OPEN.set(overview);
}

/// The visible part of a window; around it Windows keeps a few more pixels for resizing.
fn bounds(window: HWND) -> Rect {
    let mut area = RECT::default();
    unsafe {
        let into = &mut area as *mut _ as *mut _;
        if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, into, size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(window, &mut area);
        }
    }
    rect(area)
}

fn rect(area: RECT) -> Rect {
    Rect::new(area.left as f32, area.top as f32, (area.right - area.left) as f32, (area.bottom - area.top) as f32)
}

/// A place on the screen `area`, both in real pixels, as it is measured there.
fn counted(r: Rect, area: Rect, scale: f32) -> Rect {
    Rect::new((r.x - area.x) / scale, (r.y - area.y) / scale, r.w / scale, r.h / scale)
}

/// Where a minimised window will be once it is back.
fn normal_place(window: HWND) -> Rect {
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let _ = unsafe { GetWindowPlacement(window, &mut place) };
    let place = rect(place.rcNormalPosition);
    // Some programs have never said how large their window will be.
    let (w, h) = stage::picture_size(window).unwrap_or((640.0, 400.0));
    if place.w > 1.0 && place.h > 1.0 { place } else { Rect { w, h, ..place } }
}

/// All screens, without the strip that belongs to the bar.
fn screens() -> Vec<(HMONITOR, Rect)> {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<(HMONITOR, Rect)>)).push((monitor, monitor_area(monitor, true)));
        true.into()
    }
    let mut all: Vec<(HMONITOR, Rect)> = Vec::new();
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// The windows that make up the desktop with its icons, the lowest first.
fn desktops() -> Vec<HWND> {
    let mut all = Vec::new();
    for class in [w!("WorkerW"), w!("Progman")] {
        let mut last = None;
        while let Ok(window) = unsafe { FindWindowExW(None, last, class, None) } {
            if unsafe { IsWindowVisible(window) }.as_bool() && bounds(window).w > 0.0 {
                all.push(window);
            }
            last = Some(window);
        }
    }
    let order = stacked();
    all.sort_by_key(|window| std::cmp::Reverse(order.iter().position(|other| other == window)));
    all
}

/// All windows, the one in front first.
fn stacked() -> Vec<HWND> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HWND>)).push(window);
        true.into()
    }
    let mut all: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut all as *mut _ as isize)) };
    all
}

fn host(area: Rect) -> Result<HWND> {
    static KNOWN: std::sync::Once = std::sync::Once::new();
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        KNOWN.call_once(|| {
            let arrow = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, hCursor: arrow, lpszClassName: CLASS, ..Default::default() });
        });
        let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        CreateWindowExW(style, CLASS, w!("All windows"), WS_POPUP, area.x as i32, area.y as i32, area.w as i32, area.h as i32, None, None, Some(instance), None)
    }
}

unsafe extern "system" fn on_message(host: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let (px, py) = (l.0 as i16 as f32, (l.0 >> 16) as i16 as f32);
    // Windows may call this while the overview is at work on something else, and that comes first.
    let act = |act: &dyn Fn(&mut Overview, usize, (f32, f32))| {
        OPEN.with(|open| {
            let Ok(mut open) = open.try_borrow_mut() else { return };
            let Some(open) = open.as_mut().filter(|open| !open.closing) else { return };
            if let Some(at) = open.screens.iter().position(|screen| screen.host == host) {
                let scale = open.screens[at].scale;
                act(open, at, (px / scale, py / scale));
            }
        });
    };
    match message {
        WM_MOUSEMOVE => act(&|open, screen, at| open.hover(screen, at)),
        WM_LBUTTONUP => act(&|open, screen, at| open.click(screen, at)),
        WM_MBUTTONUP => act(&|open, screen, at| if let Some(card) = open.at(screen, at) { open.close_window((screen, card)) }),
        WM_TIMER if w.0 == WATCH => act(&|open, _, _| open.tidy()),
        WM_TIMER if w.0 == GONE => {
            let _ = KillTimer(Some(host), GONE);
            drop(OPEN.take());
            kit::window::trim_memory();
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return DefWindowProcW(host, message, w, l),
    }
    LRESULT(0)
}

/// A shadow lies around its window, a little lower.
fn shadow_at(card: Rect, drawn: Rect) -> Rect {
    let (x, y) = (SHADOW * COARSE * card.w / drawn.w.max(1.0), SHADOW * COARSE * card.h / drawn.h.max(1.0));
    Rect::new(card.x - x, card.y - y + 8.0, card.w + x * 2.0, card.h + y * 2.0)
}

fn frame_at(card: Rect) -> Rect {
    card.inset(-FRAME)
}

fn cross_at(card: Rect) -> Rect {
    Rect::around(card.x + 2.0, card.y + 2.0, CROSS, CROSS)
}

fn title_at(card: Rect, wide: f32) -> Rect {
    Rect::new((card.centre().0 - wide / 2.0).round(), card.bottom() + 8.0, wide, PILL)
}

impl Screen {
    fn new(area: Rect, scale: f32, tasks: Vec<Task>, feel: Feel) -> Result<Self> {
        let host = host(area)?;
        scale::at(scale, || Self::fill(host, area, scale, tasks, feel)).inspect_err(|_| _ = unsafe { DestroyWindow(host) })
    }

    fn fill(host: HWND, area: Rect, scale: f32, tasks: Vec<Task>, feel: Feel) -> Result<Self> {
        let mut stage = Stage::new(host, scale)?;
        let here = |r: Rect| counted(r, area, scale);
        let whole = here(area);
        let mut desktop = Vec::new();
        for window in desktops() {
            let from = bounds(window);
            let part = Rect { x: area.x - from.x, y: area.y - from.y, ..area };
            // Without its picture there is still the paper.
            if let Ok(plate) = stage.window(window, part, Pose { at: whole, seen: 1.0, round: 0.0 }) {
                let blur = stage.soften(&plate, feel, BLUR)?;
                desktop.push((plate, blur));
            }
        }

        let mut paint = Canvas::new(48, 16);
        paint.clear(rgba(0, 0));
        paint.fill(Rect::new(0.0, 0.0, 16.0, 16.0), 0.0, theme::pick(rgb(0xF2F2F5), rgb(0x08080A)));
        paint.fill(Rect::new(16.0, 0.0, 16.0, 16.0), 0.0, theme::accent());
        let paint = stage.drawing(&paint)?;
        let bare = if desktop.is_empty() { 1.0 } else { 0.0 };
        let haze = stage.plate(&paint, Rect::new(4.0, 4.0, 8.0, 8.0), Pose { at: whole, seen: bare, round: 0.0 })?;

        // Drawn from the lowest up, so the first moment looks like nothing has happened yet.
        let order = stacked();
        let mut tasks = tasks;
        tasks.sort_by_key(|task| std::cmp::Reverse(order.iter().position(|window| *window == task.window)));
        let from: Vec<Option<Rect>> = tasks.iter().map(|task| (!unsafe { IsIconic(task.window) }.as_bool()).then(|| here(bounds(task.window)))).collect();
        let shapes: Vec<Rect> = tasks.iter().zip(&from).map(|(task, from)| from.unwrap_or_else(|| here(normal_place(task.window)))).collect();
        let places = layout::arrange(&shapes, whole.inset(EDGE));
        let widest: Vec<f32> = places.iter().map(|place| place.w.clamp(180.0, 420.0)).collect();
        let (words, wide) = titles(&tasks, &widest);
        let words = stage.drawing(&words)?;
        let (shadows, parts) = shadows(&places);
        let shadows = stage.drawing(&shadows)?;

        let frame = stage.plate(&paint, Rect::new(20.0, 4.0, 8.0, 8.0), Pose { at: Rect::new(whole.w / 2.0, whole.h / 2.0, 8.0, 8.0), seen: 0.0, round: 2.0 })?;
        let mut layers = Vec::new();
        for (i, task) in tasks.iter().enumerate() {
            let start = from[i].unwrap_or_else(|| places[i].inset(places[i].w * 0.05));
            let seen = from[i].is_some() as u8 as f32;
            let shadow = stage.plate(&shadows, parts[i], Pose { at: shadow_at(start, places[i]), seen: 0.0, round: 0.0 })?;
            let size = stage::picture_size(task.window).unwrap_or((shapes[i].w, shapes[i].h));
            let round = if unsafe { IsZoomed(task.window) }.as_bool() { 0.0 } else { 8.0 };
            let picture = stage.window(task.window, Rect::new(0.0, 0.0, size.0, size.1), Pose { at: start, seen, round });
            layers.push((shadow, picture));
        }
        let mut cards = Vec::new();
        for (i, (task, (shadow, picture))) in tasks.into_iter().zip(layers).enumerate() {
            // Some windows show nobody what is in them.
            let Ok(picture) = picture else { continue };
            let row = Rect::new(0.0, i as f32 * (PILL + 2.0), wide[i], PILL);
            let title = stage.plate(&words, row, Pose { at: title_at(places[i], wide[i]), seen: 0.0, round: 0.0 })?;
            cards.push(Card { task, from: from[i], to: places[i], picture, shadow, title, drawn: places[i] });
        }
        let cross = stage.drawing(&cross())?;
        let cross = stage.plate(&cross, Rect::new(0.0, 0.0, CROSS, CROSS), Pose { at: Rect::new(0.0, 0.0, CROSS, CROSS), seen: 0.0, round: 0.0 })?;
        stage.settle();
        Ok(Self { host, area, scale, stage, desktop, haze, frame, cross, cards })
    }

    fn whole(&self) -> Rect {
        counted(self.area, self.area, self.scale)
    }

    /// Sends every card to its place, and the frame along with the chosen one.
    fn spread(&mut self, chosen: Option<usize>, feel: Feel, fade: Feel, now: Instant) {
        let (stage, whole) = (&self.stage, self.whole());
        if let Some(card) = chosen.and_then(|chosen| self.cards.get(chosen)) {
            let round = ROUND + FRAME - 1.0;
            if self.frame.goal().seen == 0.0 {
                let start = card.picture.goal().at;
                let _ = self.frame.jump(Pose { at: frame_at(start), seen: 0.0, round });
                let _ = self.cross.jump(Pose { at: cross_at(start), seen: 0.0, round: 0.0 });
            }
            let _ = stage.send(&mut self.frame, Pose { at: frame_at(card.to), seen: 1.0, round }, feel, now);
            let _ = stage.send(&mut self.cross, Pose { at: cross_at(card.to), seen: 1.0, round: 0.0 }, feel, now);
        }
        let _ = stage.send(&mut self.haze, Pose { at: whole, seen: if self.desktop.is_empty() { 1.0 } else { HAZE }, round: 0.0 }, fade, now);
        for card in &mut self.cards {
            let _ = stage.send(&mut card.picture, Pose { at: card.to, seen: 1.0, round: ROUND }, feel, now);
            let _ = stage.send(&mut card.shadow, Pose { at: shadow_at(card.to, card.drawn), seen: 1.0, round: 0.0 }, feel, now);
            let wide = card.title.width();
            let _ = stage.send(&mut card.title, Pose { at: title_at(card.to, wide), seen: 1.0, round: 0.0 }, feel, now);
        }
        stage.commit();
    }

    /// Frames a card, or no card at all.
    fn point_out(&mut self, card: Option<usize>, was_here: bool, feel: Feel) {
        let now = Instant::now();
        let Some(card) = card.and_then(|card| self.cards.get(card)) else {
            for plate in [&mut self.frame, &mut self.cross] {
                let pose = Pose { seen: 0.0, ..plate.goal() };
                let _ = self.stage.send(plate, pose, FADE, now);
            }
            return self.stage.commit();
        };
        let around = Pose { at: frame_at(card.to), seen: 1.0, round: ROUND + FRAME - 1.0 };
        let corner = Pose { at: cross_at(card.to), seen: 1.0, round: 0.0 };
        for (plate, pose) in [(&mut self.frame, around), (&mut self.cross, corner)] {
            if !was_here {
                // It does not fly in from the last place it was needed at.
                let small = Rect::around(pose.at.centre().0, pose.at.centre().1, pose.at.w * 0.94, pose.at.h * 0.94);
                let _ = plate.jump(Pose { at: small, seen: 0.0, ..pose });
            }
            let _ = self.stage.send(plate, pose, feel, now);
        }
        self.stage.commit();
    }

    /// Everything goes back to where it is, and the chosen window comes to the front.
    fn gather(&mut self, chosen: Option<usize>, feel: Feel, now: Instant) -> f32 {
        let (stage, whole) = (&self.stage, self.whole());
        if let Some(card) = chosen.and_then(|chosen| self.cards.get(chosen)) {
            let _ = stage.raise(&card.shadow).and_then(|()| stage.raise(&card.picture));
        }
        let bare = if self.desktop.is_empty() { 1.0 } else { 0.0 };
        let _ = stage.send(&mut self.haze, Pose { at: whole, seen: bare, round: 0.0 }, feel, now);
        for (_, blur) in &self.desktop {
            let _ = stage.blur(blur, BLUR, 0.0, feel);
        }
        let framed = self.frame.goal().at;
        for (i, card) in self.cards.iter_mut().enumerate() {
            let round = if unsafe { IsZoomed(card.task.window) }.as_bool() { 0.0 } else { 8.0 };
            // A window that comes back from being minimised is only known to Windows by then.
            let back = (chosen == Some(i) && card.from.is_none()).then(|| normal_place(card.task.window));
            let back = back.map(|r| counted(r, self.area, self.scale));
            let (at, seen) = card.from.or(back).map_or((card.to.inset(card.to.w * 0.05), 0.0), |from| (from, 1.0));
            if frame_at(card.to) == framed {
                let _ = stage.send(&mut self.frame, Pose { at: frame_at(at), seen: 0.0, round: round + FRAME - 1.0 }, feel, now);
                let _ = stage.send(&mut self.cross, Pose { at: cross_at(at), seen: 0.0, round: 0.0 }, feel, now);
            }
            let _ = stage.send(&mut card.picture, Pose { at, seen, round }, feel, now);
            let _ = stage.send(&mut card.shadow, Pose { at: shadow_at(at, card.drawn), seen: 0.0, round: 0.0 }, feel, now);
            let title = Pose { seen: 0.0, ..card.title.goal() };
            let _ = stage.send(&mut card.title, title, Feel(feel.0 * 0.4, feel.1), now);
        }
        stage.commit();
        self.cards.iter().map(|card| card.picture.long()).fold(self.haze.long(), f32::max)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // The pictures have to be handed back while the window they are shown in is still there.
        self.cards.clear();
        self.desktop.clear();
        self.stage.empty();
        let _ = unsafe { DestroyWindow(self.host) };
    }
}

impl Overview {
    fn new(tasks: Vec<Task>) -> Option<Self> {
        let front = tasks.first()?.window;
        let mut lively = BOOL(1);
        let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut lively as *mut _ as *mut _), Default::default()) };
        let still = !lively.as_bool();
        let spread = if still { Feel(0.01, 0.9) } else { SPREAD };
        let mut made = Vec::new();
        for (monitor, area) in screens() {
            let here = tasks.iter().filter(|task| unsafe { MonitorFromWindow(task.window, MONITOR_DEFAULTTONEAREST) } == monitor);
            made.push(Screen::new(area, scale::of_monitor(monitor), here.cloned().collect(), spread).ok()?);
        }
        let mut mouse = POINT::default();
        let _ = unsafe { GetCursorPos(&mut mouse) };
        let mut overview = Self { screens: made, chosen: None, closing: false, still, mouse, front: unsafe { GetForegroundWindow() } };
        overview.chosen = overview.find(front);
        // The pictures need a moment to arrive, and until then the real windows are still to be seen.
        let _ = unsafe { DwmFlush() };
        for screen in &overview.screens {
            let _ = unsafe { ShowWindow(screen.host, SW_SHOWNA) };
        }
        let _ = unsafe { DwmFlush() };
        let now = Instant::now();
        let chosen = overview.chosen;
        overview.screens.iter_mut().enumerate().for_each(|(i, screen)| screen.spread(on(i, chosen), spread, spread, now));
        unsafe { SetTimer(Some(overview.screens.first()?.host), WATCH, 250, None) };
        Some(overview)
    }

    fn find(&self, window: HWND) -> Option<(usize, usize)> {
        self.screens.iter().enumerate().find_map(|(i, screen)| Some((i, screen.cards.iter().position(|card| card.task.window == window)?)))
    }

    /// Every card with its place on all screens together, in real pixels.
    fn places(&self) -> (Vec<(usize, usize)>, Vec<Rect>) {
        let all = self.screens.iter().enumerate().flat_map(|(s, screen)| {
            let (area, grown) = (screen.area, screen.scale);
            screen.cards.iter().enumerate().map(move |(c, card)| {
                let to = card.to;
                ((s, c), Rect::new(to.x * grown + area.x, to.y * grown + area.y, to.w * grown, to.h * grown))
            })
        });
        all.unzip()
    }

    fn key(&mut self, turn: Option<Turn>) {
        let (cards, places) = self.places();
        let at = cards.iter().position(|card| Some(*card) == self.chosen);
        let count = cards.len();
        let step = |by: usize| at.map_or(0, |at| (at + by) % count);
        let to = match turn {
            Some(Turn::Next) => Some(step(1)),
            Some(Turn::Back) => Some(step(count - 1)),
            Some(Turn::Left) => layout::next(&places, at.unwrap_or(0), Way::Left),
            Some(Turn::Right) => layout::next(&places, at.unwrap_or(0), Way::Right),
            Some(Turn::Up) => layout::next(&places, at.unwrap_or(0), Way::Up),
            Some(Turn::Down) => layout::next(&places, at.unwrap_or(0), Way::Down),
            Some(Turn::Go) => return self.finish(self.chosen),
            Some(Turn::Close) => return self.chosen.into_iter().for_each(|card| self.close_window(card)),
            Some(Turn::Cancel) | None => return self.finish(None),
        };
        if let Some(to) = to {
            self.choose(Some(cards[to]));
        }
    }

    fn choose(&mut self, card: Option<(usize, usize)>) {
        if card == self.chosen {
            return;
        }
        let before = std::mem::replace(&mut self.chosen, card);
        let feel = if self.still { Feel(0.01, 0.9) } else { POINT_OUT };
        for (i, screen) in self.screens.iter_mut().enumerate() {
            if on(i, before).is_some() || on(i, card).is_some() {
                screen.point_out(on(i, card), on(i, before).is_some(), feel);
            }
        }
    }

    fn at(&self, screen: usize, (x, y): (f32, f32)) -> Option<usize> {
        self.screens[screen].cards.iter().position(|card| Rect { h: card.to.h + layout::TITLE, ..card.to }.has(x, y))
    }

    fn on_cross(&self, screen: usize, (x, y): (f32, f32)) -> Option<(usize, usize)> {
        let chosen = self.chosen.filter(|(at, _)| *at == screen)?;
        self.screens[screen].cross.goal().at.inset(-3.0).has(x, y).then_some(chosen)
    }

    fn hover(&mut self, screen: usize, at: (f32, f32)) {
        let mut mouse = POINT::default();
        let _ = unsafe { GetCursorPos(&mut mouse) };
        if std::mem::replace(&mut self.mouse, mouse) == mouse {
            return;
        }
        if self.on_cross(screen, at).is_none() {
            if let Some(card) = self.at(screen, at) {
                self.choose(Some((screen, card)));
            }
        }
    }

    fn click(&mut self, screen: usize, at: (f32, f32)) {
        match (self.on_cross(screen, at), self.at(screen, at)) {
            (Some(card), _) => self.close_window(card),
            (None, card) => self.finish(card.map(|card| (screen, card))),
        }
    }

    fn close_window(&self, (screen, card): (usize, usize)) {
        let window = self.screens[screen].cards[card].task.window;
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }

    /// Windows that have closed go, and the others use the room.
    fn tidy(&mut self) {
        // Something new wants an answer, like whether to save, and must not stay hidden.
        let front = unsafe { GetForegroundWindow() };
        if std::mem::replace(&mut self.front, front) != front && !front.is_invalid() && self.find(front).is_none() && !desktops().contains(&front) {
            return self.finish(None);
        }
        let chosen = self.chosen.map(|(screen, card)| self.screens[screen].cards[card].task.window);
        let mut moved = false;
        let now = Instant::now();
        for i in 0..self.screens.len() {
            let screen = &mut self.screens[i];
            let count = screen.cards.len();
            let gone: Vec<Card> = screen.cards.extract_if(.., |card| !card.task.is_open()).collect();
            for card in &gone {
                [&card.picture, &card.shadow, &card.title].into_iter().for_each(|plate| screen.stage.remove(plate));
            }
            if screen.cards.len() == count {
                continue;
            }
            let shapes: Vec<Rect> = screen.cards.iter().map(|card| card.from.unwrap_or(card.to)).collect();
            let places = layout::arrange(&shapes, screen.whole().inset(EDGE));
            screen.cards.iter_mut().zip(places).for_each(|(card, place)| card.to = place);
            let still_there = screen.cards.iter().position(|card| Some(card.task.window) == chosen);
            screen.spread(still_there, SPREAD, FADE, now);
            moved = true;
        }
        if !moved {
            return;
        }
        if self.screens.iter().all(|screen| screen.cards.is_empty()) {
            return self.finish(None);
        }
        self.chosen = chosen.and_then(|window| self.find(window));
        if self.chosen.is_none() {
            self.screens.iter_mut().for_each(|screen| screen.point_out(None, true, POINT_OUT));
            let next = self.screens.iter().position(|screen| !screen.cards.is_empty()).map(|screen| (screen, 0));
            self.choose(next);
        }
    }

    fn finish(&mut self, card: Option<(usize, usize)>) {
        self.closing = true;
        keys::look(false);
        let feel = if self.still { Feel(0.01, 0.9) } else { GATHER };
        if let Some((screen, card)) = card {
            switch_to(self.screens[screen].cards[card].task.window);
        }
        let now = Instant::now();
        let long = self.screens.iter_mut().enumerate().map(|(i, screen)| {
            let _ = unsafe { KillTimer(Some(screen.host), WATCH) };
            screen.gather(on(i, card), feel, now)
        });
        let long = long.fold(0.0, f32::max);
        if let Some(screen) = self.screens.first() {
            unsafe { SetTimer(Some(screen.host), GONE, (long * 700.0) as u32 + 15, None) };
        }
    }
}

/// The card, if it is on this screen.
fn on(screen: usize, card: Option<(usize, usize)>) -> Option<usize> {
    card.filter(|(at, _)| *at == screen).map(|(_, card)| card)
}

/// The icon and title of every window, one below the other, and how wide each is.
fn titles(tasks: &[Task], widest: &[f32]) -> (Canvas, Vec<f32>) {
    const ICON: f32 = 20.0;
    let mut text = Text::new();
    let mut canvas = Canvas::new(424, (tasks.len().max(1) as f32 * (PILL + 2.0)) as i32);
    canvas.clear(rgba(0, 0));
    let mut wide = Vec::with_capacity(tasks.len());
    for (i, (task, widest)) in tasks.iter().zip(widest).enumerate() {
        let y = i as f32 * (PILL + 2.0);
        let icon = task.icon();
        let left = if icon.is_some() { 12.0 + ICON + 8.0 } else { 14.0 };
        let title = text.fit(&task.title, WORDS, widest - left - 14.0);
        let pill = Rect::new(0.0, y, (left + text.width(&title, WORDS) + 14.0).ceil(), PILL);
        canvas.fill(pill, PILL / 2.0, theme::panel().fade(0.86));
        if let Some(icon) = icon {
            canvas.sprite(&icon, Rect::new(12.0, y + (PILL - ICON) / 2.0, ICON, ICON), 1.0);
        }
        text.draw(&mut canvas, &title, WORDS, (left, y + PILL / 2.0 - 0.5), Align::Left, theme::ink());
        wide.push(pill.w);
    }
    (canvas, wide)
}

/// The shadow of every window at a quarter of its size, and where each is in the drawing.
fn shadows(places: &[Rect]) -> (Canvas, Vec<Rect>) {
    let mut parts = Vec::with_capacity(places.len());
    let (mut wide, mut y) = (1.0f32, 0.0);
    for place in places {
        let part = Rect::new(0.0, y, (place.w / COARSE).round() + SHADOW * 2.0, (place.h / COARSE).round() + SHADOW * 2.0);
        wide = wide.max(part.w);
        y += part.h + 1.0;
        parts.push(part);
    }
    let mut canvas = Canvas::new(wide as i32, y.max(1.0) as i32);
    canvas.clear(rgba(0, 0));
    for part in &parts {
        canvas.shadow(part.inset(SHADOW), ROUND / COARSE, 9.0, rgba(0x000000, 84));
    }
    (canvas, parts)
}

/// The button that closes the chosen window.
fn cross() -> Canvas {
    let mut canvas = Canvas::new(CROSS as i32, CROSS as i32);
    canvas.clear(rgba(0, 0));
    let disc = Rect::new(2.0, 1.0, CROSS - 4.0, CROSS - 4.0);
    canvas.shadow(Rect { y: disc.y + 1.0, ..disc }, disc.w / 2.0, 3.0, rgba(0x000000, 90));
    canvas.fill(disc, disc.w / 2.0, theme::panel());
    Text::new().draw(&mut canvas, "\u{E8BB}", Style::icon(9.0), disc.centre(), Align::Centre, theme::ink());
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait(time: Duration) {
        let end = Instant::now() + time;
        let mut message = MSG::default();
        while Instant::now() < end {
            while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                unsafe { DispatchMessageW(&message) };
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn is_hidden() -> bool {
        use windows::Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId};
        let mut name = [0u16; 64];
        let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.expect("a desktop");
        let _ = unsafe { GetUserObjectInformationW(HANDLE(desktop.0), UOI_NAME, Some(name.as_mut_ptr() as *mut _), 128, None) };
        String::from_utf16_lossy(&name).starts_with("k-")
    }

    /// Has to run on a desktop that nobody sees, with a few windows on it.
    #[test]
    #[ignore = "opens on the screen"]
    fn shows_every_window() {
        assert!(is_hidden(), "this closes windows, so it must not run among real ones");
        kit::window::init();
        kit::settings::Settings::load();
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        let front = unsafe { GetForegroundWindow() };
        running::list();
        wait(Duration::from_millis(1200));
        let start = Instant::now();
        open_up();
        println!("open after {:?}", start.elapsed());
        OPEN.with_borrow(|open| {
            let open = open.as_ref().expect("it did not open");
            for screen in &open.screens {
                println!("{:?}, {} pictures of the desktop", screen.area, screen.desktop.len());
                screen.cards.iter().for_each(|card| println!("   {:?} -> {:?}, {:?}", card.from, card.to, stage::picture_size(card.task.window)));
            }
        });
        wait(Duration::from_millis(1100));
        let start = Instant::now();
        key(Some(Turn::Right));
        println!("a key takes {:?}", start.elapsed());
        wait(Duration::from_millis(700));
        let start = Instant::now();
        key(None);
        println!("closing takes {:?}", start.elapsed());
        wait(Duration::from_millis(900));
        assert!(OPEN.with_borrow(|open| open.is_none()), "it is still open");
        assert_eq!(unsafe { GetForegroundWindow() }, front, "looking must not change which window is in front");

        let used = || unsafe {
            use windows::Win32::System::{ProcessStatus::*, Threading::*};
            let me = GetCurrentProcess();
            let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
            let _ = GetProcessMemoryInfo(me, &mut memory as *mut _ as *mut _, size_of_val(&memory) as u32);
            (memory.PrivateUsage / 1024, GetGuiResources(me, GR_GDIOBJECTS), GetGuiResources(me, GR_USEROBJECTS))
        };
        let mut seen = Vec::new();
        let rounds = std::env::var("ROUNDS").ok().and_then(|rounds| rounds.parse().ok()).unwrap_or(4);
        for _ in 0..rounds {
            for _ in 0..3 {
                key(None);
                wait(Duration::from_millis(60));
                key(None);
                wait(Duration::from_millis(420));
            }
            seen.push(used());
        }
        let cards = || OPEN.with_borrow(|open| open.iter().flat_map(|open| &open.screens).flat_map(|screen| &screen.cards).map(|card| (card.task.window, card.to)).collect::<Vec<_>>());
        key(None);
        wait(Duration::from_millis(600));
        let before = cards();
        let last = OPEN.with_borrow(|open| open.as_ref().and_then(|open| open.chosen).map(|(screen, card)| open.as_ref().unwrap().screens[screen].cards[card].task.window));
        key(Some(Turn::Close));
        wait(Duration::from_millis(1200));
        let after = cards();
        println!("closing one: {} windows, then {}", before.len(), after.len());
        assert!(after.len() + 1 == before.len() && after.iter().all(|(window, _)| Some(*window) != last), "the chosen window did not close");
        assert!(after.iter().any(|card| !before.contains(card)), "nobody used the room");
        let (host, window, at) = OPEN.with_borrow(|open| {
            let screen = &open.as_ref().unwrap().screens[0];
            let card = screen.cards.iter().find(|card| card.from.is_none()).expect("a minimised window");
            let (x, y) = card.to.centre();
            (screen.host, card.task.window, (x * screen.scale, y * screen.scale))
        });
        let _ = unsafe { PostMessageW(Some(host), WM_LBUTTONUP, WPARAM(0), LPARAM((at.1 as isize) << 16 | at.0 as isize)) };
        wait(Duration::from_millis(900));
        assert!(cards().is_empty() && !unsafe { IsIconic(window) }.as_bool(), "a click has to bring that window back");
        println!("private KB, drawing objects, windows after every three times: {seen:?}");
        let last = seen[rounds - 1];
        assert!(last.1 <= seen[0].1 + 2 && last.2 <= seen[0].2 + 16, "something is left behind each time");
    }
}
