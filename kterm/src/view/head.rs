//! What lies around and over the shells: tabs, the bar for finding, notes and questions.

use super::*;
use kit::{rgb, theme, Align, Color, Style};

pub const PLAIN: Style = Style::ui(13.0, 400);
const TITLE: Style = Style::ui(14.0, 600);
const BUTTON: Style = Style::ui(12.5, 600);
const SMALL: Style = Style::ui(12.0, 400);

const WIDEST: f32 = 210.0;
const NARROWEST: f32 = 46.0;
/// Room to grab the window beside its tabs.
const FREE: f32 = 56.0;
const LIGHTS: [(Hot, u32, &str); 3] = [(Hot::Close, 0xFF5F57, "\u{E8BB}"), (Hot::Minimise, 0xFEBC2E, "\u{E921}"), (Hot::Maximise, 0x28C840, "\u{E922}")];

impl Term {
    /// The tabs and the buttons of the window, in the colours of the shell below them.
    pub(super) fn head(&mut self, c: &mut Canvas, w: f32, look: &Look, dt: f32) -> bool {
        let (ink, high) = (rgb(look.scheme.text), look.header);
        let y = high / 2.0;
        let left = if look.mac { self.lights(c, y) } else { 9.0 };
        let mut right = w - 8.0;
        if !look.mac {
            for (glyph, hot) in [("\u{E8BB}", Hot::Close), (if self.maximised { "\u{E923}" } else { "\u{E922}" }, Hot::Maximise), ("\u{E921}", Hot::Minimise)] {
                right -= 34.0;
                self.glyph(c, right + 17.0, y, glyph, 10.0, ink, hot);
            }
            right -= 6.0;
        }
        right -= 32.0;
        self.glyph(c, right + 16.0, y, "\u{E713}", 13.5, ink, Hot::Settings);

        let room = right - left - 62.0 - FREE;
        let wide = match &self.tabs[..] {
            [tab] => (self.text.width(&tab.pane().name(), BUTTON) + 28.0).min(room.max(NARROWEST)),
            tabs => (room / tabs.len() as f32).clamp(NARROWEST, WIDEST),
        };
        let mut moving = self.place_tabs(left, wide, dt);
        let dragged = self.shift.map(|(at, _)| at);
        let order = (0..self.tabs.len()).filter(|at| Some(*at) != dragged).chain(dragged);
        let area = Rect::new(left, 0.0, (right - left).max(1.0), high);
        c.clipped(area, |c| order.for_each(|at| self.draw_tab(c, at, high, ink)));

        let end = self.tabs.iter().map(|tab| tab.x.x + tab.wide.x).fold(left, f32::max).min(right - 58.0);
        self.glyph(c, end + 17.0, y, "\u{E710}", 11.5, ink, Hot::New);
        self.glyph(c, end + 44.0, y, "\u{E70D}", 9.0, ink, Hot::Shells);
        moving |= self.shift.is_some();
        moving
    }

    fn place_tabs(&mut self, left: f32, wide: f32, dt: f32) -> bool {
        let (mut x, mut moving) = (left, false);
        let alone = self.tabs.len() == 1;
        for (at, tab) in self.tabs.iter_mut().enumerate() {
            (tab.x.to, tab.wide.to) = (x, wide);
            if std::mem::take(&mut tab.is_new) {
                tab.x = Spring::at(x);
                tab.wide = Spring { x: if alone { wide } else { 0.0 }, v: 0.0, to: wide };
            }
            match self.shift {
                Some((dragged, to)) if dragged == at => tab.x = Spring { x: to.max(left), v: 0.0, to: x },
                _ => moving |= tab.x.step(dt, 0.30, 0.86),
            }
            moving |= tab.wide.step(dt, 0.30, 0.92);
            x += wide;
        }
        moving
    }

