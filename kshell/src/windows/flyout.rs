//! The cards that only Windows has: what every screen shows, and ways to put windows side by side.

use super::*;
use crate::running::{self, Task};
use crate::snap;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};

/// The size of one layout, the room between two, and the line above them.
const LAYOUT: (f32, f32) = (116.0, 72.0);
const LAYOUT_GAP: f32 = 14.0;
const HEAD: f32 = 50.0;
pub const LAYOUTS: (f32, f32) = (LAYOUT.0 * 3.0 + LAYOUT_GAP * 2.0 + PAD * 2.0, HEAD + LAYOUT.1 * 2.0 + LAYOUT_GAP + PAD);

/// The windows that still have no place, the next one first, and the layout that is being filled with them.
#[derive(Default)]
pub struct Own {
    windows: Vec<Task>,
    filling: Option<(usize, Vec<usize>)>,
    first: Option<HWND>,
    is_tall: bool,
}

impl Own {
    pub fn new() -> Self {
        let windows: Vec<Task> = running::list().into_iter().filter(|task| snap::is_flexible(task.window)).collect();
        let is_tall = windows.first().is_some_and(|task| snap::is_tall(task.window));
        Self { windows, is_tall, ..Self::default() }
    }
}

/// Turns the PC off, or whatever this row of `POWER` stands for.
pub fn leave(row: usize) {
    spawn(&["--open", apps::POWER[row].1, "open"]);
}

pub fn first_day_of_week() -> u32 {
    let mut value = [0u16; 4];
    unsafe { GetLocaleInfoEx(None, LOCALE_IFIRSTDAYOFWEEK, Some(&mut value)) };
    // Windows counts from Monday, the calendar from Sunday.
    (value[0].saturating_sub(b'0' as u16) as u32 + 1) % 7
}

impl Flyout {
    pub fn screens(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        for (i, (name, _, glyph)) in screens::WAYS.iter().enumerate() {
            self.row(c, text, card, i, (glyph, name), (self.confirming == Some(i)).then(theme::accent), Hot::Screens(i), seen);
        }
    }

    /// Gives the next window that part of the screen. Those after it can have the other parts.
    /// True once there is nothing left to put anywhere.
    pub fn put(&mut self, layout: usize, part: usize) -> bool {
        if self.own.windows.is_empty() {
            return true;
        }
        let window = self.own.windows.remove(0).window;
        snap::lay_into(window, self.share(layout, part));
        self.own.first.get_or_insert(window);
        let used = &mut self.own.filling.get_or_insert((layout, Vec::new())).1;
        used.push(part);
        let is_full = used.len() == snap::LAYOUTS[layout].len() || self.own.windows.is_empty();
        self.over = None;
        if let Some(first) = self.own.first.filter(|_| is_full) {
            kit::window::switch_to(first);
        }
        is_full
    }

    fn share(&self, layout: usize, part: usize) -> [f32; 4] {
        let share = snap::LAYOUTS[layout][part];
        if self.own.is_tall { snap::on_its_side(share) } else { share }
    }

    pub fn layouts(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        let Some(task) = self.own.windows.first().cloned() else {
            text.draw(c, "No window that could be moved", Style::ui(12.5, 500), card.centre(), Align::Centre, theme::muted().fade(seen));
            return;
        };
        let (left, y) = (card.x + PAD, card.y + HEAD / 2.0);
        if let Some(icon) = task.icon() {
            c.sprite(&icon, Rect::around(left + 11.0, y, 22.0, 22.0), seen);
        }
        let asks = if self.own.filling.is_some() { "Where should this one go?" } else { "" };
        let wide = if asks.is_empty() { 0.0 } else { text.draw(c, asks, Style::ui(12.0, 450), (card.right() - PAD, y - 0.5), Align::Right, theme::muted().fade(seen)) + 12.0 };
        text.draw_fit(c, &task.title, Style::ui(13.0, 600), (left + 32.0, y - 0.5), card.w - PAD * 2.0 - 32.0 - wide, theme::ink().fade(seen));
        let area = Rect { y: card.y + HEAD, h: card.h - HEAD - PAD, x: left, w: card.w - PAD * 2.0 };
        match self.own.filling.clone() {
            Some((layout, used)) => {
                let wide = area.h * LAYOUT.0 / LAYOUT.1;
                self.layout(c, layout, &used, Rect { x: area.centre().0 - wide / 2.0, w: wide, ..area }, seen);
            }
            None => (0..snap::LAYOUTS.len()).for_each(|i| {
                let at = ((i % 3) as f32 * (LAYOUT.0 + LAYOUT_GAP), (i / 3) as f32 * (LAYOUT.1 + LAYOUT_GAP));
                self.layout(c, i, &[], Rect::new(area.x + at.0, area.y + at.1, LAYOUT.0, LAYOUT.1), seen);
            }),
        }
    }

    fn layout(&mut self, c: &mut Canvas, layout: usize, used: &[usize], area: Rect, seen: f32) {
        for part in 0..snap::LAYOUTS[layout].len() {
            let [x, y, w, h] = self.share(layout, part);
            let tile = Rect::new(area.x + area.w * x, area.y + area.h * y, area.w * w, area.h * h).inset(1.5);
            let hot = Hot::Part(layout, part);
            let color = match () {
                _ if used.contains(&part) => theme::accent().fade(0.35),
                _ if self.over == Some(hot) => theme::accent(),
                _ => theme::shade(26),
            };
            c.fill(tile, 5.0, color.fade(seen));
            if !used.contains(&part) {
                self.hot.push((tile, hot));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test --release -p kshell cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn flyout_cost() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for kind in KINDS.iter().copied() {
            let mut flyout = Flyout { hub: Some(crate::bar::sample()), ..Default::default() };
            let begin = std::time::Instant::now();
            flyout.prepare(kind);
            let ready = begin.elapsed();
            let (w, h) = flyout.size();
            let mut canvas = Canvas::new((w + MARGIN * 2.0) as i32, (h + MARGIN * 2.0) as i32);
            flyout.draw(&mut canvas);
            let first = begin.elapsed();
            flyout.open.jump(1.0);
            let begin = std::time::Instant::now();
            (0..100).for_each(|_| flyout.draw(&mut canvas));
            println!("{kind:?}: ready after {ready:.1?}, first frame after {first:.1?}, then {:.1?} a frame", begin.elapsed() / 100);
        }
    }
}
