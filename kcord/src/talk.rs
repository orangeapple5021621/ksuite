//! The open conversation.

use crate::brush::{edge, Brush, Hot};
use crate::lay::{emoji, lay, Laid, What};
use crate::markup::{self, Goal, Names};
use crate::model::{Attached, Channel, Id, Mark, Message, Person, State, World};
use crate::picture::Want;
use crate::time;
use kit::{rgb, theme, Rect, Scroll, Spring, Style, Text};
use std::collections::{HashMap, HashSet};

const FACE: f32 = 40.0;
/// Where the text begins.
const LEFT: f32 = 72.0;
const RIGHT: f32 = 28.0;
const HEAD: f32 = 22.0;
const ABOVE: f32 = 17.0;
const DAY: f32 = 38.0;
/// Messages of one person within this time belong together.
const TOGETHER: u64 = 6 * 60_000;
const NAME: Style = Style::ui(15.0, 650);
const SMALL: Style = Style::ui(12.0, 400);
const ACTIONS: f32 = 98.0;

/// A part of a message below or above its text. Places are from the start of the text.
enum Part {
    Answer(String, String),
    Text(Laid),
    Picture { want: Want, file: usize, is_film: bool },
    File(usize),
    Card { color: u32, from: String, title: String, address: String, text: Laid, picture: Option<Want> },
    Mark(usize),
    Problem,
}

struct Body {
    h: f32,
    parts: Vec<(Rect, Part)>,
}

struct Place {
    key: u64,
    y: f32,
    h: f32,
    /// Shows who wrote it.
    is_head: bool,
    day: Option<String>,
    is_first_new: bool,
}

#[derive(Default)]
pub struct Talking {
    pub channel: Id,
    bodies: HashMap<u64, Body>,
    places: Vec<Place>,
    is_arranged: bool,
    whole: f32,
    width: f32,
    /// How far the view is above the newest message.
    scroll: Scroll,
    /// Everything glides up when something new comes.
    push: Spring,
    enter: Spring,
    newest: Option<(u64, Spring)>,
    /// The first message that wasn't read when the conversation was opened.
    first_new: Id,
    pub is_loading: bool,
    uncovered: HashSet<Id>,
    /// The message under the pointer.
    pub under: Option<usize>,
    pub sending: HashMap<u64, f32>,
    /// A reaction that just came pops up.
    pop: (Id, String, Spring),
    /// From where the messages come in: 1 from below, -1 from above.
    way: f32,
}

struct Known<'a>(&'a World, &'a [(Id, String)]);

impl Names for Known<'_> {
    fn person(&self, id: Id) -> String {
        self.1.iter().find(|(known, _)| *known == id).map_or_else(|| self.0.name(id).into(), |(_, name)| name.clone())
    }

    fn channel(&self, id: Id) -> String {
        self.0.channel(id).map_or("hidden".into(), |channel| self.0.title(channel))
    }
}

/// The text of a message in one line.
pub fn in_short(world: &World, message: &Message) -> String {
    let text = markup::plain(&message.text, &Known(world, &message.called));
    if text.trim().is_empty() { message.files.first().map_or("Attachment", |file| &file.name).into() } else { text }
}

fn key(message: &Message) -> u64 {
    if message.id == Id::NONE { message.token | 1 << 63 } else { message.id.0 }
}

/// A smaller version of a picture, as Discord makes them.
fn smaller(file: &Attached, w: u16, h: u16) -> String {
    if !file.small.starts_with("http") {
        return file.small.clone();
    }
    let name = file.small.split('?').next().unwrap_or_default().to_lowercase();
    let kind = if file.is_film { "&format=jpeg" } else if name.ends_with(".jpg") || name.ends_with(".jpeg") || name.ends_with(".png") { "" } else { "&format=png" };
    format!("{}{}width={w}&height={h}{kind}", file.small, if file.small.contains('?') { '&' } else { '?' })
}

