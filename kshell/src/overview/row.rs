//! The desktops along the top of the overview, each a small picture of where its windows are, and a place for one more.

use super::stage::{Plate, Pose, Stage};
use super::swing::Feel;
use super::{bounds, counted, normal_place, CROSS};
use crate::running;
use crate::spaces::{self, Spaces};
use kit::{rgba, theme, Align, Canvas, Rect, Style, Text};
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::IsIconic;

/// How much of the screen the row takes from the windows.
pub const TALL: f32 = 142.0;
const TOP: f32 = 14.0;
const GAP: f32 = 12.0;
const WIDEST: f32 = 164.0;
const MORE: f32 = 58.0;
const NAME: f32 = 24.0;
const ROUND: f32 = 12.0;
const WORDS: Style = Style::ui(12.0, 600);
/// Room in the drawing around every card, for its frame.
const AROUND: f32 = 4.0;
const POINT_OUT: Feel = Feel(0.24, 0.80);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spot {
    Space(usize),
    Close(usize),
    More,
}

pub struct Row {
    cards: Vec<(Spot, Rect, Plate)>,
    cross: Plate,
    over: Option<Spot>,
}

/// Where the cards are: one for every desktop, and a last one for one more if there may be.
fn places(count: usize, whole: Rect) -> Vec<(Spot, Rect)> {
    let more = count < spaces::MOST;
    let room = whole.w - GAP * 2.0 - if more { MORE + GAP } else { 0.0 };
    let wide = ((room + GAP) / count as f32 - GAP).min(WIDEST).floor();
    let tall = (WIDEST * whole.h / whole.w).clamp(60.0, TALL - TOP - NAME - 14.0).floor() + NAME;
    let all = (wide + GAP) * count as f32 - GAP + if more { MORE + GAP } else { 0.0 };
    let left = whole.x + ((whole.w - all) / 2.0).floor();
    let card = |i: usize| (Spot::Space(i), Rect::new(left + (wide + GAP) * i as f32, whole.y + TOP, wide, tall));
    let last = Rect::new(left + (wide + GAP) * count as f32, whole.y + TOP, MORE, tall);
    (0..count).map(card).chain(more.then_some((Spot::More, last))).collect()
}

/// What to draw of the desktops on one screen: every window with its place there and its icon.
fn windows(monitor: HMONITOR, area: Rect, scale: f32) -> Vec<(usize, Rect, running::Task)> {
    let now = spaces::all().now;
    let shown = running::list().into_iter().rev().filter(running::Task::is_open).map(|task| (now, task));
    let hidden = spaces::hidden().into_iter().rev().filter_map(|(window, home)| Some((home, running::about(window)?)));
    let is_here = |window: HWND| unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) } == monitor;
    shown.chain(hidden).filter(|(_, task)| is_here(task.window)).map(|(home, task)| {
        let place = if unsafe { IsIconic(task.window) }.as_bool() { normal_place(task.window) } else { bounds(task.window) };
        (home, counted(place, area, scale), task)
    }).collect()
}

impl Row {
    pub fn new(stage: &mut Stage, monitor: HMONITOR, area: Rect, scale: f32, cross: &windows::core::IUnknown) -> Result<Self> {
        let whole = counted(area, area, scale);
        let places = places(spaces::all().count, whole);
        let drawing = stage.drawing(&draw(&places, whole, &windows(monitor, area, scale), spaces::all()))?;
        let mut cards = Vec::with_capacity(places.len());
        for (spot, place) in places {
            let at = place.inset(-AROUND);
            let part = Rect { y: at.y - whole.y, ..at };
            cards.push((spot, place, stage.plate(&drawing, part, Pose { at: Rect { y: at.y - TALL * 0.4, ..at }, seen: 0.0, round: 0.0 })?));
        }
        let small = Rect::new(0.0, 0.0, CROSS, CROSS);
        let cross = stage.plate(cross, small, Pose { at: small, seen: 0.0, round: 0.0 })?;
        Ok(Self { cards, cross, over: None })
    }

    pub fn at(&self, (x, y): (f32, f32)) -> Option<Spot> {
        let on_cross = matches!(self.over, Some(Spot::Space(_) | Spot::Close(_))) && self.cross.goal().seen > 0.0 && self.cross.goal().at.has(x, y);
        let card = self.cards.iter().find(|(_, place, _)| place.has(x, y)).map(|(spot, ..)| *spot);
        match (on_cross, self.over) {
            (true, Some(Spot::Space(space) | Spot::Close(space))) => Some(Spot::Close(space)),
            _ => card,
        }
    }

    /// Lets the row come down, or go again.
    pub fn show(&mut self, stage: &Stage, on: bool, feel: Feel, now: Instant) {
        for (_, place, plate) in &mut self.cards {
            let at = place.inset(-AROUND);
            let at = if on { at } else { Rect { y: at.y - TALL * 0.4, ..at } };
            let _ = stage.send(plate, Pose { at, seen: on as u8 as f32, round: 0.0 }, feel, now);
        }
        if !on {
            let pose = Pose { seen: 0.0, ..self.cross.goal() };
            let _ = stage.send(&mut self.cross, pose, feel, now);
        }
    }

