//! Everybody in the server that is open, beside the conversation.

use crate::brush::{edge, Brush, Hot};
use crate::model::{Line, Presence, World};
use kit::{rgb, theme, Rect, Scroll, Style};

pub const WIDE: f32 = 236.0;
const ROW: f32 = 42.0;
/// Discord tells the list in parts of this size.
const PART: usize = 100;

#[derive(Default)]
pub struct People {
    scroll: Scroll,
    /// How much of the list fits, and how far it can be moved.
    most: f32,
    /// The part of the list that is seen.
    pub part: usize,
}

impl People {
    pub fn wheel(&mut self, by: f32) {
        self.scroll.wheel(by, self.most);
    }

    /// Returns true if another part of the list is seen than before.
    pub fn draw(&mut self, b: &mut Brush, world: &World, area: Rect) -> bool {
        let lines = &world.crowd.lines;
        self.most = (lines.len() as f32 * ROW + 16.0 - area.h).max(0.0);
        b.moving |= self.scroll.step(b.dt, self.most);
        b.c.fill(Rect::new(area.x, area.y, 1.0, area.h), 0.0, edge());
        let top = area.y + 8.0 - self.scroll.x();
        let first = ((area.y - top) / ROW).max(0.0) as usize;
        b.inside(area, |b| {
            for (i, line) in lines.iter().enumerate().skip(first).take((area.h / ROW) as usize + 2) {
                let row = Rect::new(area.x + 8.0, top + i as f32 * ROW, area.w - 14.0, ROW);
                let y = row.centre().1;
                match line {
                    Line::Unknown => {
                        b.c.fill(Rect::around(row.x + 22.0, y, 28.0, 28.0), 14.0, theme::shade(10));
                        b.c.fill(Rect::new(row.x + 46.0, y - 5.0, 70.0 + (i * 37 % 50) as f32, 10.0), 5.0, theme::shade(10));
                    }
                    Line::Group(name, count) => _ = b.fit(&format!("{name} \u{2014} {count}"), Style::ui(12.5, 550), (row.x + 8.0, y + 5.0), row.w - 16.0, theme::muted()),
                    Line::One { who, name, mood, color } => {
                        let hot = Hot::Person(*who);
                        if b.is_over(&hot) {
                            b.c.fill(row.inset(1.0), 8.0, theme::hover());
                        }
                        let come = if mood.presence == Presence::Offline { 0.45 } else { 1.0 };
                        let nobody = Default::default();
                        let person = world.people.get(who).unwrap_or(&nobody);
                        b.face(*who, person, row.x + 22.0, y, 28.0, come);
                        if mood.presence != Presence::Offline {
                            b.presence(row.x + 32.0, y + 10.0, 8.5, mood.presence, &[Some(theme::sheet())], 1.0);
                        }
                        let ink = color.map_or(theme::ink(), |color| rgb(color).towards(theme::ink(), 0.35)).fade(come);
                        let name = if name.is_empty() { &person.name } else { name };
                        let lift = if mood.doing.is_empty() { 0.5 } else { 7.5 };
                        b.fit(name, Style::ui(13.5, 550), (row.x + 45.0, y - lift), row.w - 54.0, ink);
                        if !mood.doing.is_empty() {
                            b.fit(&mood.doing, Style::ui(11.5, 450), (row.x + 45.0, y + 8.5), row.w - 54.0, theme::muted().fade(come));
                        }
                        b.hot.push((row, hot));
                    }
                }
            }
        });
        let part = (first + (area.h / ROW) as usize / 2) / PART;
        std::mem::replace(&mut self.part, part) != part
    }
}

/// The parts of the list that are needed while `part` is seen. The first one always stays.
pub fn ranges(part: usize) -> Vec<[usize; 2]> {
    let mut parts = vec![0, part.saturating_sub(1), part];
    parts.dedup();
    parts.retain(|one| *one == 0 || part > 0);
    parts.sort_unstable();
    parts.dedup();
    parts.into_iter().map(|part| [part * PART, part * PART + PART - 1]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_parts_that_are_seen_are_asked_for() {
        assert_eq!(ranges(0), [[0, 99]]);
        assert_eq!(ranges(1), [[0, 99], [100, 199]]);
        assert_eq!(ranges(7), [[0, 99], [600, 699], [700, 799]]);
    }
}
