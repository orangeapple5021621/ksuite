//! The settings of a page, one below the other in a card, and the colour picker that folds out between them.

use super::*;
use crate::look::FIELDS;
use kit::{rgb, theme, Align};

const HIGH: f32 = 50.0;
const PICKER: f32 = 176.0;
const LINE: f32 = 16.0;
const LEFT: f32 = 16.0;

fn shown(field: &Field, value: &str) -> String {
    match field.kind {
        Kind::Number(_, _, _, "min") if value == "0" => "never".into(),
        Kind::Number(_, _, _, unit @ ("%" | "\u{B0}")) => format!("{value}{unit}"),
        Kind::Number(_, _, _, unit) => format!("{value} {unit}"),
        _ => upper(value),
    }
}

/// How much of a row's width its control takes.
fn room(kind: Kind) -> f32 {
    match kind {
        Kind::Number(..) => 236.0,
        Kind::Switch => 66.0,
        Kind::Picture | Kind::File => 196.0,
        _ => 170.0,
    }
}

impl Window {
    /// Returns where the card ends, and whether something still moves.
    pub(super) fn fields(&mut self, c: &mut Canvas, group: Group, inner: Rect, seen: Rect, dt: f32) -> (f32, bool) {
        let shown: Vec<&'static Field> = FIELDS.iter().filter(|field| field.group == group && self.look.matters(field)).collect();
        let rows: Vec<(&'static Field, Vec<u32>, f32)> = shown.into_iter().map(|field| {
            let starts = if field.note.is_empty() { Vec::new() } else { self.text.rows(field.note, SMALL, inner.w - LEFT * 2.0 - room(field.kind)) };
            let picked = if self.picked(field.name) { PICKER } else { 0.0 };
            let more = starts.len().saturating_sub(1) as f32 * LINE;
            (field, starts, HIGH + more + picked)
        }).collect();
        let card = Rect::new(inner.x, inner.y, inner.w, rows.iter().map(|(.., high)| high).sum());
        c.fill(card, 16.0, theme::card());
        c.stroke(card, 16.0, 1.0, theme::line());
        let (mut y, mut moving) = (card.y, false);
        for (i, (field, starts, high)) in rows.iter().enumerate() {
            let row = Rect::new(card.x, y, card.w, *high);
            y = row.bottom();
            if row.bottom() < seen.y || row.y > seen.bottom() {
                continue;
            }
            if i > 0 {
                c.fill(Rect::new(row.x + LEFT, row.y, row.w - LEFT, 1.0), 0.0, theme::line().fade(0.7));
            }
            let line = Rect { h: if self.picked(field.name) { high - PICKER } else { *high }, ..row };
            moving |= self.row(c, field, starts, line, dt);
            if self.picked(field.name) {
                self.picker(c, Rect::new(row.x + LEFT, line.bottom() + 2.0, row.w - LEFT * 2.0, PICKER - 16.0));
            }
        }
        (card.bottom(), moving)
    }

    fn picked(&self, name: &str) -> bool {
        self.picker.as_ref().is_some_and(|picker| picker.name == name)
    }

    fn row(&mut self, c: &mut Canvas, field: &'static Field, starts: &[u32], line: Rect, dt: f32) -> bool {
        let (name, middle, right) = (field.name, line.centre().1, line.right() - LEFT);
        let value = self.look.get(name).to_string();
        let first = middle - starts.len() as f32 * LINE / 2.0;
        let label = self.text.draw(c, &upper(name), PLAIN, (line.x + LEFT, first - 0.5), Align::Left, theme::ink());
        for (i, start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(field.note.len(), |end| *end as usize);
            self.text.draw(c, field.note[*start as usize..end].trim_end(), SMALL, (line.x + LEFT, first + 17.0 + i as f32 * LINE), Align::Left, theme::muted());
        }
        if self.look.is_own(name) && !matches!(field.kind, Kind::Switch) {
            self.small_button(c, Rect::around(line.x + LEFT + label + 16.0, first, 24.0, 24.0), "\u{E7A7}", 10.0, Hot::Usual(name));
        }
        let mut moving = false;
        match field.kind {
            Kind::Number(low, high, ..) => {
                let to = ((value.parse().unwrap_or(low) - low) / (high - low)).clamp(0.0, 1.0);
                let knob = self.knobs.entry(name).or_insert(Spring::at(to));
                knob.to = to;
                moving = knob.step(dt, 0.16, 1.0);
                let track = Rect::new(right - 214.0, middle - 2.0, 158.0, 4.0);
                let at = track.x + 8.0 + (track.w - 16.0) * knob.x;
                c.fill(track, 2.0, theme::shade(26));
                c.fill(Rect { w: at - track.x, ..track }, 2.0, theme::accent());
                let side = if self.held == Some(Hot::Slider(name)) { 18.0 } else { 16.0 };
                let round = Rect::around(at, middle, side, side);
                c.shadow(round, side / 2.0, 5.0, theme::shadow(50));
                c.fill(round, side / 2.0, theme::WHITE);
                self.text.draw(c, &shown(field, &value), SMALL, (right, middle - 0.5), Align::Right, theme::muted());
                self.hot.push((Rect::new(track.x, middle - 12.0, track.w, 24.0), Hot::Slider(name)));
            }
            Kind::Switch => {
                let to = (value == "yes") as u8 as f32;
                let knob = self.knobs.entry(name).or_insert(Spring::at(to));
                knob.to = to;
                moving = knob.step(dt, 0.24, 0.85);
                super::plugins::switch(c, (right, middle), knob.x);
                self.hot.push((line, Hot::Switch(name)));
            }
            Kind::Choice(_) | Kind::Font => {
                let (hot, glyph) = if field.kind == Kind::Font { (Hot::Font, "\u{E76C}") } else { (Hot::Choice(name), "\u{E70D}") };
                let label = if value.is_empty() { "Spotify's own".into() } else { shown(field, &value) };
                let label = self.text.fit(&label, PLAIN, room(field.kind) - 30.0);
                let wide = self.text.width(&label, PLAIN) + 34.0;
                let area = Rect::new(right + 8.0 - wide, middle - 15.0, wide, 30.0);
                if self.over == Some(hot) {
                    c.fill(area, 9.0, theme::hover());
                }
                self.text.draw(c, &label, PLAIN, (area.x + 10.0, middle - 0.5), Align::Left, theme::muted());
                self.text.draw(c, glyph, Style::icon(8.0), (area.right() - 13.0, middle + 0.5), Align::Centre, theme::muted());
                self.hot.push((Rect::new(right - 200.0, line.y, 216.0, line.h), hot));
            }
            Kind::Colour => {
                let colour = self.colour(name);
                let (words, ink) = if value.is_empty() { ("From the look".to_string(), theme::faint()) } else { (format!("{colour:06X}"), theme::muted()) };
                self.text.draw(c, &words, SMALL, (right - 36.0, middle - 0.5), Align::Right, ink);
                let round = Rect::around(right - 13.0, middle, 26.0, 26.0);
                c.fill(round, 9.0, rgb(colour));
                c.stroke(round, 9.0, 1.0, theme::shade(50));
                self.hot.push((Rect::new(right - 130.0, line.y, 146.0, line.h), Hot::Colour(name)));
            }
            Kind::Picture | Kind::File => {
                let file = Path::new(&value).file_name().map_or(String::new(), |name| name.to_string_lossy().into_owned());
                let is_picture = field.kind == Kind::Picture;
                let button = Rect::new(right - if is_picture { 132.0 } else { 76.0 }, middle - 15.0, 76.0, 30.0);
                self.button(c, button, "Choose", false, Hot::File(name));
                if is_picture {
                    self.button(c, Rect { x: button.right() + 6.0, w: 50.0, ..button }, "Folder", false, Hot::Folder);
                }
                let from = line.x + LEFT + label + 34.0;
                self.text.draw_fit(c, &file, SMALL, (from, first - 0.5), (button.x - from - 10.0).max(0.0), theme::muted());
            }
        }
        moving
    }

    fn picker(&mut self, c: &mut Canvas, area: Rect) {
        let Some(picker) = &self.picker else { return };
        let (hue, full, light) = (picker.hue, picker.full, picker.light);
        let shades = Rect { h: 92.0, ..area };
        c.clipped(shades, |c| {
            let real = c.grow(shades);
            let (wide, high) = (real.w as i32, real.h as i32);
            let px: Vec<u32> = (0..wide * high).map(|i| 0xFF00_0000 | hsv(hue, (i % wide) as f32 / wide as f32, 1.0 - (i / wide) as f32 / high as f32)).collect();
            c.pixels_over(&px, wide, real.x as i32, real.y as i32, 1.0);
        });
        c.stroke(shades, 0.0, 1.0, theme::line());
        let spot = Rect::around(shades.x + shades.w * full, shades.y + shades.h * (1.0 - light), 14.0, 14.0);
        c.stroke(spot, 7.0, 3.0, theme::WHITE);
        c.stroke(spot.inset(-1.0), 8.0, 1.0, kit::rgba(0, 120));
        self.hot.push((shades, Hot::Shade));

        let rainbow = Rect::new(area.x, shades.bottom() + 12.0, area.w, 14.0);
        c.lines(rainbow, |x| (rainbow.y, rainbow.h, rgb(hsv(x / rainbow.w, 1.0, 1.0))));
        let knob = Rect::around(rainbow.x + rainbow.w * hue, rainbow.centre().1, 8.0, 20.0);
        c.shadow(knob, 4.0, 4.0, theme::shadow(70));
        c.fill(knob, 4.0, theme::WHITE);
        self.hot.push((rainbow, Hot::Hue));

        let colour = hsv(hue, full, light);
        self.field(c, Rect::new(area.x, rainbow.bottom() + 12.0, area.w, 30.0), &format!("{colour:06X}"), What::Hex, Hot::Hex);
    }

    pub(super) fn field(&mut self, c: &mut Canvas, area: Rect, value: &str, what: What, hot: Hot) {
        c.fill(area, 9.0, theme::side());
        let inner = Rect::new(area.x + 12.0, area.y, area.w - 24.0, area.h);
        match self.typing.as_ref().filter(|(typed, _)| *typed == what) {
            Some((_, input)) => {
                c.stroke(area, 9.0, 1.5, theme::accent());
                input.draw(c, &mut self.text, PLAIN, inner, theme::ink());
            }
            None => {
                c.stroke(area, 9.0, 1.0, theme::line());
                self.text.draw_fit(c, value, PLAIN, (inner.x, area.centre().1 - 0.5), inner.w, theme::ink());
            }
        }
        self.hot.push((area, hot));
    }
}
