//! The small sign that shows how loud it is while the volume keys are pressed.

use crate::bar::{volume_glyph, Shared};
use kit::window::{pointer, screen_at, trim_memory};
use kit::{rgb, rgba, theme, Align, Canvas, Event, Rect, Spring, Style, Text, View, Win};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::*;

const SHOW: u32 = WM_APP + 21;
const ATTACH: u32 = WM_APP + 22;
const LEAVE: usize = 1;
const STAYS: u32 = 1300;
const SHADE: f32 = 26.0;
const PILL: (f32, f32) = (236.0, 42.0);

static WINDOW: AtomicIsize = AtomicIsize::new(0);

#[derive(Default)]
struct Level {
    hub: Option<Shared>,
    text: Option<Text>,
    seen: Spring,
    full: Spring,
}

/// Has the sign ready. Windows must have been told to keep its own away.
pub fn create(hub: &Shared) -> Result<()> {
    let style = WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    let win = Win::overlay("kshell level", style, Box::new(Level::default()))?;
    win.post(ATTACH, Box::into_raw(Box::new(hub.clone())) as usize, 0);
    WINDOW.store(win.hwnd.0 as isize, Relaxed);
    Ok(())
}

fn window() -> Win {
    Win { hwnd: HWND(WINDOW.load(Relaxed) as *mut _) }
}

pub fn show() {
    window().post(SHOW, 0, 0);
}

/// The volume is another one now.
pub fn follow() {
    window().redraw();
}

impl Level {
    fn volume(&self) -> Option<(f32, &'static str)> {
        let hub = self.hub.as_ref()?.try_borrow().ok()?;
        Some((if hub.status.muted { 0.0 } else { hub.status.volume }, volume_glyph(&hub.status)))
    }

    fn draw(&mut self, c: &mut Canvas, glyph: &str) {
        c.clear(rgba(0, 0));
        let seen = self.seen.x.clamp(0.0, 1.0);
        let zoom = 0.9 + 0.1 * self.seen.x;
        let pill = Rect::around(SHADE + PILL.0 / 2.0, 10.0 + PILL.1 / 2.0 - 12.0 * (1.0 - self.seen.x), PILL.0 * zoom, PILL.1 * zoom);
        let round = pill.h / 2.0;
        c.shadow(Rect { y: pill.y + 5.0, ..pill }, round, 14.0, rgba(0x000000, 60).fade(seen));
        c.fill(pill, round, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(pill, round, 1.0, theme::shade(22).fade(seen));
        let text = self.text.get_or_insert_with(Text::new);
        let y = pill.centre().1;
        text.draw(c, glyph, Style::icon(16.0), (pill.x + 24.0, y), Align::Centre, theme::ink().fade(seen));
        let track = Rect::new(pill.x + 44.0, y - 2.5, pill.w - 96.0, 5.0);
        c.fill(track, 2.5, theme::shade(26).fade(seen));
        let full = track.w * self.full.x.clamp(0.0, 1.0);
        if full > 0.5 {
            c.fill(Rect { w: full.max(5.0), ..track }, 2.5, theme::accent().fade(seen));
        }
        let number = format!("{}", (self.full.to * 100.0).round());
        text.draw(c, &number, Style::ui(12.5, 600), (pill.right() - 18.0, y - 0.5), Align::Right, theme::ink().fade(seen));
    }
}

impl View for Level {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(ATTACH, hub, _) => self.hub = Some(*unsafe { Box::from_raw(hub as *mut Shared) }),
            Event::User(SHOW, ..) => {
                // A game that has the screen to itself would stumble over it.
                if unsafe { SHQueryUserNotificationState() } == Ok(QUNS_RUNNING_D3D_FULL_SCREEN) {
                    return;
                }
                self.seen.to = 1.0;
                win.timer(LEAVE, STAYS, 50);
                if !win.visible() {
                    self.full.jump(self.volume().map_or(0.0, |(level, _)| level));
                    let ((area, scale), wide) = (screen_at(pointer(), true), PILL.0 + SHADE * 2.0);
                    win.lay(Rect::new(area.x + (area.w - wide) / 2.0, area.y, wide, PILL.1 + SHADE + 14.0), scale);
                    win.post(crate::REVEAL, 0, 0);
                }
                win.redraw();
            }
            Event::User(crate::REVEAL, ..) => win.show(SW_SHOWNA),
            Event::Timer(LEAVE) => {
                win.stop_timer(LEAVE);
                self.seen.to = 0.0;
                win.redraw();
            }
            Event::Shown(false) => {
                self.text = None;
                trim_memory();
            }
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let Some((level, glyph)) = self.volume() else { return true };
        self.full.to = level;
        let moving = self.seen.step(dt, 0.26, 0.8) | self.full.step(dt, 0.16, 1.0);
        self.draw(canvas, glyph);
        if self.seen.to == 0.0 && self.seen.x < 0.02 {
            win.hide();
            return false;
        }
        moving
    }
}

/// `--shot-level`
pub fn shot(path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut level = Level { hub: Some(crate::bar::sample()), seen: Spring::at(1.0), ..Default::default() };
    let (full, glyph) = level.volume().unwrap_or_default();
    level.full.jump(full);
    let mut canvas = Canvas::new((PILL.0 + SHADE * 2.0) as i32, (PILL.1 + SHADE + 14.0) as i32);
    level.draw(&mut canvas, glyph);
    canvas.save(path)
}
