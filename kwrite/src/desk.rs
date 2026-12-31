//! Where the paper lies in its window: how large it is shown, how far down one is, and the bar that says so.

use crate::model::{Sheet, INCH};
use crate::page::Page;
use kit::motion::Scroll;
use kit::{theme, Canvas, Rect};

/// Beside the paper there is always room for the bar that says where one is.
pub const LANE: f32 = 16.0;
pub const ZOOMS: [f32; 8] = [0.5, 0.75, 0.9, 1.0, 1.25, 1.5, 2.0, 3.0];
/// Letters that lean out, and the caret at the end of a full row.
const LEAN: f32 = 4.0;
const PER_TWIP: f32 = 96.0 / INCH as f32;

#[derive(Default)]
pub struct Desk {
    pub area: Rect,
    pub paper: Rect,
    /// How much larger the letters are than on paper.
    pub zoom: f32,
    scroll: Scroll,
    /// How far down the text is, as it was put there last, and everything that was put there.
    set: i32,
    laid: Option<([i32; 4], [i32; 4])>,
    grabbed: Option<f32>,
    tall: i32,
}

fn row(sheet: &Sheet) -> f32 {
    (sheet.w - sheet.left - sheet.right).max(INCH) as f32 * PER_TWIP
}

/// The next of the usual sizes, or the one before.
pub fn next_zoom(now: f32, is_larger: bool) -> f32 {
    let next = if is_larger { ZOOMS.iter().find(|zoom| **zoom > now + 0.01) } else { ZOOMS.iter().rev().find(|zoom| **zoom < now - 0.01) };
    next.copied().unwrap_or(now)
}

impl Desk {
    /// Begins at the top, for another text or another paper.
    pub fn renew(&mut self) {
        (self.scroll, self.laid, self.set) = (Scroll::default(), None, 0);
    }

    /// The paper is laid anew, and one stays where one is.
    pub fn again(&mut self) {
        self.laid = None;
    }

    /// How wide the paper is and how large its letters are, so that a whole row can always be seen.
    pub fn measure(&mut self, area: Rect, sheet: &Sheet, wanted: f32) {
        const LEAST: f32 = 20.0;
        self.area = area;
        self.zoom = wanted.min((area.w - LEAST * 2.0) / row(sheet)).max(0.1);
        let wide = (sheet.w as f32 * PER_TWIP * self.zoom).min(area.w);
        self.paper = Rect::new((area.x + (area.w - wide) / 2.0).round(), area.y, wide.round(), area.h);
    }

    /// The empty paper above the text, and below it.
    fn above(&self) -> f32 {
        36.0 * self.zoom
    }

    fn whole(&self, scale: f32) -> f32 {
        self.tall as f32 / scale + self.above() * 2.0
    }

    fn most(&self, scale: f32) -> f32 {
        (self.whole(scale) - self.area.h).max(0.0)
    }

    pub fn wheel(&mut self, turns: f32, scale: f32) {
        self.scroll.wheel(-turns * 96.0, self.most(scale));
    }

    /// Goes where the editor went by itself.
    pub fn follow(&mut self, page: Page, scale: f32) {
        let at = page.scrolled();
        if at == self.set {
            return;
        }
        self.set = at;
        self.scroll.go(self.above() + at as f32 / scale);
        self.scroll.arrive();
    }

    /// Goes to a letter by how far down it is, in real pixels, and leaves a little room above.
    pub fn go_to(&mut self, down: i32, scale: f32) {
        self.scroll.go((self.above() + down as f32 / scale - 12.0).clamp(0.0, self.most(scale)));
        self.scroll.arrive();
    }

    /// Moves by so much, or to an end.
    pub fn move_by(&mut self, by: f32, scale: f32) {
        self.scroll.wheel(by, self.most(scale));
    }

    /// How far down one is, for when one comes back.
    pub fn down(&self) -> f32 {
        self.scroll.x()
    }

    pub fn come_back(&mut self, to: f32) {
        self.scroll.go(to);
        self.scroll.arrive();
    }