    fn draw_tab(&mut self, c: &mut Canvas, at: usize, high: f32, ink: Color) {
        let tab = &self.tabs[at];
        let inset = if high < 40.0 { 4.0 } else { 7.0 };
        let area = Rect::new(tab.x.x + 2.0, inset, (tab.wide.x - 4.0).max(0.0), high - inset * 2.0);
        if area.w < 12.0 {
            return;
        }
        let (is_open, many) = (at == self.at, self.tabs.len() > 1);
        let over = matches!(self.over, Some(Hot::Tab(i) | Hot::Shut(i)) if i == at);
        let (name, news) = (tab.pane().name(), tab.news && !is_open);
        if many && (is_open || over) {
            c.fill(area, 9.0, ink.fade(if is_open { 0.13 } else { 0.07 }));
        }
        self.hot.push((area, Hot::Tab(at)));
        let y = area.centre().1;
        let shut = many && area.w > 60.0 && (is_open || over);
        let mut x = area.x + 12.0;
        if news {
            c.fill(Rect::around(x + 2.0, y, 6.0, 6.0), 3.0, theme::accent());
            x += 12.0;
        }
        let room = area.right() - x - if shut { 28.0 } else { 10.0 };
        self.text.draw_fit(c, &name, if is_open { BUTTON } else { SMALL }, (x, y - 0.5), room.max(4.0), ink.fade(if is_open { 0.95 } else { 0.62 }));
        if shut {
            let cross = Rect::around(area.right() - 15.0, y, 20.0, 20.0);
            let hot = Hot::Shut(at);
            if self.over == Some(hot) {
                c.fill(cross, 6.0, ink.fade(0.16));
            }
            self.text.draw(c, "\u{E8BB}", Style::icon(8.0), cross.centre(), Align::Centre, ink.fade(0.7));
            self.hot.push((cross, hot));
        }
    }

