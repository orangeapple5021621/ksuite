//! Everybody this account is friends with.

use crate::brush::{edge, Brush, Hot};
use crate::model::{Id, Presence, World};
use crate::side::{HEAD, TOP};
use kit::{theme, Rect, Scroll, Spring, Style};

const ROW: f32 = 62.0;
const ABOVE: f32 = 52.0;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Which {
    #[default]
    There,
    All,
    Waiting,
    Blocked,
}

pub struct Friends {
    pub which: Which,
    scroll: Scroll,
    enter: Spring,
}

impl Default for Friends {
    fn default() -> Self {
        Self { which: Which::There, scroll: Scroll::default(), enter: Spring { x: 0.0, v: 0.0, to: 1.0 } }
    }
}

/// Everybody who belongs into a list, by name. Those who wait for an answer from here come first.
fn listed(world: &World, which: Which) -> Vec<Id> {
    let mut people: Vec<Id> = match which {
        Which::There | Which::All => return world.friends(which == Which::There),
        Which::Waiting => world.waiting.keys().copied().collect(),
        Which::Blocked => world.blocked.iter().copied().collect(),
    };
    people.sort_by_cached_key(|who| (world.waiting.get(who) == Some(&false), world.name(*who).to_lowercase(), *who));
    people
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
    pub fn show(&mut self, which: Which) {
        *self = Self { which, ..Default::default() };
    }

    pub fn wheel(&mut self, by: f32, world: &World, h: f32) {
        self.scroll.wheel(by, self.most(&listed(world, self.which), h));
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
        let calls = world.waiting.values().filter(|is_here| **is_here).count();
        for (name, which) in [("Online", Which::There), ("All", Which::All), ("Requests", Which::Waiting), ("Blocked", Which::Blocked)] {
            let (style, hot) = (Style::ui(14.5, 550), Hot::Which(which));
            let tab = Rect::new(x, middle - 15.0, b.text.width(name, style) + 24.0, 30.0);
            let is_on = self.which == which;
            if is_on || b.is_over(&hot) {
                b.c.fill(tab, 8.0, if is_on { theme::press() } else { theme::hover() });
            }
            b.middle(name, style, (tab.centre().0, middle - 0.5), if is_on { theme::ink() } else { theme::muted() });
            b.hot.push((tab, hot));
            x += tab.w + 6.0;
            if which == Which::Waiting && calls > 0 {
                b.c.fill(Rect::around(tab.right() - 5.0, middle - 11.0, 9.0, 9.0), 4.5, theme::danger());
            }
        }
        let mut end = area.right() - 14.0;
        for (name, hot) in [("Add a friend", Hot::AddFriend), ("Join a server", Hot::JoinServer)] {
            let style = Style::ui(13.5, 550);
            let wide = b.text.width(name, style) + 24.0;
            end -= wide;
            if end < x {
                break;
            }
            let button = Rect::new(end, middle - 15.0, wide, 30.0);
            b.c.fill(button, 8.0, if b.is_over(&hot) { theme::press() } else { theme::shade(12) });
            b.middle(name, style, (button.centre().0, middle - 0.5), theme::ink());
            b.hot.push((button, hot));
            end -= 8.0;
        }

        let list = Rect::new(area.x, area.y + HEAD, area.w, area.h - HEAD);
        let friends = listed(world, self.which);
        b.moving |= self.enter.step(b.dt, 0.32, 1.0) | self.scroll.step(b.dt, self.most(&friends, area.y + area.h));
        let come = self.enter.x.min(1.0);
        if friends.is_empty() {
            let text = match self.which {
                Which::Waiting => "Nobody waits for an answer.",
                Which::Blocked => "Nobody is blocked.",
                _ if world.friends.is_empty() => "Friends show up here.",
                _ => "Nobody is there right now.",
            };
            b.middle(text, Style::ui(14.5, 450), list.centre(), theme::muted().fade(come));
            return;
        }
        let (left, wide) = (list.x + 20.0, list.w - 40.0);
        b.inside(list, |b| {
            let top = list.y - self.scroll.x() + (1.0 - come) * 18.0;
            b.say(&format!("{} \u{2014} {}", match self.which {
                Which::There => "Online",
                Which::All => "All friends",
                Which::Waiting => "Requests",
                Which::Blocked => "Blocked",
            }, friends.len()), Style::ui(13.5, 550), (left + 10.0, top + 32.0), theme::muted().fade(come));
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
        let is_friend = matches!(self.which, Which::There | Which::All);
        let hot = if is_friend { Hot::Meet(id) } else { Hot::Person(id) };
        let (y, mood) = (row.centre().1, world.mood(id));
        let is_over = b.is_over(&hot);
        b.c.fill(Rect::new(row.x + 10.0, row.y, row.w - 20.0, 1.0), 0.0, edge().fade(come));
        if is_over {
            b.c.fill(row, 8.0, theme::sheet());
            b.c.fill(row, 8.0, theme::hover());
        }
        let nobody = Default::default();
        let person = world.people.get(&id).unwrap_or(&nobody);
        b.face(id, person, row.x + 26.0, y, 32.0, come);
        if is_friend {
            b.presence(row.x + 37.0, y + 11.0, 10.0, mood.presence, &[Some(theme::sheet()), is_over.then(theme::hover)], come);
        }
        let room = row.w - 110.0;
        let w = b.fit(&person.name, Style::ui(15.0, 600), (row.x + 54.0, y - 9.5), room, theme::ink().fade(come));
        if is_over {
            b.fit(&person.handle, Style::ui(13.5, 450), (row.x + 60.0 + w, y - 9.0), room - w, theme::muted());
        }
        let below = match (self.which, world.waiting.get(&id)) {
            (Which::Waiting, Some(true)) => "Wants to be friends with you",
            (Which::Waiting, _) => "Hasn't answered you yet",
            (Which::Blocked, _) => "Can't write to you",
            _ if mood.doing.is_empty() => told(mood.presence),
            _ => &mood.doing,
        };
        b.fit(below, Style::ui(13.5, 450), (row.x + 54.0, y + 10.5), room, theme::muted().fade(come));
        b.hot.push((row, hot));
        let knob = |b: &mut Brush, x: f32, glyph: &str, hot: Option<Hot>| {
            let is_on = hot.as_ref().map_or(is_over, |hot| b.is_over(hot));
            b.c.fill(Rect::around(x, y, 36.0, 36.0), 18.0, theme::shade(if is_on { 16 } else { 8 }).fade(come));
            b.middle(glyph, Style::icon(15.0), (x, y + 0.5), if is_on { theme::ink() } else { theme::muted() }.fade(come));
            b.hot.extend(hot.map(|hot| (Rect::around(x, y, 36.0, 36.0), hot)));
        };
        match (is_friend, world.waiting.get(&id)) {
            (true, _) => knob(b, row.right() - 28.0, "\u{E8BD}", None),
            (_, Some(true)) => {
                knob(b, row.right() - 72.0, "\u{E73E}", Some(Hot::Accept(id)));
                knob(b, row.right() - 28.0, "\u{E711}", Some(Hot::Refuse(id)));
            }
            _ => knob(b, row.right() - 28.0, "\u{E711}", Some(Hot::Refuse(id))),
        }
    }
}
