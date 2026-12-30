//! The telephone: the call this account is in, the ones that come in, and how both look.

use crate::ask::Hand;
use crate::bell::{self, Bell, Tune};
use crate::brush::{edge, Brush, Hot};
use crate::call::{self, Call, Place, Taste};
use crate::line::Live;
use crate::model::{right, Guest, Id, Kind, World};
use crate::native;
use crate::plugins;
use crate::post::Post;
use crate::side::{HEAD, TOP};
use crate::wire::Entrance;
use kit::popup::{Item, Mark};
use kit::{rgb, theme, Color, Rect, Spring, Style};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;

/// How much higher the card with the own account is during a call.
pub const MORE: f32 = 47.0;
/// How high the people of a call are over their conversation.
const STAGE: f32 = 142.0;
/// What Discord takes if it doesn't say anything else.
const BITS: u32 = 64_000;
const GREEN: u32 = 0x3BA55C;

pub fn green() -> Color {
    rgb(GREEN)
}

pub struct Phone {
    /// The server and the channel of the call.
    at: Option<(Id, Id)>,
    call: Option<Call>,
    number: u32,
    is_there: bool,
    /// What everybody in the call sees, if nobody else can listen.
    digits: Option<String>,
    /// How long a word to Discord and back takes, in milliseconds.
    far: u32,
    /// Discord hasn't said yet that this account is out.
    is_leaving: bool,
    pub taste: Arc<Taste>,
    bell: Option<Bell>,
    /// How much is seen of the card, of the people over a conversation, and of a call that comes in.
    card: Spring,
    stage: Spring,
    banner: Spring,
    /// Whose call the banner shows, also while it goes away.
    caller: Id,
}

impl Phone {
    pub fn new() -> Self {
        Self { at: None, call: None, number: 0, is_there: false, digits: None, far: 0, is_leaving: false, taste: Arc::new(native::taste()), bell: None, card: Spring::at(0.0), stage: Spring::at(0.0), banner: Spring::at(0.0), caller: Id::NONE }
    }

    pub fn channel(&self) -> Id {
        self.at.map_or(Id::NONE, |(_, channel)| channel)
    }

    /// Where this account can be heard.
    pub fn there(&self) -> Id {
        if self.is_there { self.channel() } else { Id::NONE }
    }

    pub fn is_deaf(&self) -> bool {
        self.taste.is_deaf.load(Relaxed)
    }

    /// Who hears nothing doesn't speak either.
    pub fn is_muted(&self) -> bool {
        self.taste.is_muted.load(Relaxed) || self.is_deaf()
    }

    fn speaker(&self) -> String {
        self.taste.devices.lock().unwrap().1.clone()
    }

    fn tell(&self, live: &Live) {
        let (server, channel) = self.at.unwrap_or_default();
        live.call(server, channel, self.is_muted(), self.is_deaf());
    }

    fn drop_call(&mut self) {
        (self.call, self.is_there, self.digits, self.far) = (None, false, None, 0);
        // What still comes from it is about nothing here.
        self.number += 1;
    }

