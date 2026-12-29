//! The servers at the edge, the channels or conversations beside them, and the own account below.

use crate::brush::{edge, Brush, Hot};
use crate::model::{Channel, Folder, Guest, Id, Kind, Presence, Server, World};
use crate::phone::{self, Phone};
use kit::{rgb, theme, Rect, Scroll, Spring, Sprite, Stretch, Style};

/// The bar with the name of the place and the buttons of the window.
pub const TOP: f32 = 28.0;
pub const RAIL: f32 = 73.0;
/// The line with the name of the conversation, below the bar.
pub const HEAD: f32 = 49.0;
/// The card at the bottom, and what stays free below it.
pub const CARD: f32 = 57.0;
pub const FREE: f32 = 7.0;
const FOOT: f32 = CARD + FREE;
const STEP: f32 = 48.0;
const ICON: f32 = 40.0;
const ROUND: f32 = 12.0;
/// The middle of the first button at the edge, and from there to the first server.
const FIRST: f32 = TOP + 24.0;
const SERVERS: f32 = 60.0;
const NAME: f32 = 15.0;

#[derive(Default)]
pub struct Side {
    /// Nothing for the conversations without a server.
    pub server: Id,
    /// Nothing for the friends.
    pub channel: Id,
    /// How wide the list is.
    wide: f32,
    rail: Scroll,
    list: Scroll,
    /// The marks beside the open server and behind the open channel.
    server_mark: Stretch,
    channel_mark: Stretch,
    is_placed: bool,
    enter: Spring,
    /// The name of the server under the pointer, where it is, and how much of it is seen.
    label: ((String, f32), Spring),
    /// The pointer over the servers makes those near it larger, like the Dock.
    swell: Spring,
    near: f32,
    /// Seconds since the servers came up one after the other.
    risen: Option<f32>,
    /// From where a list comes in: 1 from below, -1 from above.
    way: f32,
    /// Folders that were opened or closed here, and how far they are open.
    folders: Vec<(u64, Spring)>,
    /// The program's own mark.
    mark: Option<Sprite>,
    pub is_online: bool,
    pub was_online: bool,
    /// How much more room the card at the bottom takes during a call.
    more: f32,
    /// What this account says about itself.
    pub words: String,
}

/// How much larger the server right under the pointer is.
const SWELL: f32 = 0.24;
/// How far it pushes the others away.
const PUSH: f32 = 7.0;
/// How long all servers take to come up.
const RISING: f32 = 0.9;

/// Comes up quickly and goes a little too far first.
fn rise(at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.4 * at * at * at + 1.4 * at * at
}

/// What stands at the edge.
enum Stop<'a> {
    /// How much of it is there: a folder lets its servers out.
    Server(&'a Server, f32),
    /// How far it is open.
    Folder(&'a Folder, f32),
}

/// A line of the list.
enum Row<'a> {
    Friends,
    Line,
    Title,
    One(&'a Channel),
    /// Somebody in the call of the channel above.
    Guest(Id, Guest),
}

impl Row<'_> {
    fn height(&self) -> f32 {
        match self {
            Self::Friends => 44.0,
            Self::Line => 15.0,
            Self::Title => 34.0,
            Self::Guest(..) => 30.0,
            Self::One(channel) => match channel.kind {
                Kind::Heading => 36.0,
                Kind::Direct | Kind::Crowd => 44.0,
                _ => 34.0,
            },
        }
    }
}

impl Side {
    pub fn open(&mut self, server: Id, channel: Id, way: f32) {
        if self.server != server {
            (self.server, self.way) = (server, way);
            self.list = Scroll::default();
            self.enter = Spring { x: 0.0, v: 0.0, to: 1.0 };
            self.is_placed = false;
        }
        self.channel = channel;
    }

    /// Sets how wide the list is in a window that is `w` wide, and returns where it ends.
    pub fn fit(&mut self, w: f32) -> f32 {
        self.wide = (w * 0.277).clamp(232.0, 356.0).round();
        self.end()
    }

    pub fn end(&self) -> f32 {
        RAIL + self.wide
    }

