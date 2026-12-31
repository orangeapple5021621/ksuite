//! One desktop makes way for the next: its windows leave to one side while the others come in from the other.

use super::stage::{self, Plate, Pose, Stage};
use super::swing::Feel;
use super::{bounds, counted, desktops, make, screens, shadow_at, shadows, stacked, WORDS};
use kit::{rgba, scale, theme, Align, Canvas, Rect, Text};
use std::cell::RefCell;
use std::time::Instant;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("ksuite desktops");
const PUSH: Feel = Feel(0.44, 0.97);
const FADE: Feel = Feel(0.22, 0.98);
/// Room between the two desktops while they move.
const GAP: f32 = 60.0;
const PILL: (f32, f32) = (150.0, 44.0);
/// From the lower edge of the screen to the name.
const UP: f32 = 96.0;

const ARRIVED: usize = 1;
const CLEAR: usize = 2;
const READ: usize = 3;
const GONE: usize = 4;
/// Windows lets windows fade that are hidden, and nobody should see that.
const TIME_TO_HIDE: u32 = 260;
const TIME_TO_READ: u32 = 350;

struct Sheet {
    host: HWND,
    area: Rect,
    scale: f32,
    stage: Stage,
    /// What does not move, and whether it is the desktop itself.
    still: Vec<(Plate, bool)>,
    moving: Vec<Plate>,
    name: Plate,
}

pub struct Slide {
    sheets: Vec<Sheet>,
    /// 1 if the next desktop comes from the right, or -1.
    side: f32,
    /// What has to be hidden once it is out of sight, and the desktop it is on.
    leaving: Vec<HWND>,
    from: usize,
}

thread_local! {
    static RUNNING: RefCell<Option<Slide>> = const { RefCell::new(None) };
}

/// Puts a picture of the screen in front of it, so that windows can come and go behind it. None if Windows can't,
/// or if nothing may move.
pub fn begin(leaving: &[HWND], to_the_right: bool, name: &str) -> Option<Slide> {
    if !super::is_possible() || !kit::window::may_animate() {
        return None;
    }
    let mut order: Vec<HWND> = stacked().into_iter().filter(|window| can_be_seen(*window)).collect();
    order.reverse();
    let desktop = desktops();
    let sheets = screens().into_iter().map(|(monitor, area)| Sheet::new(area, scale::of_monitor(monitor), &order, &desktop, leaving, name)).collect::<Result<Vec<_>>>().ok()?;
    let _ = unsafe { DwmFlush() };
    sheets.iter().for_each(|sheet| _ = unsafe { ShowWindow(sheet.host, SW_SHOWNA) });
    let _ = unsafe { DwmFlush() };
    Some(Slide { sheets, side: if to_the_right { 1.0 } else { -1.0 }, leaving: Vec::new(), from: 0 })
}

/// Only the name of a desktop, for a moment.
pub fn say(name: &str) {
    end();
    if !super::is_possible() {
        return;
    }
    let sheets = screens().into_iter().map(|(monitor, area)| Sheet::new(area, scale::of_monitor(monitor), &[], &[], &[], name)).collect::<Result<Vec<_>>>();
    let Ok(sheets) = sheets else { return };
    sheets.iter().for_each(|sheet| _ = unsafe { ShowWindow(sheet.host, SW_SHOWNA) });
    let mut slide = Slide { sheets, side: 0.0, leaving: Vec::new(), from: 0 };
    slide.show_name();
    slide.wait(READ, TIME_TO_READ);
    RUNNING.set(Some(slide));
}

/// Brings one that is still under way to its end.
pub fn end() {
    if let Some(slide) = RUNNING.take() {
        crate::spaces::put_away(&slide.leaving, slide.from);
    }
}

pub fn can_be_seen(window: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let _ = windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(window, windows::Win32::Graphics::Dwm::DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && cloaked == 0
    }
}

