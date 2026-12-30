//! Curves of what depends on x, on a sheet that can be moved and zoomed.

use crate::math::{self, Angle, Known};
use crate::number::Number;
use kit::{rgb, theme, Align, Canvas, Color, Rect, Style, Text};

const SMALL: Style = Style::ui(10.5, 400);
const MOST: usize = 4;
const LINE: f32 = 2.0;

pub struct Graph {
    /// What lies in the middle of the sheet.
    middle: (f64, f64),
    /// How much one point of the screen is.
    step: f64,
    sheet: Rect,
}

impl Default for Graph {
    fn default() -> Self {
        Self { middle: (0.0, 0.0), step: 0.03, sheet: Rect::default() }
    }
}

fn colours() -> [Color; MOST] {
    [theme::accent(), theme::pick(rgb(0x2F6FED), rgb(0x6EA8FF)), theme::pick(rgb(0x1F9D61), rgb(0x57D796)), theme::pick(rgb(0xB23BC4), rgb(0xE08BF0))]
}

impl Graph {
    pub fn drag(&mut self, x: f32, y: f32) {
        self.middle.0 -= x as f64 * self.step;
        self.middle.1 += y as f64 * self.step;
    }

    /// What is under the pointer stays there.
    pub fn zoom(&mut self, at: (f32, f32), by: f32) {
        let before = self.value(at);
        self.step = (self.step * 0.85f64.powf(by as f64)).clamp(1e-9, 1e9);
        let after = self.value(at);
        self.middle = (self.middle.0 + before.0 - after.0, self.middle.1 + before.1 - after.1);
    }

    fn value(&self, (x, y): (f32, f32)) -> (f64, f64) {
        let (cx, cy) = self.sheet.centre();
        (self.middle.0 + (x - cx) as f64 * self.step, self.middle.1 - (y - cy) as f64 * self.step)
    }

    fn place(&self, x: f64, y: f64) -> (f32, f32) {
        let (cx, cy) = self.sheet.centre();
        (cx + ((x - self.middle.0) / self.step) as f32, cy - ((y - self.middle.1) / self.step) as f32)
    }

    pub fn draw(&mut self, c: &mut Canvas, text: &mut Text, sheet: Rect, line: &str, answer: Number, pointer: Option<(f32, f32)>) {
        self.sheet = sheet;
        self.draw_grid(c, text);
        let at = |line: &str, x: f64| math::work_out(line, Known { angle: Angle::Radians, answer, x: Some(x) });
        let (mut problem, mut notes) = (None, Vec::new());
        for (line, color) in line.split(';').filter(|line| !line.trim().is_empty()).zip(colours()) {
            // Where a curve has no value depends on x, but whether it can be read does not.
            if let Err(trouble @ (math::Trouble::Unclear | math::Trouble::Unfinished)) = at(line, 0.123) {
                problem = Some(trouble);
                continue;
            }
            self.draw_curve(c, &|x| at(line, x).map_or(f64::NAN, |value| value.near), color);
            if let Some(value) = pointer.and_then(|pointer| at(line, self.value(pointer).0).ok()) {
                notes.push((value.near, color));
            }
        }
        if let Some((x, _)) = pointer.filter(|_| !notes.is_empty()) {
            self.draw_notes(c, text, x, &notes);
        }
        if let Some(trouble) = problem {
            text.draw(c, trouble.words(), Style::ui(12.5, 400), (sheet.x + 14.0, sheet.bottom() - 18.0), Align::Left, theme::muted());
        }
    }

    fn draw_grid(&self, c: &mut Canvas, text: &mut Text) {
        let sheet = self.sheet;
        let gap = round_step(self.step * 70.0);
        let (left, top) = self.value((sheet.x, sheet.y));
        let (right, low) = self.value((sheet.right(), sheet.bottom()));
        let (zero_x, zero_y) = self.place(0.0, 0.0);
        let label = |value: f64| Number::from((value / gap).round() * gap).text();
        let marks = |from: f64, to: f64| ((from / gap).ceil() as i64..=(to / gap).floor() as i64).map(move |i| i as f64 * gap);
        c.clipped(sheet, |c| {
            for x in marks(left, right) {
                let at = self.place(x, 0.0).0;
                c.fill(Rect::new(at, sheet.y, 1.0, sheet.h), 0.0, if x == 0.0 { theme::muted() } else { theme::line() });
                if x != 0.0 && sheet.inset(16.0).has(at, sheet.centre().1) {
                    text.draw(c, &label(x), SMALL, (at, (zero_y + 10.0).clamp(sheet.y + 10.0, sheet.bottom() - 10.0)), Align::Centre, theme::muted());
                }
            }
            for y in marks(low, top) {
                let at = self.place(0.0, y).1;
                c.fill(Rect::new(sheet.x, at, sheet.w, 1.0), 0.0, if y == 0.0 { theme::muted() } else { theme::line() });
                if y != 0.0 && sheet.inset(10.0).has(sheet.centre().0, at) {
                    text.draw(c, &label(y), SMALL, ((zero_x + 6.0).clamp(sheet.x + 6.0, sheet.right() - 40.0), at), Align::Left, theme::muted());
                }
            }
        });
    }