    /// The card under the mouse grows a little. While a window is on its way there, nothing offers to close it.
    pub fn hover(&mut self, stage: &Stage, over: Option<Spot>, carrying: bool) {
        if self.over == over {
            return;
        }
        self.over = over;
        let now = Instant::now();
        let under = |spot: &Spot| matches!((over, spot), (Some(Spot::Space(a) | Spot::Close(a)), Spot::Space(b)) if a == *b) || over == Some(*spot);
        let can_close = !carrying && self.cards.iter().filter(|(spot, ..)| matches!(spot, Spot::Space(_))).count() > 1;
        let mut corner = None;
        for (spot, place, plate) in &mut self.cards {
            let grown = if under(spot) { if carrying { 7.0 } else { 3.0 } } else { 0.0 };
            let _ = stage.send(plate, Pose { at: place.inset(-AROUND - grown), seen: 1.0, round: 0.0 }, POINT_OUT, now);
            if under(spot) && can_close && matches!(spot, Spot::Space(_)) {
                corner = Some(Rect::around(place.right() + 1.0, place.y - 1.0, CROSS * 0.8, CROSS * 0.8));
            }
        }
        let pose = match corner {
            Some(at) => Pose { at, seen: 1.0, round: 0.0 },
            None => Pose { seen: 0.0, ..self.cross.goal() },
        };
        if self.cross.goal().seen == 0.0 {
            let _ = self.cross.jump(Pose { seen: 0.0, ..pose });
        }
        let _ = stage.send(&mut self.cross, pose, POINT_OUT, now);
    }

    pub fn remove(&self, stage: &Stage) {
        self.cards.iter().map(|(.., plate)| plate).chain([&self.cross]).for_each(|plate| stage.remove(plate));
    }
}

fn draw(places: &[(Spot, Rect)], whole: Rect, windows: &[(usize, Rect, running::Task)], spaces: Spaces) -> Canvas {
    const ICON: f32 = 20.0;
    let mut text = Text::new();
    let mut canvas = Canvas::new(whole.w as i32, TALL as i32);
    canvas.clear(rgba(0, 0));
    for (spot, place) in places {
        let place = Rect { y: place.y - whole.y, ..*place };
        canvas.fill(place, ROUND, theme::panel().fade(0.86));
        let Spot::Space(space) = *spot else {
            text.draw(&mut canvas, "\u{E710}", Style::icon(16.0), place.centre(), Align::Centre, theme::ink());
            continue;
        };
        let screen = Rect { x: place.x + 6.0, y: place.y + 6.0, w: place.w - 12.0, h: place.h - NAME - 6.0 };
        canvas.fill(screen, ROUND - 5.0, theme::shade(16));
        canvas.clipped(screen, |canvas| {
            for (_, at, task) in windows.iter().filter(|(home, ..)| *home == space) {
                let small = |r: Rect| {
                    let (x, y) = (screen.w / whole.w, screen.h / whole.h);
                    Rect::new(screen.x + r.x * x, screen.y + r.y * y, (r.w * x).max(12.0), (r.h * y).max(9.0))
                };
                let at = small(*at);
                canvas.fill(at, 3.0, theme::card());
                canvas.stroke(at, 3.0, 1.0, theme::shade(46));
                if let Some(icon) = task.icon() {
                    let side = ICON.min(at.h - 4.0).min(at.w - 4.0);
                    canvas.sprite(&icon, Rect::around(at.centre().0, at.centre().1, side, side), 1.0);
                }
            }
        });
        let name = text.fit(&spaces::name(space), WORDS, place.w - 12.0);
        let ink = if space == spaces.now { theme::ink() } else { theme::muted() };
        text.draw(&mut canvas, &name, WORDS, (place.centre().0, place.bottom() - NAME / 2.0 - 0.5), Align::Centre, ink);
        if space == spaces.now {
            canvas.stroke(place.inset(-2.5), ROUND + 2.5, 2.5, theme::accent());
        }
    }
    canvas
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_has_its_place() {
        for whole in [Rect::new(0.0, 0.0, 1024.0, 732.0), Rect::new(0.0, 0.0, 2560.0, 1404.0), Rect::new(0.0, 0.0, 1080.0, 1884.0)] {
            for count in 1..=spaces::MOST {
                let places = places(count, whole);
                assert_eq!(places.len(), count + (count < spaces::MOST) as usize);
                assert_eq!(places.iter().filter(|(spot, _)| matches!(spot, Spot::Space(_))).count(), count);
                for (i, (_, place)) in places.iter().enumerate() {
                    assert!(place.x >= whole.x + 4.0 && place.right() <= whole.right() - 4.0 && place.bottom() + AROUND + 7.0 <= TALL, "{i} of {count} in {whole:?}: {place:?}");
                    assert!(place.w >= 50.0 && (i == 0 || place.x >= places[i - 1].1.right() + GAP - 0.1), "{i} of {count} in {whole:?}: {place:?}");
                }
            }
        }
    }
}