fn touches(a: Rect, b: Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// A window where it is right now, moved by `aside`.
pub fn picture(stage: &Stage, window: HWND, area: Rect, scale: f32, aside: f32) -> Option<Plate> {
    let place = bounds(window);
    let size = stage::picture_size(window).filter(|_| touches(place, area))?;
    let at = counted(place, area, scale);
    let round = if unsafe { IsZoomed(window) }.as_bool() { 0.0 } else { 8.0 };
    stage.window(window, Rect::new(0.0, 0.0, size.0, size.1), Pose { at: Rect { x: at.x + aside, ..at }, seen: 1.0, round }).ok()
}

/// The same with a shadow under it, as two that move together.
fn with_shadow(stage: &mut Stage, window: HWND, area: Rect, scale: f32, aside: f32) -> Option<[Plate; 2]> {
    let at = counted(bounds(window), area, scale);
    let (drawing, parts) = shadows(&[at]);
    let drawing = stage.drawing(&drawing).ok()?;
    let seen = !unsafe { IsZoomed(window) }.as_bool() as u8 as f32;
    let under = shadow_at(at, at);
    let shadow = stage.plate(&drawing, parts[0], Pose { at: Rect { x: under.x + aside, ..under }, seen, round: 0.0 }).ok()?;
    match picture(stage, window, area, scale, aside) {
        Some(picture) => Some([shadow, picture]),
        None => {
            stage.remove(&shadow);
            None
        }
    }
}

impl Sheet {
    fn new(area: Rect, scale: f32, order: &[HWND], desktop: &[HWND], leaving: &[HWND], name: &str) -> Result<Self> {
        // Clicks go to what is behind it.
        let host = make(CLASS, Some(on_message), WS_EX_LAYERED | WS_EX_TRANSPARENT, area)?;
        let fill = || {
            let mut stage = Stage::new(host, scale)?;
            let whole = counted(area, area, scale);
            let mut still = Vec::new();
            let mut moving = Vec::new();
            for window in desktop {
                let from = bounds(*window);
                let part = Rect { x: area.x - from.x, y: area.y - from.y, ..area };
                still.extend(stage.window(*window, part, Pose { at: whole, seen: 1.0, round: 0.0 }).ok().map(|plate| (plate, true)));
            }
            for window in order.iter().filter(|window| !desktop.contains(window)) {
                if leaving.contains(window) {
                    moving.extend(with_shadow(&mut stage, *window, area, scale, 0.0).into_iter().flatten());
                } else if let Some(plate) = picture(&stage, *window, area, scale, 0.0) {
                    still.push((plate, kit::sight::is_desktop_part(*window)));
                }
            }
            let (drawing, wide) = pill(name);
            let drawing = stage.drawing(&drawing)?;
            let at = Rect::new((whole.w - wide) / 2.0, whole.h - UP, wide, PILL.1);
            let name = stage.plate(&drawing, Rect::new(0.0, 0.0, wide, PILL.1), Pose { at, seen: 0.0, round: 0.0 })?;
            stage.settle();
            Ok(Self { host, area, scale, stage, still, moving, name })
        };
        unsafe { SetLayeredWindowAttributes(host, COLORREF(0), 255, LWA_ALPHA) }.and_then(|()| scale::at(scale, fill)).inspect_err(|_| _ = unsafe { DestroyWindow(host) })
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.still.clear();
        self.moving.clear();
        self.stage.empty();
        let _ = unsafe { DestroyWindow(self.host) };
    }
}

impl Slide {
    /// Lets everything move. Behind the pictures the other desktop is there already.
    pub fn run(mut self, leaving: Vec<HWND>, from: usize, coming: &[HWND]) {
        (self.leaving, self.from) = (leaving, from);
        let mut order: Vec<HWND> = stacked().into_iter().filter(|window| coming.contains(window) && can_be_seen(*window)).collect();
        order.reverse();
        let now = Instant::now();
        let mut long: f32 = 0.0;
        for sheet in &mut self.sheets {
            let (stage, area, grown) = (&mut sheet.stage, sheet.area, sheet.scale);
            let far = (area.w / grown + GAP) * self.side;
            scale::at(grown, || {
                for plate in &mut sheet.moving {
                    let pose = plate.goal();
                    let _ = stage.send(plate, Pose { at: Rect { x: pose.at.x - far, ..pose.at }, ..pose }, PUSH, now);
                }
                for window in &order {
                    for mut plate in with_shadow(stage, *window, area, grown, far).into_iter().flatten() {
                        let pose = plate.goal();
                        let _ = stage.send(&mut plate, Pose { at: Rect { x: pose.at.x - far, ..pose.at }, ..pose }, PUSH, now);
                        sheet.moving.push(plate);
                    }
                }
            });
            sheet.still.iter().filter(|(_, is_desktop)| !is_desktop).for_each(|(plate, _)| _ = stage.raise(plate));
            let _ = stage.raise(&sheet.name);
            long = sheet.moving.iter().map(Plate::long).fold(long, f32::max);
        }
        self.show_name();
        self.wait(ARRIVED, (long * 600.0) as u32 + 15);
        RUNNING.set(Some(self));
    }

    fn show_name(&mut self) {
        self.name(1.0);
    }

    fn name(&mut self, seen: f32) {
        for sheet in &mut self.sheets {
            let pose = Pose { seen, ..sheet.name.goal() };
            let _ = sheet.stage.send(&mut sheet.name, pose, FADE, Instant::now());
            sheet.stage.commit();
        }
    }

    fn wait(&self, what: usize, long: u32) {
        if let Some(sheet) = self.sheets.first() {
            unsafe { SetTimer(Some(sheet.host), what, long, None) };
        }
    }

    fn arrived(&mut self) {
        crate::spaces::put_away(&std::mem::take(&mut self.leaving), self.from);
        self.wait(CLEAR, TIME_TO_HIDE);
    }

    /// Nothing but the name stays in front of the desktop that is there now.
    fn clear(&mut self) {
        for sheet in &mut self.sheets {
            sheet.moving.drain(..).chain(sheet.still.drain(..).map(|(plate, _)| plate)).for_each(|plate| sheet.stage.remove(&plate));
            sheet.stage.commit();
        }
        self.wait(READ, TIME_TO_READ);
    }
}

unsafe extern "system" fn on_message(host: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message != WM_TIMER {
        return DefWindowProcW(host, message, w, l);
    }
    let _ = KillTimer(Some(host), w.0);
    let is_over = RUNNING.with(|running| {
        let Ok(mut running) = running.try_borrow_mut() else { return false };
        let Some(slide) = running.as_mut() else { return false };
        match w.0 {
            ARRIVED => slide.arrived(),
            CLEAR => slide.clear(),
            READ => {
                slide.name(0.0);
                slide.wait(GONE, 260);
            }
            _ => return true,
        }
        false
    });
    if is_over {
        drop(RUNNING.take());
        kit::window::trim_memory();
    }
    LRESULT(0)
}

fn pill(name: &str) -> (Canvas, f32) {
    let mut text = Text::new();
    let wide = (text.width(name, WORDS) + 44.0).ceil().max(PILL.0);
    let mut canvas = Canvas::new(wide as i32, PILL.1 as i32);
    canvas.clear(rgba(0, 0));
    canvas.fill(Rect::new(0.0, 0.0, wide, PILL.1), PILL.1 / 2.0, theme::panel().fade(0.94));
    text.draw(&mut canvas, name, WORDS, (wide / 2.0, PILL.1 / 2.0 - 0.5), Align::Centre, theme::ink());
    (canvas, wide)
}