    /// Goes into the call of a channel, or begins one. Returns why not.
    pub fn join(&mut self, world: &World, id: Id, live: &Live, hand: &Hand) -> Result<(), &'static str> {
        let channel = world.channel(id).ok_or("This channel is gone.")?;
        if self.channel() == id {
            return Ok(());
        }
        if !world.may(channel, right::SEE | right::JOIN) {
            return Err("You are not allowed to join this call.");
        }
        self.drop_call();
        (self.at, self.is_leaving) = (Some((channel.server, id)), false);
        self.tell(live);
        let is_first = world.guests(id).is_empty();
        if is_first && matches!(channel.kind, Kind::Direct | Kind::Crowd) {
            hand.ring(id);
        }
        Ok(())
    }

    pub fn hang_up(&mut self, live: &Live) {
        if self.at.take().is_some() {
            self.drop_call();
            self.is_leaving = true;
            self.tell(live);
            bell::once(Tune::Go, self.speaker());
        }
    }

    /// The program ends, or somebody else signs in.
    pub fn is_calling(&self) -> bool {
        self.at.is_some()
    }

    pub fn put_down(&mut self) {
        (self.at, self.bell) = (None, None);
        self.drop_call();
    }

    /// The line is new, and Discord has forgotten where this account was.
    pub fn again(&mut self, live: &Live) {
        if self.at.is_some() {
            self.drop_call();
            self.tell(live);
        }
    }

    /// Discord opened the door to the call.
    pub fn enter(&mut self, world: &World, entrance: Entrance, session: String, post: &Post) {
        let Some((server, channel)) = self.at.filter(|at| at.0 == entrance.guild_id) else { return };
        self.drop_call();
        if entrance.endpoint.is_empty() {
            return;
        }
        let bits = world.channel(channel).map(|channel| channel.bits).filter(|bits| *bits > 0).unwrap_or(BITS);
        let place = Place { number: self.number, server: server.or(channel), channel, me: world.me, session, token: entrance.token, address: format!("wss://{}/?v=8", entrance.endpoint), bits };
        self.call = Some(Call::start(place, self.taste.clone(), post.clone()));
    }

    /// Discord says where this account is now: somebody may have moved it, or thrown it out.
    pub fn moved(&mut self, world: &World, to: Id) {
        if to == Id::NONE {
            if !std::mem::take(&mut self.is_leaving) && self.at.take().is_some() {
                self.drop_call();
            }
        } else if !self.is_leaving && self.channel() != to {
            self.drop_call();
            self.at = world.channel(to).map(|channel| (channel.server, to));
        }
    }

    /// Something happened in the call. Returns what has to be said about it.
    pub fn news(&mut self, world: &mut World, number: u32, news: call::News, live: Option<&Live>) -> Option<String> {
        if number != self.number || self.at.is_none() {
            return None;
        }
        match news {
            call::News::Calling => self.is_there = false,
            call::News::There => {
                if !std::mem::replace(&mut self.is_there, true) {
                    bell::once(Tune::Come, self.speaker());
                }
            }
            call::News::Closed(digits) => self.digits = digits,
            call::News::Far(far) => self.far = far,
            call::News::Speaks(who, true) => _ = world.speaking.insert(who),
            call::News::Speaks(who, false) => _ = world.speaking.remove(&who),
            call::News::Over(why) => {
                world.speaking.clear();
                live.into_iter().for_each(|live| self.hang_up(live));
                return Some(why);
            }
        }
        None
    }

    /// Somebody came into a call or left one.
    pub fn met(&self, world: &World, who: Id, guest: &Guest) {
        let (own, before) = (self.channel(), world.guests.get(&who).map_or(Id::NONE, |guest| guest.channel));
        if who == world.me || own == Id::NONE || !self.is_there || before == guest.channel || self.is_deaf() {
            return;
        }
        if guest.channel == own {
            bell::once(Tune::Come, self.speaker());
        } else if before == own {
            bell::once(Tune::Go, self.speaker());
        }
    }

    /// Rings while somebody calls. Returns true when that begins.
    pub fn listen(&mut self, world: &World) -> bool {
        let caller = world.caller().filter(|channel| *channel != self.channel() && !world.quiet.contains(channel));
        self.banner.to = caller.is_some() as u8 as f32;
        self.caller = caller.unwrap_or(self.caller);
        let begins = caller.is_some() && self.bell.is_none();
        match caller {
            None => self.bell = None,
            Some(_) if begins => self.bell = Some(Bell::ring(self.speaker())),
            Some(_) => {}
        }
        begins
    }

    /// The name of whoever calls right now.
    pub fn caller(&self, world: &World) -> String {
        world.channel(self.caller).map(|channel| world.title(channel)).unwrap_or_default()
    }

    pub fn mute(&mut self, live: Option<&Live>) {
        let is_muted = !self.is_muted();
        self.taste.is_muted.store(is_muted, Relaxed);
        self.taste.is_deaf.store(false, Relaxed);
        self.changed(live);
    }

    pub fn deafen(&mut self, live: Option<&Live>) {
        self.taste.is_deaf.store(!self.is_deaf(), Relaxed);
        self.changed(live);
    }

    fn changed(&self, live: Option<&Live>) {
        native::keep_taste(&self.taste);
        self.call.iter().for_each(Call::changed);
        if self.at.is_some() {
            live.into_iter().for_each(|live| self.tell(live));
        }
    }

    /// What everybody in the call can compare.
    pub fn secret(&self) -> String {
        match &self.digits {
            Some(digits) if !digits.is_empty() => {
                let parts: Vec<&str> = digits.as_bytes().chunks(5).filter_map(|part| std::str::from_utf8(part).ok()).collect();
                format!("Only the people in this call can hear it. They all see {}", parts.join(" "))
            }
            Some(_) => "Only the people in this call can hear it.".into(),
            None if self.is_there => "Locked on the way to Discord. Discord itself could hear this call.".into(),
            None => "The call isn't there yet.".into(),
        }
    }

    /// Whether everything is sent, or only a voice.
    pub fn set_open(&self) {
        self.taste.is_open.fetch_xor(true, Relaxed);
        self.changed(None);
    }

    /// Choices around the microphone or the speakers.
    pub fn choose(&mut self, win: kit::Win, is_microphone: bool) {
        const OPEN: u32 = 1;
        const FIRST: u32 = 100;
        const LOUD: u32 = 10;
        const STEPS: [u32; 7] = [25, 50, 75, 100, 150, 200, 300];
        let devices = if is_microphone { kit::sound::microphones() } else { kit::sound::speakers() };
        let (volume, name) = if is_microphone { (&self.taste.gain, "How loud you are") } else { (&self.taste.volume, "How loud others are") };
        let chosen = {
            let devices = self.taste.devices.lock().unwrap();
            if is_microphone { devices.0.clone() } else { devices.1.clone() }
        };
        let mut items = vec![Item::new(FIRST, "The one Windows uses").mark(Mark::Dot, chosen.is_empty())];
        items.extend(devices.iter().enumerate().map(|(i, (id, name))| Item::new(FIRST + 1 + i as u32, name.as_str()).mark(Mark::Dot, *id == chosen)));
        let now = volume.load(Relaxed);
        items.extend([Item::line(), Item::new(0, name).with(STEPS.iter().enumerate().map(|(i, step)| Item::new(LOUD + i as u32, format!("{step} %")).mark(Mark::Dot, *step == now)).collect())]);
        if is_microphone {
            items.push(Item::new(OPEN, "Always send, for music").mark(Mark::Tick, self.taste.is_open.load(Relaxed)));
        }
        match kit::popup::show(win, kit::window::pointer(), items) {
            Some(OPEN) => _ = self.taste.is_open.fetch_xor(true, Relaxed),
            Some(id) if id >= FIRST => {
                let device = (id - FIRST).checked_sub(1).and_then(|i| devices.get(i as usize)).map(|(id, _)| id.clone()).unwrap_or_default();
                let mut devices = self.taste.devices.lock().unwrap();
                *if is_microphone { &mut devices.0 } else { &mut devices.1 } = device;
            }
            Some(id) if id >= LOUD => volume.store(STEPS[(id - LOUD) as usize], Relaxed),
            _ => return,
        }
        self.changed(None);
    }

    /// How loud somebody is here, and only here.
    pub fn loudness(&self, who: Id) -> Item {
        let now = self.taste.volumes.lock().unwrap().get(&who).map_or(100, |volume| (volume * 100.0).round() as u32);
        Item::new(0, "How loud they are here").glyph("\u{E767}").with(LOUDNESS.iter().enumerate().map(|(i, step)| Item::new(QUIETEST + i as u32, if *step == 0 { "Silent".into() } else { format!("{step} %") }).mark(Mark::Dot, *step == now)).collect())
    }

    /// Takes what was picked from `loudness`.
    pub fn set_loudness(&self, who: Id, picked: u32) {
        let Some(step) = picked.checked_sub(QUIETEST).and_then(|i| LOUDNESS.get(i as usize)) else { return };
        self.taste.volumes.lock().unwrap().insert(who, *step as f32 / 100.0);
        native::keep_loudness(who, *step);
        self.call.iter().for_each(Call::changed);
    }

    /// Moves what moves. Returns how much higher the card at the bottom is.
    pub fn step(&mut self, b: &mut Brush) -> f32 {
        self.card.to = self.at.is_some() as u8 as f32;
        b.moving |= self.card.step(b.dt, 0.34, 0.86) | self.banner.step(b.dt, 0.4, 0.8);
        self.card.x.max(0.0) * MORE
    }

    /// The line above the own account during a call. `card` is the whole card.
    pub fn line(&self, b: &mut Brush, world: &World, card: Rect) {
        let there = self.card.x.clamp(0.0, 1.0);
        if there < 0.02 {
            return;
        }
        let y = card.y + MORE / 2.0 + 1.0;
        let (word, ink) = match (self.is_there, &self.digits) {
            (true, _) => ("Connected", green()),
            (false, _) => ("Connecting", rgb(0xF0A732)),
        };
        b.inside(Rect { h: self.card.x * MORE, ..card }, |b| {
            let lock = Rect::around(card.x + 27.0, y, 32.0, 32.0);
            b.knob(lock, if self.digits.is_some() { "\u{E72E}" } else { "\u{E785}" }, 15.0, false, Hot::Secret);
            let title = world.channel(self.channel()).map(|channel| match world.server(channel.server) {
                Some(server) => format!("{}, {}", channel.name, server.name),
                None => world.title(channel),
            });
            let far = if self.is_there && self.far > 0 { format!("{word}, {} ms", self.far) } else { word.into() };
            let wide = card.w - 104.0;
            b.fit(&far, Style::ui(13.5, 600), (card.x + 52.0, y - 8.0), wide, ink.fade(there));
            b.fit(&title.unwrap_or_default(), Style::ui(12.0, 450), (card.x + 52.0, y + 8.5), wide, theme::muted().fade(there));
            round(b, card.right() - 28.0, y, 30.0, "\u{E778}", theme::danger(), Hot::HangUp);
        });
        b.c.fill(Rect::new(card.x + 10.0, card.y + self.card.x * MORE, card.w - 20.0, 1.0), 0.0, edge().fade(there));
    }

    /// The people of a call over their conversation. Returns how much room they take.
    pub fn stage(&mut self, b: &mut Brush, world: &World, channel: Id, area: Rect) -> f32 {
        let is_chat = world.channel(channel).is_some_and(|channel| matches!(channel.kind, Kind::Direct | Kind::Crowd));
        let mut guests = if is_chat { world.guests(channel) } else { Vec::new() };
        let waiting = world.rings.get(&channel).into_iter().flatten().filter(|who| !world.guests.contains_key(who));
        let waiting: Vec<Id> = if is_chat { waiting.copied().collect() } else { Vec::new() };
        let is_own = self.channel() == channel;
        let is_wanted = !(is_own && plugins::has_feature("hide_voice_modal"));
        self.stage.to = (is_chat && is_wanted && (is_own || !guests.is_empty())) as u8 as f32;
        b.moving |= self.stage.step(b.dt, 0.36, 0.95);
        let high = self.stage.x.clamp(0.0, 1.0) * STAGE;
        if high < 1.0 {
            return 0.0;
        }
        guests.extend(waiting.iter().map(|who| (*who, Guest::default())));
        let sheet = Rect { h: high, ..area };
        b.inside(sheet, |b| {
            b.c.fill(sheet, 0.0, theme::side());
            b.c.fill(Rect::new(area.x, area.y + high - 1.0, area.w, 1.0), 0.0, edge());
            let step = ((area.w - 40.0) / guests.len().max(1) as f32).min(92.0);
            let left = area.centre().0 - step * (guests.len() as f32 - 1.0) / 2.0;
            for (i, (who, guest)) in guests.iter().enumerate() {
                let x = left + step * i as f32;
                let y = area.y + high - STAGE + 42.0;
                person(b, world, *who, guest, (x, y), 52.0, if waiting.contains(who) { 0.45 } else { 1.0 });
                b.hot.push((Rect::around(x, y, 56.0, 56.0), Hot::Guest(*who)));
            }
            let y = area.y + high - 32.0;
            let x = area.centre().0;
            if is_own {
                self.knobs(b, x - 21.0, y, 34.0);
                round(b, x + 58.0, y, 34.0, "\u{E778}", theme::danger(), Hot::HangUp);
            } else {
                round(b, x, y, 34.0, "\u{E717}", green(), Hot::Call(channel));
            }
        });
        high
    }

    /// The microphone and the speakers, side by side around `x`.
    pub fn knobs(&self, b: &mut Brush, x: f32, y: f32, size: f32) {
        let all = [(-0.5, self.is_muted(), "\u{E720}", "\u{EC54}", Hot::Mute), (0.5, self.is_deaf(), "\u{E767}", "\u{E74F}", Hot::Deaf)];
        for (side, is_off, on, off, hot) in all {
            let area = Rect::around(x + side * (size + 2.0), y, size, size);
            b.knob(area, if is_off { off } else { on }, 16.0, false, hot.clone());
            if is_off {
                // Over the grey one, so that it is seen at once.
                let give = b.give(&hot);
                b.middle(off, Style::icon(16.0 * give), area.centre(), theme::danger());
            }
        }
    }

    /// Somebody calls: a card that comes in from the right.
    pub fn banner(&self, b: &mut Brush, world: &World, w: f32) {
        let there = self.banner.x;
        let Some(channel) = world.channel(self.caller).filter(|_| there > 0.01) else { return };
        const WIDE: f32 = 316.0;
        let card = Rect::new(w - (WIDE + 14.0) * there, TOP + HEAD + 12.0, WIDE, 74.0);
        b.c.shadow(card, 18.0, 26.0, theme::shadow(60).fade(there.min(1.0)));
        b.c.fill(card, 18.0, theme::raised());
        b.c.stroke(card, 18.0, 1.0, edge());
        let (y, title) = (card.centre().1, world.title(channel));
        match channel.people[..] {
            [one] => b.face(one, world.people.get(&one).unwrap_or(&Default::default()), card.x + 37.0, y, 44.0, 1.0),
            _ => b.crowd(channel.id, &title, &channel.picture, card.x + 37.0, y, 44.0, 1.0),
        }
        b.fit(&title, Style::ui(15.0, 650), (card.x + 70.0, y - 9.0), WIDE - 176.0, theme::ink());
        b.say("is calling", Style::ui(13.0, 450), (card.x + 70.0, y + 10.0), theme::muted());
        b.hot.push((card, Hot::Word));
        round(b, card.right() - 78.0, y, 38.0, "\u{E778}", theme::danger(), Hot::Decline(channel.id));
        round(b, card.right() - 32.0, y, 38.0, "\u{E717}", green(), Hot::Call(channel.id));
    }

    /// Shown without a call, for pictures.
    #[cfg(any(test, feature = "rehearse"))]
    pub fn pretend(&mut self, server: Id, channel: Id, caller: Id) {
        (self.at, self.is_there, self.far, self.digits) = (Some((server, channel)), true, 21, Some("123456789012345678901234567890".into()));
        (self.caller, self.banner.to) = (caller, (caller != Id::NONE) as u8 as f32);
    }
}