    fn bar(&self) -> Option<Rect> {
        let Rect { y, h, .. } = self.area;
        let whole = self.whole(kit::scale::now());
        let most = whole - h;
        if most <= 0.5 || h <= 0.0 {
            return None;
        }
        let long = (h * h / whole).max(34.0);
        let far = (self.scroll.x() / most).clamp(0.0, 1.0);
        Some(Rect::new(self.area.right() + LANE - 10.0, y + 4.0 + (h - 8.0 - long) * far, 5.0, long))
    }

    pub fn grab(&mut self, x: f32, y: f32) {
        let bar = self.bar().unwrap_or_default();
        self.grabbed = Some(if bar.has(x, y) { y - bar.y } else { bar.h / 2.0 });
        self.drag(y);
    }

    pub fn is_held(&self) -> bool {
        self.grabbed.is_some()
    }

    pub fn drag(&mut self, y: f32) {
        let (Some(grip), Some(bar)) = (self.grabbed, self.bar()) else { return };
        let part = (y - grip - self.area.y - 4.0) / (self.area.h - 8.0 - bar.h).max(1.0);
        self.scroll.go(part.clamp(0.0, 1.0) * self.most(kit::scale::now()));
        self.scroll.arrive();
    }

    /// Returns whether the bar was held.
    pub fn let_go(&mut self) -> bool {
        self.grabbed.take().is_some()
    }

    pub fn step(&mut self, dt: f32, page: Option<Page>, scale: f32) -> bool {
        self.tall = page.map_or(0, Page::tall);
        let most = self.most(scale);
        self.scroll.step(dt, most)
    }

    /// Draws the empty paper and the bar. Returns where the bar can be taken, if there is one.
    pub fn draw(&self, c: &mut Canvas, is_over: bool) -> Option<Rect> {
        c.shadow(Rect::new(self.paper.x, self.area.y + 6.0, self.paper.w, self.area.h), 2.0, 10.0, theme::shadow(40));
        c.fill(self.paper, 0.0, theme::WHITE);
        let bar = self.bar()?;
        c.fill(bar, 2.5, theme::shade(if self.is_held() || is_over { 90 } else { 45 }));
        Some(Rect::new(self.area.right(), self.area.y, LANE, self.area.h))
    }

    /// Puts the paper and the text on it where they belong by now.
    pub fn lay(&mut self, page: Page, sheet: &Sheet, scale: f32) {
        let real = |long: f32| (long * scale).round() as i32;
        let paper = [real(self.paper.x), real(self.paper.y), real(self.paper.w), real(self.paper.h)];
        let row = row(sheet) * self.zoom;
        let Sheet { left, right, .. } = *sheet;
        // What the paper lacks in width is taken from both sides alike.
        let border = (self.paper.w - row) * if left + right > 0 { left as f32 / (left + right) as f32 } else { 0.5 };
        let (y, above, tall) = (self.scroll.x(), self.above(), page.tall() as f32 / scale);
        let top = (above - y).max(0.0);
        let is_long = tall + above * 2.0 > self.area.h;
        let end = if is_long { (above + tall - y).min(self.area.h) } else { self.area.h };
        let text = [real(border - LEAN), real(top), real(row + LEAN * 2.0), real((end - top).max(20.0))];
        if self.laid.is_none_or(|(_, before)| before[2] != text[2]) {
            page.zoom(self.zoom * scale / page.own_scale());
        }
        if self.laid != Some((paper, text)) {
            page.place(paper, text);
            self.laid = Some((paper, text));
        }
        let at = real((y - above).max(0.0));
        if at != self.set {
            page.scroll(at);
            self.set = page.scrolled();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_row_can_always_be_seen() {
        let (mut desk, sheet) = (Desk::default(), Sheet::default());
        desk.measure(Rect::new(0.0, 100.0, 2000.0, 600.0), &sheet, 2.0);
        assert_eq!((desk.zoom, desk.paper.w.round()), (2.0, 1587.0));
        desk.measure(Rect::new(0.0, 100.0, 640.0, 600.0), &sheet, 2.0);
        assert!(desk.zoom < 1.0 && desk.paper.w == 640.0);
    }

    #[test]
    fn zooming_goes_from_step_to_step() {
        assert_eq!([next_zoom(1.0, true), next_zoom(1.0, false), next_zoom(3.0, true), next_zoom(0.5, false), next_zoom(1.1, true)], [1.25, 0.9, 3.0, 0.5, 1.25]);
    }
}