    /// Every column of pixels is covered as far as the line is near it, whether it is flat or steep.
    fn draw_curve(&self, c: &mut Canvas, at: &dyn Fn(f64) -> f64, color: Color) {
        let scale = c.scale;
        let real = c.grow(self.sheet);
        let (w, h) = (real.w as usize, real.h as usize);
        if w == 0 || h == 0 {
            return;
        }
        let heights: Vec<f32> = (0..=2 * w).map(|i| {
            let y = at(self.value((self.sheet.x + i as f32 / 2.0 / scale, 0.0)).0);
            (self.place(0.0, y).1 - self.sheet.y) * scale
        }).collect();
        let (mut mask, half, tall) = (vec![0u8; w * h], LINE * scale / 2.0, h as f32);
        for x in 0..w {
            let (before, top, after) = (heights[2 * x], heights[2 * x + 1], heights[2 * x + 2]);
            // A jump from the bottom to the top is a gap, not a line.
            let jumps = (before < 0.0) != (after < 0.0) && (before > tall) != (after > tall);
            if !(before.is_finite() && top.is_finite() && after.is_finite()) || jumps {
                continue;
            }
            let slope = after - before;
            let flatten = 1.0 / (1.0 + slope * slope).sqrt();
            let reach = (half + 1.0) / flatten;
            let (first, last) = ((top - reach).max(0.0) as usize, (top + reach).clamp(0.0, tall) as usize);
            for y in first..last.min(h) {
                let cover = 0.5 - ((y as f32 + 0.5 - top).abs() * flatten - half);
                mask[y * w + x] = (cover.clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
        c.mask(&mask, w as i32, real.x as i32, real.y as i32, color);
    }

    fn draw_notes(&self, c: &mut Canvas, text: &mut Text, x: f32, notes: &[(f64, Color)]) {
        let sheet = self.sheet;
        c.clipped(sheet, |c| {
            c.fill(Rect::new(x, sheet.y, 1.0, sheet.h), 0.0, theme::faint());
            for (value, color) in notes {
                let y = self.place(0.0, *value).1;
                c.fill(Rect::around(x + 0.5, y, 9.0, 9.0), 4.5, *color);
            }
        });
        let round = |value: f64| Number::from(format!("{value:.5e}").parse().unwrap_or(value)).text();
        let lines: Vec<(String, Color)> = [(format!("x = {}", round(self.value((x, 0.0)).0)), theme::ink())].into_iter().chain(notes.iter().map(|(value, color)| (round(*value), *color))).collect();
        let style = Style::ui(12.0, 500);
        let wide = lines.iter().map(|(line, _)| text.width(line, style)).fold(0.0, f32::max) + 24.0;
        let card = Rect::new(if x + wide + 20.0 > sheet.right() { x - wide - 12.0 } else { x + 12.0 }, sheet.y + 12.0, wide, lines.len() as f32 * 18.0 + 12.0);
        c.shadow(card, 9.0, 12.0, theme::shadow(40));
        c.fill(card, 9.0, theme::raised());
        for (i, (line, color)) in lines.iter().enumerate() {
            text.draw(c, line, style, (card.x + 12.0, card.y + 15.0 + i as f32 * 18.0), Align::Left, *color);
        }
    }
}

/// 1, 2 or 5 with zeros, at least as large as `least`.
fn round_step(least: f64) -> f64 {
    let power = 10f64.powf(least.log10().floor());
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|part| part * power).find(|step| *step >= least).unwrap_or(10.0 * power)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round() {
        assert_eq!([0.7, 1.0, 1.2, 3.0, 60.0].map(round_step), [1.0, 1.0, 2.0, 5.0, 100.0]);
        assert!((round_step(0.03) - 0.05).abs() < 1e-12);
    }

    #[test]
    fn zooming_keeps_what_is_under_the_pointer() {
        let mut graph = Graph { sheet: Rect::new(0.0, 0.0, 400.0, 300.0), ..Graph::default() };
        let before = graph.value((300.0, 40.0));
        graph.zoom((300.0, 40.0), 3.0);
        let after = graph.value((300.0, 40.0));
        assert!((before.0 - after.0).abs() < 1e-9 && (before.1 - after.1).abs() < 1e-9 && graph.step < 0.03);
        graph.drag(10.0, 0.0);
        assert!(graph.value((310.0, 40.0)).0 - after.0 < 1e-9);
        let (x, y) = graph.place(after.0, after.1);
        assert!((x - 310.0).abs() < 0.01 && (y - 40.0).abs() < 0.01);
    }
}