/// The size of a picture that has to fit into `w` and `h`.
fn fitted(file: &Attached, w: f32, h: f32) -> (f32, f32) {
    let (own_w, own_h) = (file.w.max(1) as f32, file.h.max(1) as f32);
    let grow = (w / own_w).min(h / own_h).min(1.0);
    ((own_w * grow).max(24.0).min(w), (own_h * grow).max(24.0).min(h))
}

fn wanted(file: &Attached, w: f32, h: f32, round: f32, is_whole: bool) -> Want {
    let scale = kit::scale::now();
    let real = |long: f32| (long * scale).round() as u16;
    // A square cut out of a long picture needs more of it than its own size.
    let grow = if is_whole { 1.0 } else { (w / file.w.max(1) as f32).max(h / file.h.max(1) as f32).min(1.0) };
    let from = smaller(file, real((file.w as f32 * grow).max(1.0)), real((file.h as f32 * grow).max(1.0)));
    Want { from: from.into(), w: real(w), h: real(h), round: real(round), is_letter: false, is_whole }
}

/// The same picture large, in the middle of a square.
pub fn large(file: &Attached, side: f32) -> Want {
    let (w, h) = fitted(file, side, side);
    let scale = kit::scale::now();
    let side = (w.max(h) * scale).round() as u16;
    Want { from: smaller(file, (w * scale) as u16, (h * scale) as u16).into(), w: side, h: side, round: 0, is_letter: false, is_whole: true }
}

