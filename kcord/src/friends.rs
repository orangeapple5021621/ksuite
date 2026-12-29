//! Everybody this account is friends with.

use crate::brush::{edge, Brush, Hot};
use crate::model::{Id, Presence, World};
use crate::side::{HEAD, TOP};
use kit::{theme, Rect, Scroll, Spring, Style};

const ROW: f32 = 62.0;
const ABOVE: f32 = 52.0;

pub struct Friends {
    pub only_there: bool,
    scroll: Scroll,
    enter: Spring,
}

impl Default for Friends {
    fn default() -> Self {
        Self { only_there: true, scroll: Scroll::default(), enter: Spring { x: 0.0, v: 0.0, to: 1.0 } }
    }
}

pub fn told(presence: Presence) -> &'static str {
    match presence {
        Presence::Online => "Online",
        Presence::Idle => "Idle",
        Presence::Busy => "Do not disturb",
        Presence::Offline => "Offline",
    }
}

impl Friends {
    pub fn show(&mut self, only_there: bool) {
        *self = Self { only_there, ..Default::default() };
    }

    pub fn wheel(&mut self, by: f32, world: &World, h: f32) {
        self.scroll.wheel(by, self.most(&world.friends(self.only_there), h));
    }

    fn most(&self, friends: &[Id], h: f32) -> f32 {
        (friends.len() as f32 * ROW + ABOVE + 12.0 - (h - TOP - HEAD)).max(0.0)
    }

    pub fn draw(&mut self, b: &mut Brush, world: &World, area: Rect) {
        let middle = area.y + HEAD / 2.0;
        b.middle("\u{E716}", Style::icon(17.0), (area.x + 26.0, middle), theme::muted());
        let mut x = area.x + 46.0;
        x += b.say("Friends", Style::ui(16.0, 650), (x, middle - 0.5), theme::ink()) + 14.0;
        b.c.fill(Rect::around(x, middle, 1.0, 22.0), 0.0, edge());
        x += 14.0;
        for (name, only_there) in [("Online", true), ("All", false)] {
            let (style, hot) = (Style::ui(14.5, 550), Hot::There(only_there));
            let tab = Rect::new(x, middle - 15.0, b.text.width(name, style) + 24.0, 30.0);
            let is_on = self.only_there == only_there;
            if is_on || b.is_over(&hot) {
                b.c.fill(tab, 8.0, if is_on { theme::press() } else { theme::hover() });
            }
            b.middle(name, style, (tab.centre().0, middle - 0.5), if is_on { theme::ink() } else { theme::muted() });
            b.hot.push((tab, hot));
            x += tab.w + 6.0;
        }

        let list = Rect::new(area.x, area.y + HEAD, area.w, area.h - HEAD);
        let friends = world.friends(self.only_there);
        b.moving |= self.enter.step(b.dt, 0.32, 1.0) | self.scroll.step(b.dt, self.most(&friends, area.y + area.h));
        let come = self.enter.x.min(1.0);
        if friends.is_empty() {
            let text = if world.friends.is_empty() { "Friends show up here." } else { "Nobody is there right now." };
            b.middle(text, Style::ui(14.5, 450), list.centre(), theme::muted().fade(come));
            return;
        }
        let (left, wide) = (list.x + 20.0, list.w - 40.0);
        b.inside(list, |b| {
            let top = list.y - self.scroll.x() + (1.0 - come) * 18.0;
            b.say(&format!("{} \u{2014} {}", if self.only_there { "Online" } else { "All friends" }, friends.len()), Style::ui(13.5, 550), (left + 10.0, top + 32.0), theme::muted().fade(come));
            for (i, id) in friends.iter().enumerate() {
                let row = Rect::new(left, top + ABOVE + i as f32 * ROW, wide, ROW);
                if row.bottom() < list.y || row.y > list.bottom() {
                    continue;
                }
                self.row(b, world, *id, row, come);
            }
        });
    }

    fn row(&self, b: &mut Brush, world: &World, id: Id, row: Rect, come: f32) {
        let (hot, y, mood) = (Hot::Meet(id), row.centre().1, world.mood(id));
        let is_over = b.is_over(&hot);
        b.c.fill(Rect::new(row.x + 10.0, row.y, row.w - 20.0, 1.0), 0.0, edge().fade(come));
        if is_over {
            b.c.fill(row, 8.0, theme::sheet());
            b.c.fill(row, 8.0, theme::hover());
        }
        let nobody = Default::default();
        let person = world.people.get(&id).unwrap_or(&nobody);
        b.face(id, person, row.x + 26.0, y, 32.0, come);
        b.presence(row.x + 37.0, y + 11.0, 10.0, mood.presence, &[Some(theme::sheet()), is_over.then(theme::hover)], come);
        let room = row.w - 110.0;
        let w = b.fit(&person.name, Style::ui(15.0, 600), (row.x + 54.0, y - 9.5), room, theme::ink().fade(come));
        if is_over {
            b.fit(&person.handle, Style::ui(13.5, 450), (row.x + 60.0 + w, y - 9.0), room - w, theme::muted());
        }
        let below = if mood.doing.is_empty() { told(mood.presence) } else { &mood.doing };
        b.fit(below, Style::ui(13.5, 450), (row.x + 54.0, y + 10.5), room, theme::muted().fade(come));
        b.c.fill(Rect::around(row.right() - 28.0, y, 36.0, 36.0), 18.0, theme::shade(if is_over { 16 } else { 8 }).fade(come));
        b.middle("\u{E8BD}", Style::icon(15.0), (row.right() - 28.0, y + 0.5), if is_over { theme::ink() } else { theme::muted() }.fade(come));
        b.hot.push((row, hot));
    }
}