const QUIETEST: u32 = 60;
const LOUDNESS: [u32; 8] = [0, 25, 50, 75, 100, 125, 150, 200];

/// A round button that says yes or no.
fn round(b: &mut Brush, x: f32, y: f32, size: f32, glyph: &str, color: Color, hot: Hot) {
    let side = size * b.give(&hot) * if b.is_over(&hot) { 1.06 } else { 1.0 };
    b.c.fill(Rect::around(x, y, side, side), side / 2.0, color);
    b.middle(glyph, Style::icon((side * 0.45 * 2.0).round() / 2.0), (x, y), theme::WHITE);
    b.hot.push((Rect::around(x, y, size, size), hot));
}

/// Somebody in a call: a ring while they speak, and whether they can be heard at all.
pub fn person(b: &mut Brush, world: &World, who: Id, guest: &Guest, (x, y): (f32, f32), size: f32, opacity: f32) {
    b.face(who, world.people.get(&who).unwrap_or(&Default::default()), x, y, size, opacity);
    if world.speaking.contains(&who) {
        let side = size + 6.0;
        b.c.stroke(Rect::around(x, y, side, side), side / 2.0, 2.0, green());
    }
    if size > 40.0 && guest.is_muted {
        let (x, y) = (x + size * 0.36, y + size * 0.36);
        b.c.fill(Rect::around(x, y, 22.0, 22.0), 11.0, theme::side());
        b.middle(if guest.is_deaf { "\u{E74F}" } else { "\u{EC54}" }, Style::icon(12.0), (x, y), theme::danger());
    }
}