    /// The three round buttons of a Mac. Returns where they end.
    fn lights(&mut self, c: &mut Canvas, y: f32) -> f32 {
        let over = LIGHTS.iter().any(|(hot, ..)| self.over == Some(*hot));
        for (i, (hot, color, glyph)) in LIGHTS.iter().enumerate() {
            let area = Rect::around(20.0 + i as f32 * 20.0, y, 12.0, 12.0);
            c.fill(area, 6.0, if self.active || over { rgb(*color) } else { theme::shade(50) });
            if over {
                self.text.draw(c, glyph, Style::icon(6.5), area.centre(), Align::Centre, kit::rgba(0x000000, 150));
            }
            self.hot.push((area.inset(-4.0), *hot));
        }
        76.0
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph(&mut self, c: &mut Canvas, x: f32, y: f32, glyph: &str, size: f32, ink: Color, hot: Hot) {
        let area = Rect::around(x, y, 28.0, 28.0);
        if self.over == Some(hot) || hot == Hot::Settings && self.panel.open {
            let danger = hot == Hot::Close;
            c.fill(area, 9.0, if danger { theme::danger().fade(0.9) } else { ink.fade(0.12) });
        }
        let ink = if self.over == Some(Hot::Close) && hot == Hot::Close { theme::WHITE } else { ink.fade(0.8) };
        self.text.draw(c, glyph, Style::icon(size), area.centre(), Align::Centre, ink);
        self.hot.push((area, hot));
    }

    pub(super) fn finder(&mut self, c: &mut Canvas) {
        let on = self.finding;
        let pane = self.tabs[self.at].pane();
        let Some(finder) = &pane.finder else { return };
        let (area, note) = (pane.area, pane.count());
        let wide = (area.w - 20.0).min(340.0);
        let card = Rect::new(area.right() - wide - 14.0, area.y + 4.0, wide, 46.0);
        c.shadow(card, 14.0, 18.0, theme::shadow(34));
        c.fill(card, 14.0, theme::raised());
        c.stroke(card, 14.0, 1.0, theme::line());
        self.hot.push((card, Hot::Card));
        let field = Rect::new(card.x + 7.0, card.y + 7.0, wide - 14.0 - 98.0, 32.0);
        c.fill(field, 9.0, theme::side());
        if on {
            c.stroke(field, 9.0, 1.5, theme::accent());
        }
        let y = field.centre().1 - 0.5;
        let taken = self.text.draw(c, &note, SMALL, (field.right() - 10.0, y), Align::Right, theme::muted());
        let inner = Rect::new(field.x + 12.0, field.y, (field.w - 28.0 - taken).max(10.0), field.h);
        if on {
            finder.what.draw(c, &mut self.text, PLAIN, inner, theme::ink());
        } else {
            self.text.draw_fit(c, finder.what.text(), PLAIN, (inner.x, y), inner.w, theme::ink());
        }
        if finder.what.is_empty() {
            self.text.draw(c, "Find", PLAIN, (inner.x + 3.0, y), Align::Left, theme::faint());
        }
        self.hot.push((field, Hot::What));
        for (i, (glyph, hot)) in [("\u{E70E}", Hot::Before), ("\u{E70D}", Hot::Next), ("\u{E8BB}", Hot::Leave)].into_iter().enumerate() {
            let area = Rect::around(field.right() + 20.0 + i as f32 * 31.0, field.centre().1, 28.0, 28.0);
            if self.over == Some(hot) {
                c.fill(area, 9.0, theme::hover());
            }
            self.text.draw(c, glyph, Style::icon(10.5), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
        }
    }

    /// A few words that go away by themselves.
    pub(super) fn say_note(&mut self, c: &mut Canvas, body: Rect, dt: f32) -> bool {
        let Some((words, since, seen)) = &mut self.note else { return false };
        seen.to = if since.elapsed() < NOTE { 1.0 } else { 0.0 };
        let moving = seen.step(dt, 0.22, 1.0);
        let shown = seen.x.clamp(0.0, 1.0);
        if !moving && seen.to == 0.0 {
            self.note = None;
            return false;
        }
        let wide = self.text.width(words, BUTTON) + 32.0;
        let card = Rect::around(body.centre().0, body.bottom() - 40.0 + (1.0 - shown) * 8.0, wide, 32.0);
        c.shadow(card, 16.0, 16.0, theme::shadow(34).fade(shown));
        c.fill(card, 16.0, theme::raised().fade(shown));
        self.text.draw(c, words, BUTTON, (card.centre().0, card.centre().1 - 0.5), Align::Centre, theme::ink().fade(shown));
        moving
    }

    pub(super) fn ask(&mut self, c: &mut Canvas, (w, h): (f32, f32), back: u32, dt: f32) -> bool {
        let Some((question, open)) = &mut self.question else { return false };
        let moving = open.step(dt, 0.3, 0.8);
        let open = open.x;
        let (title, more, yes) = match question {
            Question::Close(_, busy) => (format!("{busy} is still running"), "Closing ends it.".to_string(), "Close"),
            Question::Paste(text) => {
                let lines = text.trim_end().lines().count();
                let first = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
                (format!("Paste {lines} lines?"), format!("Each one runs at once. The first: {first}"), "Paste")
            }
        };
        c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgb(back).fade(0.6 * open.clamp(0.0, 1.0)));
        let card = Rect::around(w / 2.0, h / 2.0 - 10.0 + (1.0 - open) * 22.0, 340f32.min(w - 24.0), 138.0);
        c.shadow(card, 18.0, 30.0, theme::shadow(46));
        c.fill(card, 18.0, theme::raised());
        c.stroke(card, 18.0, 1.0, theme::line());
        self.hot.clear();
        self.hot.push((Rect::new(0.0, 0.0, w, h), Hot::Card));
        for (words, style, y, ink) in [(title, TITLE, 32.0, theme::ink()), (more, PLAIN, 55.0, theme::muted())] {
            let words = self.text.fit(&words, style, card.w - 36.0);
            self.text.draw(c, &words, style, (card.centre().0, card.y + y), Align::Centre, ink);
        }
        let wide = (card.w - 40.0) / 2.0;
        for (i, (label, hot)) in [("Cancel", Hot::No), (yes, Hot::Yes)].into_iter().enumerate() {
            let area = Rect::new(card.x + 16.0 + i as f32 * (wide + 8.0), card.bottom() - 50.0, wide, 34.0);
            let (first, over) = (hot == Hot::Yes, self.over == Some(hot));
            let back = if first { theme::accent().fade(if over { 0.88 } else { 1.0 }) } else if over { theme::press() } else { theme::hover() };
            c.fill(area, 10.0, back);
            self.text.draw(c, label, BUTTON, (area.centre().0, area.centre().1 - 0.5), Align::Centre, if first { theme::WHITE } else { theme::ink() });
            self.hot.push((area, hot));
        }
        moving
    }
}