pub fn weight(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_999 => format!("{} KB", bytes / 1000),
        1_000_000..=999_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

impl Body {
    fn new(world: &World, message: &Message, text: &mut Text, width: f32) -> Self {
        let (mut parts, mut y) = (Vec::new(), 0.0);
        let mut put = |w: f32, h: f32, gap: f32, part: Part| {
            y += if y > 0.0 { gap } else { 0.0 };
            parts.push((Rect::new(0.0, y, w, h), part));
            y += h;
        };
        let names = Known(world, &message.called);
        if let Some((who, what)) = &message.answers {
            put(width, 20.0, 0.0, Part::Answer(who.clone(), markup::plain(what, &names)));
        }
        let only_picture = message.cards.iter().any(|card| card.title.is_empty() && card.text.is_empty() && card.picture.is_some());
        let is_only_link = only_picture && message.text.starts_with("https://") && !message.text.contains(char::is_whitespace);
        if !message.text.is_empty() && !is_only_link {
            let laid = lay(&markup::read(&message.text, &names), text, width);
            put(width, laid.h, 0.0, Part::Text(laid));
        }
        let room = width.min(420.0);
        let pictures: Vec<usize> = (0..message.files.len()).filter(|i| message.files[*i].w > 0).collect();
        if let [one] = pictures[..] {
            let file = &message.files[one];
            let (w, h) = fitted(file, room, 320.0);
            put(w, h, 6.0, Part::Picture { want: wanted(file, w, h, 12.0, false), file: one, is_film: file.is_film });
        }
        for row in pictures.chunks(if pictures.len() > 4 { 3 } else { 2 }).filter(|_| pictures.len() > 1) {
            let side = ((room - 6.0 * (row.len() as f32 - 1.0)) / row.len() as f32).min(207.0).floor();
            y += 6.0;
            for (i, file) in row.iter().enumerate() {
                let picture = &message.files[*file];
                let want = wanted(picture, side, side, 12.0, false);
                parts.push((Rect::new(i as f32 * (side + 6.0), y, side, side), Part::Picture { want, file: *file, is_film: picture.is_film }));
            }
            y += side;
        }
        let mut put = |w: f32, h: f32, gap: f32, part: Part| {
            y += if y > 0.0 { gap } else { 0.0 };
            parts.push((Rect::new(0.0, y, w, h), part));
            y += h;
        };
        (0..message.files.len()).filter(|i| message.files[*i].w == 0).for_each(|i| put(width.min(360.0), 54.0, 6.0, Part::File(i)));
        for card in &message.cards {
            let picture = card.picture.as_ref().filter(|picture| picture.w > 0);
            if card.title.is_empty() && card.text.is_empty() {
                if let Some(picture) = picture {
                    let (w, h) = fitted(picture, room, 280.0);
                    let part = Part::Card { color: 0, from: String::new(), title: String::new(), address: card.address.clone(), text: Laid::default(), picture: Some(wanted(picture, w, h, 12.0, false)) };
                    put(w, h, 6.0, part);
                }
                continue;
            }
            let inner = room - 30.0;
            let short: String = card.text.chars().take(700).collect();
            let laid = lay(&markup::read(&short, &names), text, inner);
            let mut h = 22.0 + laid.h + if card.from.is_empty() { 0.0 } else { 18.0 } + if card.title.is_empty() { 0.0 } else { 22.0 };
            let want = picture.map(|picture| {
                let (w, high) = fitted(picture, inner, 220.0);
                h += high + 10.0;
                wanted(picture, w, high, 8.0, false)
            });
            let title = text.fit(&card.title, Style::ui(14.0, 600), inner);
            put(room, h, 6.0, Part::Card { color: card.color, from: card.from.clone(), title, address: card.address.clone(), text: laid, picture: want });
        }
        if message.state == State::Stuck {
            put(width, 20.0, 2.0, Part::Problem);
        }
        if !message.marks.is_empty() {
            let (mut x, mut line) = (0.0, y + 6.0);
            for (i, mark) in message.marks.iter().enumerate() {
                let w = 36.0 + text.width(&mark.count.to_string(), Style::ui(12.0, 600));
                if x > 0.0 && x + w > width {
                    (x, line) = (0.0, line + 30.0);
                }
                parts.push((Rect::new(x, line, w, 26.0), Part::Mark(i)));
                x += w + 5.0;
            }
            y = line + 26.0;
        }
        Self { h: y, parts }
    }
}

impl Talking {
    pub fn open(&mut self, world: &World, channel: Id, way: f32) {
        let read = world.reads.get(&channel).copied().unwrap_or_default();
        let is_new = world.channel(channel).is_some_and(|channel| world.unread(channel) != (false, 0));
        *self = Self {
            channel,
            enter: Spring { x: 0.0, v: 0.0, to: 1.0 },
            first_new: if is_new { read.last } else { Id(u64::MAX) },
            is_loading: self.channel == channel && self.is_loading,
            sending: std::mem::take(&mut self.sending),
            pop: (Id::NONE, String::new(), Spring::at(1.0)),
            way,
            ..Default::default()
        };
    }

    /// Lays this message out again, or all of them.
    pub fn stale(&mut self, message: Option<Id>) {
        match message {
            Some(id) => _ = self.bodies.remove(&id.0),
            None => self.bodies.clear(),
        }
        self.is_arranged = false;
    }

    /// Lets a reaction to a message pop up.
    pub fn pop(&mut self, message: Id, mark: &Mark) {
        self.pop = (message, format!("{}{}", mark.emoji, mark.id), Spring { x: 0.3, v: 0.0, to: 1.0 });
    }

    /// Something new is at the end.
    pub fn arrived(&mut self) {
        self.newest = Some((0, Spring { x: 0.0, v: 0.0, to: 1.0 }));
        self.is_arranged = false;
    }

    pub fn is_at_end(&self) -> bool {
        self.scroll.goal() < 40.0
    }

    pub fn to_end(&mut self) {
        self.scroll.go(0.0);
    }

    pub fn wheel(&mut self, by: f32, h: f32) {
        self.scroll.wheel(-by, self.most(h));
    }

    fn most(&self, h: f32) -> f32 {
        (self.whole - h).max(0.0)
    }

    fn arrange(&mut self, world: &World, channel: &Channel, text: &mut Text, width: f32) {
        if self.width != width {
            self.bodies.clear();
        } else if self.is_arranged {
            return;
        }
        (self.width, self.is_arranged) = (width, true);
        let before = self.whole;
        let (now, mut y) = (crate::model::now(), 12.0);
        self.places.clear();
        let Some(talk) = world.talks.get(&self.channel) else {
            self.whole = 0.0;
            return;
        };
        if talk.is_whole && !self.is_loading {
            y += START;
        }
        let (mut last, mut day, mut is_new_seen): (Option<(Id, u64)>, i64, bool) = (None, 0, false);
        for message in &talk.messages {
            let key = key(message);
            let body = self.bodies.entry(key).or_insert_with(|| Body::new(world, message, text, width - LEFT - RIGHT));
            let at = if message.id == Id::NONE { now } else { message.id.time() };
            let own_day = time::day(at);
            let is_first_new = !is_new_seen && message.id > self.first_new && message.from != world.me;
            is_new_seen |= is_first_new;
            let is_together = last.is_some_and(|(who, when)| who == message.from && at.saturating_sub(when) < TOGETHER) && own_day == day;
            let is_head = !message.is_note && (!is_together || message.answers.is_some() || is_first_new);
            let day_name = (own_day != day).then(|| time::date(at, now));
            let h = body.h + 4.0 + if is_head { HEAD + ABOVE } else if message.is_note { 8.0 } else { 0.0 } + if day_name.is_some() { DAY } else { 0.0 } + if is_first_new && day_name.is_none() { 18.0 } else { 0.0 };
            self.places.push(Place { key, y, h, is_head, day: day_name, is_first_new });
            y += h;
            last = (!message.is_note).then_some((message.from, at));
            day = own_day;
        }
        let _ = channel;
        self.whole = y + 14.0;
        let known: HashSet<u64> = self.places.iter().map(|place| place.key).collect();
        self.bodies.retain(|key, _| known.contains(key));
        if let Some((newest, _)) = self.newest.as_mut().filter(|(newest, _)| *newest == 0) {
            let grown = self.whole - before;
            *newest = self.places.last().map_or(0, |place| place.key);
            if self.is_at_end() {
                self.push.x += grown;
                self.push.v = 0.0;
            } else {
                self.scroll.go(self.scroll.goal() + grown);
                self.scroll.arrive();
            }
        }
    }

    /// Draws the conversation and returns true if older messages are wanted.
    pub fn draw(&mut self, b: &mut Brush, world: &World, area: Rect) -> bool {
        let Some(channel) = world.channel(self.channel) else { return false };
        self.arrange(world, channel, b.text, area.w);
        b.moving |= self.scroll.step(b.dt, self.most(area.h)) | self.push.step(b.dt, 0.34, 0.9) | self.enter.step(b.dt, 0.3, 1.0) | self.pop.2.step(b.dt, 0.36, 0.48);
        if let Some((_, there)) = &mut self.newest {
            b.moving |= there.step(b.dt, 0.34, 0.8);
        }
        let talk = world.talks.get(&self.channel);
        let base = area.bottom() - self.whole.max(0.0) + self.scroll.x() + self.push.x + (1.0 - self.enter.x) * 22.0 * self.way;
        let is_empty = talk.is_none_or(|talk| talk.messages.is_empty());
        b.inside(area, |b| {
            if is_empty && self.is_loading {
                b.middle("Loading", Style::ui(13.0, 450), area.centre(), theme::faint().fade(self.enter.x));
                return;
            }
            if talk.is_some_and(|talk| talk.is_whole) && !self.is_loading {
                self.start(b, world, channel, area.x + 16.0, base + 12.0, area.w - 32.0);
            }
            let Some(talk) = talk else { return };
            for (i, (place, message)) in self.places.iter().zip(&talk.messages).enumerate() {
                let y = base + place.y;
                if y + place.h > area.y && y < area.bottom() {
                    self.message(b, world, i, place, message, Rect::new(area.x, y, area.w, place.h));
                }
            }
            if self.enter.x < 1.0 {
                b.c.fill(area, 0.0, theme::sheet().fade(1.0 - self.enter.x));
            }
        });
        if !self.is_at_end() {
            let (x, y) = (area.centre().0, area.bottom() - 26.0);
            let pill = Rect::around(x, y, 128.0, 30.0);
            b.c.shadow(pill, 15.0, 12.0, theme::shadow(34));
            b.c.fill(pill, 15.0, if b.is_over(&Hot::Newest) { theme::raised().towards(theme::ink(), 0.06) } else { theme::raised() });
            b.middle("\u{E74B}", Style::icon(10.0), (pill.x + 20.0, y), theme::muted());
            b.say("Newest", Style::ui(12.5, 550), (pill.x + 38.0, y - 0.5), theme::ink());
            b.hot.push((pill, Hot::Newest));
        }
        !self.is_loading && talk.is_none_or(|talk| !talk.is_whole) && base > area.y - 400.0
    }

    /// What stands above the first message ever.
    fn start(&self, b: &mut Brush, world: &World, channel: &Channel, x: f32, y: f32, width: f32) {
        let title = world.title(channel);
        let middle = (x + 34.0, y + 38.0);
        match crate::beside::whose(channel).and_then(|who| Some((who, world.people.get(&who)?))) {
            Some((who, person)) => b.face(who, person, middle.0, middle.1, 68.0, 1.0),
            None if channel.server == Id::NONE => b.crowd(channel.id, &title, &channel.picture, middle.0, middle.1, 68.0, 1.0),
            None => {
                b.c.fill(Rect::around(middle.0, middle.1, 68.0, 68.0), 34.0, theme::hover());
                b.middle("#", Style::ui(38.0, 500), (middle.0, middle.1 - 2.0), theme::ink());
            }
        }
        b.fit(&title, Style::ui(26.0, 700), (x, y + 96.0), width, theme::ink());
        b.fit("This is where it all began.", Style::ui(15.0, 400), (x, y + 124.0), width, theme::muted());
    }

    fn message(&self, b: &mut Brush, world: &World, i: usize, place: &Place, message: &Message, mut row: Rect) {
        // An own message flies up out of the field it was written in.
        let coming = self.newest.as_ref().filter(|(newest, _)| *newest == place.key).map_or(1.0, |(_, there)| there.x);
        let is_own = message.from == world.me;
        row.y += (1.0 - coming) * if is_own { 54.0 } else { 14.0 };
        let full = row;
        if let Some(day) = &place.day {
            let (y, color) = (row.y + DAY / 2.0, if place.is_first_new { theme::danger() } else { edge() });
            let style = Style::ui(11.5, 600);
            let w = b.text.width(day, style) + 24.0;
            b.c.fill(Rect::new(row.x + 16.0, y - 0.5, (row.w - w) / 2.0 - 16.0, 1.0), 0.0, color);
            b.c.fill(Rect::new(row.centre().0 + w / 2.0, y - 0.5, (row.w - w) / 2.0 - 16.0, 1.0), 0.0, color);
            b.middle(day, style, (row.centre().0, y - 0.5), theme::muted());
            (row.y, row.h) = (row.y + DAY, row.h - DAY);
        }
        if place.is_first_new && place.day.is_none() {
            b.c.fill(Rect::new(row.x + 16.0, row.y + 9.0, row.w - 84.0, 1.0), 0.0, theme::danger());
            b.say("New", Style::ui(11.5, 650), (row.right() - 58.0, row.y + 8.5), theme::danger());
            (row.y, row.h) = (row.y + 18.0, row.h - 18.0);
        }
        let is_under = self.under == Some(i);
        b.hot.push((row, Hot::Row(i)));
        let back = Rect::new(row.x, row.y + if place.is_head { ABOVE - 4.0 } else { 0.0 }, row.w, row.h - if place.is_head { ABOVE - 4.0 } else { 0.0 });
        if message.calls_me {
            b.c.fill(back, 0.0, theme::tint(0.1));
            b.c.fill(Rect { w: 2.0, ..back }, 0.0, theme::accent());
        } else if is_under {
            b.c.fill(back, 0.0, theme::shade(6));
        }
        let (x, mut y) = (row.x + LEFT, row.y + 2.0);
        let at = if message.id == Id::NONE { crate::model::now() } else { message.id.time() };
        let fade = match message.state {
            State::There => 1.0,
            _ => 0.5,
        };
        if message.is_note {
            y += 4.0;
            b.middle("\u{E76C}", Style::icon(9.0), (row.x + LEFT - 20.0, y + 10.5), theme::faint());
        } else if place.is_head {
            y += ABOVE;
            let person = Person { name: message.name.clone(), picture: message.picture.clone(), ..Default::default() };
            b.face(message.from, &person, row.x + 16.0 + FACE / 2.0, y + FACE / 2.0 + 1.0, FACE, fade);
            let w = b.fit(&message.name, NAME, (x, y + 9.0), row.w - LEFT - 150.0, theme::ink().fade(fade));
            let mut left = x + w + 8.0;
            if world.people.get(&message.from).is_some_and(|person| person.is_bot) {
                b.c.fill(Rect::new(left, y + 2.0, 30.0, 15.0), 5.0, theme::tint(0.2));
                b.middle("Bot", Style::ui(10.5, 600), (left + 15.0, y + 9.0), theme::accent());
                left += 38.0;
            }
            b.say(&time::clock(at), SMALL, (left, y + 9.5), theme::faint());
            y += HEAD;
        } else if is_under {
            b.middle(&time::clock(at), Style::ui(10.5, 400), (row.x + 16.0 + FACE / 2.0, y + 10.5), theme::faint());
        }
        if let Some(body) = self.bodies.get(&place.key) {
            for (area, part) in &body.parts {
                self.part(b, i, message, Rect { x: x + area.x, y: y + area.y, ..*area }, part, fade);
            }
        }
        if coming < 1.0 {
            b.c.fill(full, 0.0, theme::sheet().fade((1.0 - coming) * if is_own { 0.7 } else { 1.0 }));
        }
        if is_under && message.state == State::There && !message.is_note {
            self.actions(b, i, (row.right() - 24.0, back.y));
        }
    }

    fn actions(&self, b: &mut Brush, i: usize, (right, y): (f32, f32)) {
        let pill = Rect::new(right - ACTIONS, y - 14.0, ACTIONS, 32.0);
        b.c.shadow(pill, 8.0, 10.0, theme::shadow(20));
        b.c.fill(pill, 8.0, theme::raised());
        b.c.stroke(pill, 8.0, 1.0, edge());
        for (at, (glyph, hot)) in [("\u{E76E}", Hot::React(i)), ("\u{E97A}", Hot::Answer(i)), ("\u{E712}", Hot::More(i))].into_iter().enumerate() {
            b.button(pill.x + 18.0 + at as f32 * 31.0, pill.centre().1, glyph, 13.5, hot);
        }
    }

    fn part(&self, b: &mut Brush, i: usize, message: &Message, area: Rect, part: &Part, fade: f32) {
        match part {
            Part::Answer(who, what) => {
                let y = area.y + 8.5;
                b.c.fill(Rect::new(area.x, y - 6.0, 2.5, 13.0), 1.25, theme::faint());
                let w = b.fit(who, Style::ui(12.5, 600), (area.x + 10.0, y), area.w * 0.4, theme::muted());
                b.fit(what, Style::ui(12.5, 400), (area.x + 17.0 + w, y), area.w - 24.0 - w, theme::muted());
            }
            Part::Text(laid) => self.text(b, laid, (area.x, area.y), i, message, fade),
            Part::Picture { file, .. } if message.files[*file].name.starts_with("SPOILER_") && !self.uncovered.contains(&message.id) => {
                b.c.fill(area, 12.0, theme::faint());
                b.middle("Hidden. Click to see it.", Style::ui(12.5, 550), area.centre(), theme::sheet());
                b.hot.push((area, Hot::Uncover(i)));
            }
            Part::Picture { want, file, is_film } => {
                let there = b.picture(want, area.x, area.y, fade);
                if there < 1.0 {
                    b.c.fill(area, 12.0, theme::hover().fade(1.0 - there));
                }
                if *is_film {
                    let (x, y) = area.centre();
                    b.c.fill(Rect::around(x, y, 48.0, 48.0), 24.0, kit::rgba(0x000000, 150));
                    b.middle("\u{E768}", Style::icon(18.0), (x + 1.5, y), theme::WHITE);
                }
                self.progress(b, message, area.centre());
                b.hot.push((area, Hot::File(i, *file)));
            }
            Part::File(at) => {
                let (file, hot) = (&message.files[*at], Hot::File(i, *at));
                b.c.fill(area, 8.0, if b.is_over(&hot) { theme::press() } else { theme::side() });
                b.c.stroke(area, 8.0, 1.0, edge());
                b.middle("\u{E7C3}", Style::icon(20.0), (area.x + 26.0, area.centre().1), theme::accent());
                b.fit(&file.name, Style::ui(13.5, 550), (area.x + 48.0, area.y + 19.0), area.w - 92.0, theme::ink().fade(fade));
                b.say(&weight(file.size), SMALL, (area.x + 48.0, area.y + 36.5), theme::muted());
                if message.state == State::There {
                    b.middle("\u{E896}", Style::icon(14.0), (area.right() - 24.0, area.centre().1), theme::muted());
                }
                self.progress(b, message, (area.right() - 24.0, area.centre().1));
                b.hot.push((area, hot));
            }
            Part::Card { color, from, title, address, text, picture } => {
                let goal = (!address.is_empty()).then(|| Hot::Goal(Goal::Address(address.clone())));
                let is_bare = title.is_empty() && from.is_empty() && text.runs.is_empty();
                let mut y = area.y;
                let mut x = area.x;
                if !is_bare {
                    b.c.fill(area, 8.0, theme::side());
                    b.c.stroke(area, 8.0, 1.0, edge());
                    let color = if *color == 0 { theme::faint() } else { rgb(*color) };
                    b.c.fill(Rect::new(area.x + 6.0, area.y + 9.0, 3.0, area.h - 18.0), 1.5, color);
                    (x, y) = (x + 18.0, y + 11.0);
                    if !from.is_empty() {
                        b.fit(from, SMALL, (x, y + 7.0), area.w - 30.0, theme::muted());
                        y += 18.0;
                    }
                    if !title.is_empty() {
                        let w = b.say(title, Style::ui(14.0, 600), (x, y + 10.0), if goal.is_some() { theme::accent() } else { theme::ink() });
                        b.hot.extend(goal.clone().map(|goal| (Rect::new(x, y, w, 20.0), goal)));
                        y += 22.0;
                    }
                    self.text(b, text, (x, y), i, message, 1.0);
                    y += text.h + 10.0;
                }
                if let Some(want) = picture {
                    let scale = b.c.scale;
                    let area = Rect::new(x, y, want.w as f32 / scale, want.h as f32 / scale);
                    let there = b.picture(want, x, y, 1.0);
                    if there < 1.0 {
                        b.c.fill(area, 8.0, theme::hover().fade(1.0 - there));
                    }
                    b.hot.extend(goal.map(|goal| (area, goal)));
                }
            }
            Part::Mark(at) => {
                let (mark, hot) = (&message.marks[*at], Hot::Mark(i, *at));
                let is_over = b.is_over(&hot);
                let is_new = self.pop.0 == message.id && self.pop.1 == format!("{}{}", mark.emoji, mark.id);
                let grow = if is_new { self.pop.2.x } else { 1.0 };
                let pill = grow.min(1.0 + (grow - 1.0) * 0.4) * b.give(&hot);
                b.c.fill(Rect::around(area.centre().0, area.centre().1, area.w * pill, area.h * pill), 13.0 * pill, if mark.is_mine { theme::tint(if is_over { 0.28 } else { 0.2 }) } else if is_over { theme::press() } else { theme::hover() });
                b.letter(&emoji(&mark.emoji, mark.id, 17.0), Rect::new(area.x + 8.0, area.y + 4.5, 17.0, 17.0), grow * b.give(&hot));
                b.say(&mark.count.to_string(), Style::ui(12.0, 600), (area.x + 28.0, area.centre().1 - 0.5), if mark.is_mine { theme::accent() } else { theme::muted() });
                b.hot.push((area, hot));
            }
            Part::Problem => {
                let w = b.say("Not sent. Click to try again.", Style::ui(12.5, 500), (area.x, area.centre().1), theme::danger());
                b.hot.push((Rect { w, ..area }, Hot::Again(i)));
            }
        }
    }

    fn progress(&self, b: &mut Brush, message: &Message, (x, y): (f32, f32)) {
        if message.state == State::Leaving {
            let part = self.sending.get(&message.token).copied().unwrap_or(0.0);
            b.c.fill(Rect::around(x, y, 34.0, 34.0), 17.0, theme::raised());
            b.c.ring(x, y, 11.0, 3.0, 1.0, theme::hover());
            b.c.ring(x, y, 11.0, 3.0, part.max(0.03), theme::accent());
        }
    }

    fn text(&self, b: &mut Brush, laid: &Laid, (x, y): (f32, f32), i: usize, message: &Message, fade: f32) {
        for code in &laid.codes {
            let area = Rect { x: x + code.x, y: y + code.y, ..*code };
            b.c.fill(area, 8.0, theme::side());
            b.c.stroke(area, 8.0, 1.0, edge());
        }
        laid.quotes.iter().for_each(|quote| b.c.fill(Rect { x: x + quote.x, y: y + quote.y + 1.0, h: quote.h - 2.0, ..*quote }, 1.5, theme::faint()));
        let is_covered = !self.uncovered.contains(&message.id);
        for run in &laid.runs {
            let area = Rect { x: x + run.area.x, y: y + run.area.y, ..run.area };
            let (text, style, look) = match &run.what {
                What::Emoji(want) => {
                    b.picture(want, area.x, area.y, fade);
                    continue;
                }
                What::Text(text, style, look) => (text, *style, *look),
            };
            let middle = area.centre().1;
            if look.covered && is_covered {
                b.c.fill(Rect::new(area.x - 1.0, middle - 9.0, area.w + 2.0, 18.0), 5.0, theme::faint());
                b.hot.push((area, Hot::Uncover(i)));
                continue;
            }
            if look.covered {
                b.c.fill(Rect::new(area.x - 1.0, middle - 9.0, area.w + 2.0, 18.0), 5.0, theme::hover());
            }
            if look.code && !laid.codes.iter().any(|code| code.has(run.area.x, run.area.centre().1)) {
                b.c.fill(Rect::new(area.x - 3.0, middle - 9.0, area.w + 6.0, 18.0), 5.0, theme::hover());
            }
            let ink = if message.is_note { theme::muted() } else { theme::ink() };
            let mut color = ink.fade(fade);
            if let Some(goal) = &run.goal {
                let hot = Hot::Goal(goal.clone());
                color = theme::accent();
                let is_name = !matches!(goal, Goal::Address(_));
                if is_name {
                    let w = b.text.width(text.trim_end(), style);
                    b.c.fill(Rect::new(area.x - 2.0, middle - 9.5, w + 4.0, 19.0), 6.0, theme::tint(0.14));
                } else if b.is_over(&hot) {
                    b.c.fill(Rect::new(area.x, middle + 8.0, area.w, 1.0), 0.0, color);
                }
                b.hot.push((area, hot));
            }
            // The letters of code sit a little higher in their line.
            b.say(text, style, (area.x, middle + if look.code { 0.8 } else { -0.5 }), color);
            if look.under {
                b.c.fill(Rect::new(area.x, middle + 8.0, area.w, 1.0), 0.0, color);
            }
            if look.struck {
                b.c.fill(Rect::new(area.x, middle + 1.0, area.w, 1.0), 0.0, color);
            }
        }
        if message.is_edited {
            if let Some(last) = laid.runs.last() {
                b.say("edited", Style::ui(10.5, 400), (x + last.area.right() + 6.0, y + last.area.centre().1 + 1.0), theme::faint());
            }
        }
    }

    pub fn uncover(&mut self, message: Id) {
        self.uncovered.insert(message);
    }
}

/// The room for the words above the first message.
const START: f32 = 150.0;
