//! What the window looks like around the settings.

use super::*;
use crate::preview::SHAPE;
use kit::{rgb, theme, Align};

const SIDE: f32 = 190.0;
const RIGHT: f32 = 366.0;
const EDGE: f32 = 22.0;
const ITEM: f32 = 34.0;
const ITEMS: f32 = 66.0;

impl Window {
    pub fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let most = self.most();
        let mut moving = self.marker.step(dt) | self.arrive.step(dt, 0.36, 0.92) | self.scroll.step(dt, most);
        c.clear(theme::page());
        self.hot.clear();
        let body = Rect::new(SIDE + EDGE, TOP, w - SIDE - RIGHT - EDGE * 2.0, h - TOP);
        let lift = (1.0 - self.arrive.x) * 14.0;
        let inner = Rect { y: body.y + lift - self.scroll.x(), ..body };
        let mut end = 0.0;
        c.clipped(Rect { x: body.x - 6.0, w: body.w + 12.0, ..body }, |c| {
            let (bottom, moves) = match self.page {
                Page::Looks => (self.looks(c, inner, body), false),
                Page::Fonts => (self.font_list(c, inner, body), false),
                Page::Plugins => self.plugin_list(c, inner, body, dt),
                Page::Of(group) => self.fields(c, group, inner, body, dt),
            };
            (end, moving) = (bottom, moving | moves);
        });
        // Only what can be seen can be clicked.
        self.hot.iter_mut().for_each(|(area, _)| {
            let bottom = area.bottom().min(body.bottom());
            area.y = area.y.max(body.y);
            area.h = (bottom - area.y).max(0.0);
        });
        let long = (end - inner.y + EDGE, body.h);
        // A page that has grown shorter may stand too far down.
        moving |= std::mem::replace(&mut self.long, long) != long;
        if long.0 > long.1 {
            let (high, at) = ((body.h * long.1 / long.0).max(36.0), self.scroll.x() / (long.0 - long.1));
            c.fill(Rect::new(body.right() + 8.0, body.y + (body.h - 12.0 - high) * at.clamp(0.0, 1.0), 4.0, high), 2.0, theme::shade(34));
        }
        self.sidebar(c, h);
        self.title(c, w);
        self.wearing(c, Rect::new(w - RIGHT, TOP, RIGHT - EDGE, h - TOP - EDGE));
        moving
    }

    fn sidebar(&mut self, c: &mut Canvas, h: f32) {
        c.fill(Rect::new(0.0, 0.0, SIDE, h), 0.0, theme::pick(rgb(0xECECEF), theme::side()));
        c.fill(Rect::new(SIDE - 1.0, 0.0, 1.0, h), 0.0, theme::line().fade(0.6));
        self.text.draw(c, crate::TITLE, Style::ui(17.0, 650), (24.0, TOP / 2.0), Align::Left, theme::ink());
        let (from, to) = (self.marker.low.x * ITEM, self.marker.high.x * ITEM);
        let marker = Rect::new(12.0, ITEMS + from + 1.0, SIDE - 24.0, (to - from - 2.0).max(1.0));
        c.fill(marker, 10.0, theme::accent());
        let pages = [("\u{E771}", "Looks")].into_iter().chain(PAGES.iter().map(|(_, glyph, name)| (*glyph, *name))).chain([("\u{EA86}", "Plugins")]);
        for (i, (glyph, name)) in pages.enumerate() {
            let area = Rect::new(12.0, ITEMS + i as f32 * ITEM + 1.0, SIDE - 24.0, ITEM - 2.0);
            let y = area.centre().1;
            let covered = marker.y < y && marker.bottom() > y;
            if self.over == Some(Hot::Go(i)) && !covered {
                c.fill(area, 10.0, theme::hover());
            }
            let ink = if covered { theme::WHITE } else { theme::ink() };
            self.text.draw(c, glyph, Style::icon(15.0), (area.x + 19.0, y), Align::Centre, ink);
            self.text.draw(c, name, PLAIN, (area.x + 38.0, y - 0.5), Align::Left, ink);
            self.hot.push((area, Hot::Go(i)));
        }
    }

    fn title(&mut self, c: &mut Canvas, w: f32) {
        let (y, mut x) = (TOP / 2.0, SIDE + EDGE + 2.0);
        let name = match self.page {
            Page::Looks => "Looks",
            Page::Fonts => "Fonts",
            Page::Plugins => "Plugins",
            page => PAGES[number_of(page) - 1].2,
        };
        if self.page == Page::Fonts {
            let area = Rect::around(x + 12.0, y, 28.0, 28.0);
            self.small_button(c, area, "\u{E72B}", 12.0, Hot::Back);
            x += 34.0;
        }
        self.text.draw(c, name, Style::ui(19.0, 650), (x, y - 0.5), Align::Left, theme::ink());
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            self.small_button(c, Rect::around(w - EDGE - 15.0 - i as f32 * 36.0, y, 32.0, 32.0), glyph, 11.0, hot);
        }
    }

    pub(super) fn small_button(&mut self, c: &mut Canvas, area: Rect, glyph: &str, size: f32, hot: Hot) {
        if self.over == Some(hot) {
            c.fill(area, 10.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, theme::ink());
        self.hot.push((area, hot));
    }

    pub(super) fn button(&mut self, c: &mut Canvas, area: Rect, label: &str, strong: bool, hot: Hot) {
        let rests = self.busy && matches!(hot, Hot::Main | Hot::TakeOut | Hot::AddPlugins);
        let over = self.over == Some(hot) && !rests;
        let back = if strong { theme::accent().fade(if rests { 0.4 } else if over { 0.88 } else { 1.0 }) } else if over { theme::press() } else { theme::hover() };
        c.fill(area, area.h.min(24.0) / 2.0, back);
        let ink = if strong { theme::WHITE } else { theme::ink() };
        self.text.draw(c, label, Style::ui(12.5, 600), (area.centre().0, area.centre().1 - 0.5), Align::Centre, if rests { ink.fade(0.7) } else { ink });
        self.hot.push((area, hot));
    }

    /// Text over as many lines as it takes. Returns where it ends.
    pub(super) fn words(&mut self, c: &mut Canvas, text: &str, (x, y): (f32, f32), wide: f32, ink: kit::Color) -> f32 {
        const LINE: f32 = 17.0;
        let starts = self.text.rows(text, SMALL, wide);
        for (i, start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).map_or(text.len(), |end| *end as usize);
            self.text.draw(c, text[*start as usize..end].trim_end(), SMALL, (x, y + i as f32 * LINE), Align::Left, ink);
        }
        y + starts.len() as f32 * LINE
    }

    /// The font of a look, as text wants it.
    fn font_of(&mut self, look: &Look) -> Option<&'static str> {
        let name = look.get("font");
        match READY.iter().flat_map(|(_, changes)| *changes).find(|(field, value)| *field == "font" && *value == name) {
            _ if name.is_empty() => None,
            Some((_, name)) => Some(name),
            None => {
                // Every font is only kept once.
                if !self.fonts.contains(&name) {
                    self.fonts.push(String::leak(name.into()));
                    self.fonts.sort_by_key(|name| name.to_lowercase());
                }
                self.fonts.iter().find(|known| **known == name).copied()
            }
        }
    }

    /// The small Spotify, and what can be done with the real one.
    fn wearing(&mut self, c: &mut Canvas, area: Rect) {
        let look = self.look.clone();
        let font = self.font_of(&look);
        let picture = Rect { h: (area.w * SHAPE).round(), ..area };
        c.shadow(picture, 12.0, 14.0, theme::shadow(34));
        self.preview.draw(c, &mut self.text, picture, &look, font);
        c.stroke(picture, 12.0, 1.0, theme::line());

        let News { state, is_current, version, runs, problem } = self.news.clone();
        let closes = if runs { " Spotify closes for a moment." } else { "" };
        let (head, about, main) = match state {
            State::Missing => ("Spotify isn't here", "Install it, then come back.".to_string(), "Get Spotify"),
            State::Plain => ("Spotify looks as it came", format!("Put this look on it. You can take it out again at any time.{closes}"), "Put it on Spotify"),
            State::Others => ("Spicetify is on Spotify", format!("Its look is kept, and comes back when you take ours out.{closes}"), "Put this look on instead"),
            State::Ours if !is_current => ("Something new is waiting", format!("Spotify takes it over when it starts the next time, or right now.{closes}"), "Start it anew"),
            State::Ours => ("Spotify wears this", "Every change shows there at once. Drop a picture, a GIF or a film here to have it behind everything.".to_string(), "Open Spotify"),
        };
        let mut y = picture.bottom() + 30.0;
        self.text.draw(c, if self.busy { "One moment" } else { head }, Style::ui(15.0, 600), (area.x + 2.0, y), Align::Left, theme::ink());
        y = self.words(c, &about, (area.x + 2.0, y + 23.0), area.w - 4.0, theme::muted());
        if let Some(problem) = problem {
            y = self.words(c, &problem, (area.x + 2.0, y + 4.0), area.w - 4.0, theme::danger());
        }
        let row = Rect::new(area.x, y + 6.0, area.w, 36.0);
        if state == State::Ours {
            let half = (row.w - 8.0) / 2.0;
            self.button(c, Rect { w: half, ..row }, main, true, Hot::Main);
            self.button(c, Rect { x: row.right() - half, w: half, ..row }, "Take it out", false, Hot::TakeOut);
        } else {
            self.button(c, row, main, true, Hot::Main);
        }
        if !version.is_empty() {
            self.text.draw(c, &format!("Spotify {version}"), SMALL, (area.x + 2.0, area.bottom() - 6.0), Align::Left, theme::faint());
        }
    }

    fn looks(&mut self, c: &mut Canvas, inner: Rect, seen: Rect) -> f32 {
        let mut y = inner.y + 2.0;
        let worn = self.look.clone();
        let wide = (inner.w - 14.0) / 2.0;
        let high = (wide * SHAPE).round() + 34.0;
        let card = |i: usize, y: f32| Rect::new(inner.x + (i % 2) as f32 * (wide + 14.0), y + (i / 2) as f32 * high, wide, high - 6.0);
        for (i, (name, changes)) in READY.iter().enumerate() {
            let look = Look::of(changes);
            self.look_card(c, card(i, y), seen, name, &look, worn == look, Hot::Wear(i), None);
        }
        y += READY.len().div_ceil(2) as f32 * high + 8.0;
        self.text.draw(c, "Yours", STRONG, (inner.x + 2.0, y + 8.0), Align::Left, theme::ink());
        y += 30.0;
        for (i, (name, look)) in self.kept.clone().iter().enumerate() {
            self.look_card(c, card(i, y), seen, name, look, worn == *look, Hot::WearOwn(i), Some(Hot::DropOwn(i)));
        }
        y += self.kept.len().div_ceil(2) as f32 * high;
        let area = Rect::new(inner.x, y, inner.w, 36.0);
        if matches!(self.typing, Some((What::Name, _))) {
            self.field(c, area, "", What::Name, Hot::Name);
        } else {
            self.button(c, area, "Keep how it looks now", false, Hot::Keep);
        }
        area.bottom()
    }

    #[allow(clippy::too_many_arguments)]
    fn look_card(&mut self, c: &mut Canvas, card: Rect, seen: Rect, name: &str, look: &Look, is_on: bool, hot: Hot, drop: Option<Hot>) {
        if card.bottom() < seen.y || card.y > seen.bottom() {
            return;
        }
        let picture = Rect { h: card.h - 28.0, ..card };
        let font = self.font_of(look);
        self.preview.draw(c, &mut self.text, picture, look, font);
        let over = self.over == Some(hot) || drop.is_some() && self.over == drop;
        let (wide, ink) = if is_on { (2.0, theme::accent()) } else if over { (1.5, theme::faint()) } else { (1.0, theme::line()) };
        c.stroke(picture, 12.0, wide, ink);
        self.text.draw_fit(c, name, if is_on { STRONG } else { PLAIN }, (card.x + 4.0, picture.bottom() + 14.0), card.w - 34.0, if is_on { theme::accent() } else { theme::ink() });
        self.hot.push((card, hot));
        if let Some(drop) = drop.filter(|_| over) {
            self.small_button(c, Rect::around(card.right() - 13.0, picture.bottom() + 14.0, 26.0, 26.0), "\u{E74D}", 12.0, drop);
        }
    }

    fn font_list(&mut self, c: &mut Canvas, inner: Rect, seen: Rect) -> f32 {
        const HIGH: f32 = 42.0;
        let chosen = self.look.get("font").to_string();
        for i in 0..=self.fonts.len() {
            let row = Rect::new(inner.x, inner.y + i as f32 * HIGH, inner.w, HIGH - 4.0);
            if row.bottom() < seen.y || row.y > seen.bottom() {
                continue;
            }
            let name = i.checked_sub(1).map_or("", |i| self.fonts[i]);
            let is_on = chosen == name;
            if is_on || self.over == Some(Hot::PickFont(i)) {
                c.fill(row, 10.0, if is_on { theme::tint(0.14) } else { theme::hover() });
            }
            let ink = if is_on { theme::accent() } else { theme::ink() };
            let (label, style) = if name.is_empty() { ("Spotify's own", Style::ui(15.0, 400)) } else { (name, Style::family(name, 15.0)) };
            let text = &mut self.text;
            c.clipped(row, |c| _ = text.draw_fit(c, label, style, (row.x + 12.0, row.centre().1), row.w - 24.0, ink));
            self.hot.push((row, Hot::PickFont(i)));
        }
        inner.y + (self.fonts.len() + 1) as f32 * HIGH
    }
}