    pub fn list<'a>(&self, world: &'a World) -> Vec<&'a Channel> {
        match world.server(self.server) {
            Some(server) => server.listed(world.me),
            None => world.chats.iter().filter(|chat| chat.is_talk()).collect(),
        }
    }

    fn rows<'a>(&self, world: &'a World) -> Vec<Row<'a>> {
        let above = if self.server == Id::NONE { vec![Row::Friends, Row::Line, Row::Title] } else { Vec::new() };
        let below = |channel: &Channel| if channel.kind == Kind::Voice { world.guests(channel.id) } else { Vec::new() };
        let list = self.list(world).into_iter().flat_map(|channel| std::iter::once(Row::One(channel)).chain(below(channel).into_iter().map(|(who, guest)| Row::Guest(who, guest))));
        above.into_iter().chain(list).collect()
    }

    pub fn arrive(&mut self) {
        self.risen = Some(0.0);
    }

    /// Opens or closes a folder.
    pub fn toggle(&mut self, folder: u64) {
        match self.folders.iter_mut().find(|(id, _)| *id == folder) {
            Some((_, open)) => open.to = 1.0 - open.to,
            None => self.folders.push((folder, Spring { x: 0.0, v: 0.0, to: 1.0 })),
        }
    }

    /// The pointer is somewhere, or has left. Returns true if something has to move.
    pub fn point(&mut self, (x, y): (f32, f32), h: f32) -> bool {
        let is_near = (0.0..RAIL).contains(&x) && (TOP..h - self.foot()).contains(&y);
        let before = (self.swell.to, self.near);
        self.swell.to = is_near as u8 as f32;
        if is_near {
            self.near = y;
        }
        before != (self.swell.to, self.near)
    }

    /// How large a server is that stands at `y`, as the `i`th.
    fn grow(&self, y: f32, i: usize) -> f32 {
        let far = ((y - self.near) / (STEP * 1.7)).abs().min(1.0);
        let swell = 1.0 + SWELL * self.swell.x * (0.5 + 0.5 * (far * std::f32::consts::PI).cos());
        self.risen.map_or(swell, |at| swell * rise((at - i.min(10) as f32 * 0.035) / 0.45))
    }

    /// Where a server is drawn that belongs to `y`.
    fn pushed(&self, y: f32) -> f32 {
        y + PUSH * self.swell.x * ((y - self.near) / STEP).clamp(-1.0, 1.0)
    }

    /// Everything at the edge with its place below the first server, and how high all of it is.
    fn stops<'a>(&self, world: &'a World) -> (Vec<(f32, Stop<'a>)>, f32) {
        let (mut stops, mut y, mut last) = (Vec::new(), 0.0, None);
        for server in &world.servers {
            let Some(folder) = world.folders.iter().find(|folder| folder.servers.contains(&server.id)) else {
                stops.push((y, Stop::Server(server, 1.0)));
                y += STEP;
                continue;
            };
            let open = self.folders.iter().find(|(id, _)| *id == folder.id).map_or(0.0, |(_, open)| open.x.max(0.0));
            if last != Some(folder.id) {
                last = Some(folder.id);
                stops.push((y, Stop::Folder(folder, open)));
                y += STEP;
            }
            if open > 0.0 {
                stops.push((y, Stop::Server(server, open)));
                y += STEP * open;
            }
        }
        (stops, y)
    }

    fn rail_most(&self, world: &World, h: f32) -> f32 {
        (FIRST + SERVERS + self.stops(world).1 - STEP / 2.0 + 10.0 - (h - self.foot())).max(0.0)
    }

    pub fn wheel(&mut self, x: f32, by: f32, world: &World, h: f32) {
        if x < RAIL {
            self.rail.wheel(by, self.rail_most(world, h));
        } else {
            let most = self.most(&self.rows(world), h);
            self.list.wheel(by, most);
        }
    }

    /// What the card at the bottom takes.
    fn foot(&self) -> f32 {
        FOOT + self.more
    }

    fn most(&self, rows: &[Row], h: f32) -> f32 {
        (rows.iter().map(Row::height).sum::<f32>() + 18.0 - (h - TOP - HEAD - self.foot())).max(0.0)
    }

    pub fn draw(&mut self, b: &mut Brush, world: &World, phone: &mut Phone, h: f32) {
        self.more = phone.step(b);
        self.channels(b, world, h);
        self.servers(b, world, h);
    }

    /// What lies over the list and the conversation: the own account, and the name of what is under the pointer.
    pub fn above(&mut self, b: &mut Brush, world: &World, phone: &Phone, h: f32) {
        self.card(b, world, phone, h);
        self.name(b);
    }

    fn servers(&mut self, b: &mut Brush, world: &World, h: f32) {
        for (_, open) in &mut self.folders {
            b.moving |= open.step(b.dt, 0.32, if open.to > 0.0 { 0.78 } else { 1.0 });
        }
        b.moving |= self.rail.step(b.dt, self.rail_most(world, h)) | self.swell.step(b.dt, 0.24, 1.0);
        if let Some(at) = &mut self.risen {
            *at += b.dt;
            b.moving = true;
            self.risen = self.risen.filter(|at| *at < RISING);
        }
        let begin = FIRST - self.rail.x();
        let area = Rect::new(0.0, TOP, RAIL - 1.0, h - TOP - self.foot());
        let sprite = self.mark.take().or_else(|| kit::icon::of_program(&std::env::current_exe().ok()?.to_string_lossy(), 96));
        let mut pointed = None;
        b.inside(area, |b| {
            let mut mark = self.first(b, world, begin, sprite.as_ref());
            let (stops, _) = self.stops(world);
            // What lies behind an open folder.
            for (y, stop) in &stops {
                if let Stop::Folder(folder, open) = stop {
                    let count = world.servers.iter().filter(|server| folder.servers.contains(&server.id)).count() as f32;
                    let (from, to) = (self.pushed(begin + SERVERS + y), self.pushed(begin + SERVERS + y + count * STEP * open));
                    b.c.fill(Rect::new((RAIL - ICON) / 2.0, from - ICON / 2.0, ICON, to - from + ICON), ROUND, theme::hover().fade(open.min(1.0)));
                }
            }
            for (i, (y, stop)) in stops.iter().enumerate() {
                let own = begin + SERVERS + y;
                let y = self.pushed(own);
                let (is_open, name, hot) = match stop {
                    Stop::Server(server, _) => (self.server == server.id, &server.name, Hot::Server(server.id)),
                    Stop::Folder(folder, open) => (*open < 0.5 && folder.servers.contains(&self.server), &folder.name, Hot::Folder(folder.id)),
                };
                if is_open {
                    mark = Some(y);
                }
                if y < area.y - ICON || y > area.bottom() + ICON {
                    continue;
                }
                let grow = self.grow(own, i + 1) * b.give(&hot);
                match stop {
                    Stop::Server(server, there) => self.server(b, world, server, y, grow * there.min(1.0)),
                    Stop::Folder(folder, open) => self.folder(b, world, folder, y, grow, *open),
                }
                if b.is_over(&hot) && !name.is_empty() {
                    pointed = Some((name.clone(), y));
                }
                b.hot.push((Rect::around(RAIL / 2.0, y, ICON, ICON), hot));
            }
            if let Some(y) = mark {
                self.server_mark.go(y - 18.0, y + 18.0);
                b.moving |= self.server_mark.step(b.dt);
                let (low, high) = (self.server_mark.low.x, self.server_mark.high.x);
                b.c.fill(Rect::new(-4.0, low, 8.0, high - low), 4.0, theme::accent());
            }
        });
        (self.mark, self.label.1.to) = (sprite, pointed.is_some() as u8 as f32);
        if let Some(pointed) = pointed {
            self.label.0 = pointed;
        }
    }

    /// The button for the conversations without a server. Returns its place if it is the open one.
    fn first(&self, b: &mut Brush, world: &World, begin: f32, sprite: Option<&Sprite>) -> Option<f32> {
        let (x, top) = (RAIL / 2.0, self.pushed(begin));
        let is_home = self.server == Id::NONE;
        let side = ICON * self.grow(begin, 0) * b.give(&Hot::Chats);
        let area = Rect::around(x, top, side, side);
        match sprite {
            Some(sprite) => b.c.sprite(sprite, area, 1.0),
            None => {
                b.c.fill(area, ROUND, if is_home { theme::accent() } else { theme::hover() });
                b.middle("\u{E8BD}", Style::icon(17.0), (x, top), if is_home { theme::WHITE } else { theme::ink() });
            }
        }
        let calls: u32 = world.chats.iter().map(|chat| world.unread(chat)).map(|(new, calls)| calls.max(new as u32)).sum();
        self.news(b, (false, calls), top, is_home);
        b.hot.push((Rect::around(x, top, ICON, ICON), Hot::Chats));
        b.c.fill(Rect::around(x, self.pushed(begin + SERVERS / 2.0), 30.0, 1.0), 0.0, edge());
        is_home.then_some(top)
    }

    fn server(&self, b: &mut Brush, world: &World, server: &Server, y: f32, grow: f32) {
        if grow > 0.02 {
            b.emblem(server.id, &server.name, &server.picture, Rect::around(RAIL / 2.0, y, ICON, ICON), ROUND, grow);
        }
        if grow > 0.7 {
            self.news(b, world.server_unread(server), y, self.server == server.id);
        }
    }

    /// Closed it shows the servers in it, open the mark of a folder.
    fn folder(&self, b: &mut Brush, world: &World, folder: &Folder, y: f32, grow: f32, open: f32) {
        let (x, open) = (RAIL / 2.0, open.min(1.0));
        let color = folder.color.map_or(theme::accent(), rgb);
        let inside = || folder.servers.iter().filter_map(|id| world.server(*id));
        if open < 1.0 {
            b.c.fill(Rect::around(x, y, ICON * grow, ICON * grow), ROUND * grow, color.fade(0.16 * (1.0 - open)));
            for (i, server) in inside().take(4).enumerate() {
                let at = |side: usize| (side as f32 * 17.0 - 8.5) * grow;
                b.emblem(server.id, &server.name, &server.picture, Rect::around(x + at(i % 2), y + at(i / 2), 15.0, 15.0), 5.0, grow * (1.0 - open));
            }
        }
        if open > 0.02 {
            // Whole steps, since every size of a letter is drawn once and kept.
            b.middle("\u{E8B7}", Style::icon((34.0 * grow * open).round() / 2.0), (x, y), color.fade(open));
        }
        if open < 0.5 && grow > 0.7 {
            let news = inside().map(|server| world.server_unread(server)).fold((false, 0), |(new, calls), (n, c)| (new || n, calls + c));
            self.news(b, news, y, folder.servers.contains(&self.server));
        }
    }

    fn news(&self, b: &mut Brush, (is_new, calls): (bool, u32), y: f32, is_open: bool) {
        if calls > 0 {
            b.count(calls, RAIL / 2.0 + ICON / 2.0 + 5.0, y + ICON / 2.0 - 4.0);
        }
        if is_new && !is_open {
            b.c.fill(Rect::around(0.0, y, 8.0, 8.0), 4.0, theme::ink());
        }
    }

    fn name(&mut self, b: &mut Brush) {
        let ((name, y), there) = &mut self.label;
        b.moving |= there.step(b.dt, 0.16, 1.0);
        if there.x > 0.02 {
            let style = Style::ui(13.5, 600);
            let name = b.text.fit(name, style, 260.0);
            let card = Rect::new(RAIL - 2.0 + there.x * 6.0, *y - 17.0, b.text.width(&name, style) + 24.0, 34.0);
            b.c.shadow(card, 8.0, 14.0, theme::shadow(30).fade(there.x));
            b.c.fill(card, 8.0, theme::raised().fade(there.x));
            b.c.stroke(card, 8.0, 1.0, edge().fade(there.x));
            b.say(&name, style, (card.x + 12.0, *y - 0.5), theme::ink().fade(there.x));
        }
    }

    fn channels(&mut self, b: &mut Brush, world: &World, h: f32) {
        let (left, wide, middle) = (RAIL, self.wide, TOP + HEAD / 2.0);
        b.moving |= self.enter.step(b.dt, 0.3, 1.0);
        let come = if self.enter.to == 0.0 { 1.0 } else { self.enter.x };
        match world.server(self.server) {
            Some(server) => {
                b.fit(&server.name, Style::ui(16.0, 650), (left + 18.0, middle), wide - 70.0, theme::ink().fade(come));
                b.button(self.end() - 26.0, middle, "\u{E721}", 14.0, Hot::Find);
            }
            None => {
                let (give, style) = (b.give(&Hot::Find), Style::ui(14.0, 550));
                let field = Rect::around(left + wide / 2.0, middle, (wide - 18.0) * (0.8 + 0.2 * give), 32.0 * give);
                b.c.fill(field, 8.0, if b.is_over(&Hot::Find) { theme::press() } else { theme::shade(14) });
                b.c.stroke(field, 8.0, 1.0, edge());
                let text = b.text.fit("Find or start a conversation", style, field.w - 16.0);
                b.middle(&text, style, (field.centre().0, middle - 0.5), theme::ink());
                b.hot.push((field, Hot::Find));
            }
        }

        let area = Rect::new(left, TOP + HEAD, wide, h - TOP - HEAD - self.foot());
        let list = self.rows(world);
        b.moving |= self.list.step(b.dt, self.most(&list, h));
        let mut y = area.y + 8.0 - self.list.x() + (1.0 - come) * 18.0 * self.way;
        let mut rows = Vec::new();
        for row in list {
            let place = Rect::new(left + 9.0, y, wide - 18.0, row.height());
            y += place.h;
            let is_open = match &row {
                Row::Friends => self.channel == Id::NONE,
                Row::One(channel) => channel.id == self.channel,
                _ => false,
            };
            if is_open {
                let (low, high) = (place.y + self.list.x(), place.bottom() + self.list.x());
                if self.is_placed {
                    self.channel_mark.go(low, high);
                } else {
                    self.channel_mark.jump(low, high);
                    self.is_placed = true;
                }
            }
            if place.bottom() > area.y && place.y < area.bottom() {
                rows.push((row, place, is_open));
            }
        }
        let is_marked = rows.iter().any(|(.., is_open)| *is_open);
        b.moving |= self.channel_mark.step(b.dt);
        let (low, high) = (self.channel_mark.low.x - self.list.x(), self.channel_mark.high.x - self.list.x());
        b.inside(area, |b| {
            if is_marked {
                b.c.fill(Rect::new(left + 9.0, low + 1.0, wide - 18.0, high - low - 2.0), 8.0, theme::press());
            }
            for (row, place, is_open) in rows {
                let (x, y) = (place.x, place.centre().1);
                match row {
                    Row::Friends => {
                        if b.is_over(&Hot::Friends) && !is_open {
                            b.c.fill(place.inset(1.0), 8.0, theme::hover());
                        }
                        let ink = if is_open { theme::ink() } else { theme::muted() }.fade(come);
                        b.middle("\u{E716}", Style::icon(18.0), (x + 25.0, y), ink);
                        b.say("Friends", Style::ui(NAME, 550), (x + 53.0, y - 0.5), ink);
                        b.hot.push((place, Hot::Friends));
                    }
                    Row::Line => b.c.fill(Rect::new(x + 8.0, y, place.w - 16.0, 1.0), 0.0, edge()),
                    Row::Title => _ = b.say("Direct Messages", Style::ui(13.5, 550), (x + 9.0, y), theme::muted().fade(come)),
                    Row::One(channel) => self.row(b, world, channel, place, come),
                    Row::Guest(who, guest) => {
                        let hot = Hot::Guest(who);
                        if b.is_over(&hot) {
                            b.c.fill(Rect::new(x + 30.0, place.y + 1.0, place.w - 30.0, place.h - 2.0), 8.0, theme::hover());
                        }
                        phone::person(b, world, who, &guest, (x + 47.0, y), 22.0, come);
                        let glyph = if guest.is_deaf { "\u{E74F}" } else if guest.is_muted { "\u{EC54}" } else if guest.is_seen { "\u{E7F4}" } else { "" };
                        let ink = if world.speaking.contains(&who) { theme::ink() } else { theme::muted() };
                        b.fit(world.name(who), Style::ui(13.5, 500), (x + 65.0, y - 0.5), place.w - 65.0 - 30.0, ink.fade(come));
                        b.middle(glyph, Style::icon(12.0), (place.right() - 16.0, y), theme::faint().fade(come));
                        b.hot.push((place, hot));
                    }
                }
            }
        });
    }

    fn row(&self, b: &mut Brush, world: &World, channel: &Channel, row: Rect, come: f32) {
        let y = row.centre().1;
        if channel.kind == Kind::Heading {
            b.fit(&channel.name, Style::ui(13.5, 550), (row.x + 9.0, row.bottom() - 13.0), row.w - 18.0, theme::muted().fade(come));
            return;
        }
        let hot = Hot::Channel(channel.id);
        let is_open = channel.id == self.channel;
        let is_over = b.is_over(&hot) && !is_open;
        if is_over {
            b.c.fill(row.inset(1.0), 8.0, theme::hover());
        }
        let (is_new, calls) = world.unread(channel);
        let is_own = channel.kind == Kind::Voice && world.guests.get(&world.me).is_some_and(|me| me.channel == channel.id);
        let ink = if is_new || is_own || is_open || calls > 0 { theme::ink() } else { theme::muted() }.fade(come);
        let room = if calls > 0 { 36.0 } else if is_new && !is_open { 22.0 } else { 8.0 };
        let name = Style::ui(NAME, if is_new { 650 } else { 500 });
        let glyph = match channel.kind {
            Kind::Direct | Kind::Crowd => {
                let (title, x) = (world.title(channel), row.x + 25.0);
                let below = match (channel.people.as_slice(), channel.kind) {
                    ([one], Kind::Direct) => {
                        let mood = world.mood(*one);
                        b.face(*one, world.people.get(one).unwrap_or(&Default::default()), x, y, 32.0, come);
                        let behind = [Some(theme::sheet()), is_open.then(theme::press), is_over.then(theme::hover)];
                        b.presence(x + 11.0, y + 11.0, 10.0, mood.presence, &behind, come);
                        mood.doing
                    }
                    _ => {
                        b.crowd(channel.id, &title, &channel.picture, x, y, 32.0, come);
                        format!("{} members", channel.people.len() + 1)
                    }
                };
                let lift = if below.is_empty() { 0.5 } else { 8.5 };
                b.fit(&title, name, (row.x + 53.0, y - lift), row.w - 53.0 - room, ink);
                b.fit(&below, Style::ui(12.0, 450), (row.x + 53.0, y + 9.5), row.w - 53.0 - room, theme::muted().fade(come));
                None
            }
            Kind::Voice => Some("\u{E767}"),
            Kind::News => Some("\u{E789}"),
            Kind::Thread => Some("\u{E90A}"),
            _ => Some("#"),
        };
        if let Some(glyph) = glyph {
            let style = if glyph == "#" { Style::ui(18.0, 450) } else { Style::icon(14.0) };
            let row = if channel.kind == Kind::Thread { Rect::new(row.x + 16.0, row.y, row.w - 16.0, row.h) } else { row };
            b.middle(glyph, style, (row.x + 19.0, y - if glyph == "#" { 1.0 } else { 0.0 }), theme::muted().fade(come));
            let limit = if channel.limit > 0 { format!("{} / {}", world.guests(channel.id).len(), channel.limit) } else { String::new() };
            let style = Style::ui(12.0, 500);
            let wide = b.text.width(&limit, style);
            b.say(&limit, style, (row.right() - 10.0 - wide, y), theme::faint().fade(come));
            b.fit(&channel.name, name, (row.x + 36.0, y - 0.5), row.w - 36.0 - room - wide, ink);
        }
        if calls > 0 {
            b.count(calls, row.right() - 9.0, y);
        } else if is_new && !is_open {
            b.c.fill(Rect::around(row.right() - 14.0, y, 8.0, 8.0), 4.0, theme::accent());
        }
        b.hot.push((row, hot));
    }

    /// Whose account this is, on a card across the servers and the list.
    fn card(&mut self, b: &mut Brush, world: &World, phone: &Phone, h: f32) {
        let Some(me) = world.people.get(&world.me) else { return };
        let whole = Rect::new(9.0, h - self.foot(), self.end() - 18.0, CARD + self.more);
        let card = Rect::new(9.0, h - FOOT, whole.w, CARD);
        let (row, y) = (card.inset(5.0), card.centre().1);
        b.c.fill(whole, 8.0, theme::sheet());
        b.c.stroke(whole, 8.0, 1.0, edge());
        phone.line(b, world, whole);
        let is_over = b.is_over(&Hot::Me);
        if is_over {
            b.c.fill(row, 6.0, theme::hover());
        }
        let (state, presence) = match (self.is_online, self.was_online) {
            (true, _) => {
                let own = crate::native::presence();
                let name = crate::book::PRESENCES.iter().find(|(known, _)| *known == own).map_or("Online", |(_, name)| name);
                (if self.words.is_empty() { name } else { &self.words }, own)
            }
            (false, true) => ("Connecting again", Presence::Idle),
            (false, false) => ("Connecting", Presence::Idle),
        };
        b.face(world.me, me, card.x + 27.0, y, 32.0, 1.0);
        b.presence(card.x + 38.0, y + 11.0, 10.0, presence, &[Some(theme::sheet()), is_over.then(theme::hover)], 1.0);
        let wide = card.w - 52.0 - 118.0;
        b.fit(&me.name, Style::ui(NAME, 600), (card.x + 52.0, y - 8.5), wide, theme::ink());
        b.fit(state, Style::ui(12.0, 450), (card.x + 52.0, y + 9.5), wide, theme::muted());
        b.middle("\u{E713}", Style::icon(17.0), (card.right() - 28.0, y), if is_over { theme::ink() } else { theme::muted() });
        b.hot.push((row, Hot::Me));
        phone.knobs(b, card.right() - 80.0, y, 30.0);
    }
}
