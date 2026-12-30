//! What lies over the window for a while: signing in, finding a conversation, a large picture, the emoji.

use crate::brush::{Brush, Hot};
use crate::lay::emoji;
use crate::model::{Attached, Channel, Id, Kind, Letter, World};
use crate::picture::Want;
use kit::{rgb, rgba, theme, Input, Rect, Spring, Style};
use qrcodegen::{QrCode, QrCodeEcc};

const SHOWN: usize = 8;
const COLUMNS: usize = 8;
const CELL: f32 = 38.0;

pub const EMOJI: [&str; 56] = [
    "\u{1F44D}", "\u{2764}\u{FE0F}", "\u{1F602}", "\u{1F62D}", "\u{1F525}", "\u{1F480}", "\u{1F440}", "\u{1F64F}", //
    "\u{1F600}", "\u{1F604}", "\u{1F605}", "\u{1F609}", "\u{1F60A}", "\u{1F60D}", "\u{1F618}", "\u{1F60E}", //
    "\u{1F914}", "\u{1F643}", "\u{1F610}", "\u{1F644}", "\u{1F62C}", "\u{1F634}", "\u{1F62E}", "\u{1F631}", //
    "\u{1F622}", "\u{1F621}", "\u{1F624}", "\u{1F92F}", "\u{1F973}", "\u{1F913}", "\u{1F921}", "\u{1F47B}", //
    "\u{1F44B}", "\u{1F44C}", "\u{270C}\u{FE0F}", "\u{1F91D}", "\u{1F44F}", "\u{1F4AA}", "\u{1F937}", "\u{1F926}", //
    "\u{1F494}", "\u{1F49C}", "\u{1F499}", "\u{1F49A}", "\u{2728}", "\u{2B50}", "\u{1F389}", "\u{1F4AF}", //
    "\u{2705}", "\u{274C}", "\u{2753}", "\u{26A1}", "\u{1F3AE}", "\u{1F3B5}", "\u{2615}", "\u{1F355}",
];

/// What they are called, in the same order.
pub const NAMES: [&str; 56] = [
    "thumbsup", "heart", "joy", "sob", "fire", "skull", "eyes", "pray",
    "grinning", "smile", "sweat_smile", "wink", "blush", "heart_eyes", "kissing_heart", "sunglasses",
    "thinking", "upside_down", "neutral_face", "rolling_eyes", "grimacing", "sleeping", "open_mouth", "scream",
    "cry", "rage", "triumph", "exploding_head", "partying_face", "nerd", "clown", "ghost",
    "wave", "ok_hand", "v", "handshake", "clap", "muscle", "shrug", "facepalm",
    "broken_heart", "purple_heart", "blue_heart", "green_heart", "sparkles", "star", "tada", "100",
    "white_check_mark", "x", "question", "zap", "video_game", "musical_note", "coffee", "pizza",
];

/// How far signing in got.
#[derive(Default, PartialEq, Clone, Debug)]
pub enum Door {
    #[default]
    Waiting,
    /// Nobody has said yet how Discord is to be shown.
    Choice,
    Code(String),
    Seen(String),
    Old,
    Failed(String),
    /// Discord's own page, under a line that says what is wanted.
    Page { line: &'static str, is_there: bool },
    /// The key is there, and Discord is asked for everything else.
    Entering,
    /// Discord ended the session and doesn't want this program.
    Refused,
}

/// What picking an emoji is for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum For {
    Text,
    Message(Id),
}

pub enum Cover {
    None,
    Find { input: Input, chosen: usize },
    Picture { small: Rect, want: Want, file: Attached },
    /// `own` are those of the server that don't move.
    Emoji { whose: For, x: f32, y: f32, own: Vec<Letter> },
}

pub struct Over {
    pub cover: Cover,
    there: Spring,
    is_leaving: bool,
}

impl Default for Over {
    fn default() -> Self {
        Self { cover: Cover::None, there: Spring::at(0.0), is_leaving: false }
    }
}

/// Conversations and channels whose name fits what was typed, the best first.
pub fn found<'a>(world: &'a World, what: &str) -> Vec<(&'a Channel, String, &'a str)> {
    let what = what.trim().to_lowercase();
    let chats = world.chats.iter().filter(|chat| chat.is_talk()).map(|chat| (chat, world.title(chat), ""));
    let channels = world.servers.iter().flat_map(|server| server.listed(world.me).into_iter().filter(|channel| channel.is_talk()).map(|channel| (channel, channel.name.clone(), server.name.as_str())));
    let mut all: Vec<_> = chats
        .chain(channels)
        .filter_map(|(channel, name, place)| {
            let low = name.to_lowercase();
            let rank = if low.starts_with(&what) { 0 } else if low.split([' ', '-', '_']).any(|word| word.starts_with(&what)) { 1 } else if low.contains(&what) || place.to_lowercase().contains(&what) { 2 } else { return None };
            Some(((rank, std::cmp::Reverse(channel.last)), (channel, name, place)))
        })
        .collect();
    all.sort_by_key(|(rank, _)| *rank);
    all.into_iter().take(SHOWN).map(|(_, found)| found).collect()
}

impl Over {
    pub fn show(&mut self, cover: Cover) {
        (self.cover, self.is_leaving) = (cover, false);
        self.there = Spring { x: 0.0, v: 0.0, to: 1.0 };
    }

    pub fn leave(&mut self) {
        self.is_leaving = true;
        self.there.to = 0.0;
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.cover, Cover::None) && !self.is_leaving
    }

    pub fn draw(&mut self, b: &mut Brush, world: &World, w: f32, h: f32) {
        if matches!(self.cover, Cover::None) {
            return;
        }
        b.moving |= self.there.step(b.dt, if self.is_leaving { 0.2 } else { 0.3 }, if self.is_leaving { 1.0 } else { 0.86 });
        let there = self.there.x.clamp(0.0, 1.0);
        if self.is_leaving && there < 0.01 {
            self.cover = Cover::None;
            return;
        }
        if !self.is_leaving {
            b.hot.clear();
            b.hot.push((Rect::new(0.0, 0.0, w, h), Hot::Behind));
        }
        let from = b.hot.len();
        match &mut self.cover {
            Cover::None => {}
            Cover::Find { input, chosen } => find(b, world, input, chosen, there, w, h),
            Cover::Picture { small, want, file } => {
                b.c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgba(0x000000, 205).fade(there));
                let scale = b.c.scale;
                let side = want.w as f32 / scale;
                let shrink = side / file.w.max(file.h).max(1) as f32;
                let (wide, high) = (file.w as f32 * shrink, file.h as f32 * shrink);
                let end = Rect::around(w / 2.0, h / 2.0, wide, high);
                let part = self.there.x;
                let mix = |from: f32, to: f32| from + (to - from) * part;
                let now = Rect::new(mix(small.x, end.x), mix(small.y, end.y), mix(small.w, end.w).max(1.0), mix(small.h, end.h).max(1.0));
                if b.pictures.get(want).is_none() {
                    b.c.fill(now, 12.0, rgba(0xFFFFFF, 26).fade(there));
                } else if (part - 1.0).abs() < 0.002 {
                    b.picture(want, end.centre().0 - side / 2.0, end.centre().1 - side / 2.0, 1.0);
                } else if let Some(picture) = b.pictures.get(want) {
                    // The square around the picture grows with it.
                    let grown = now.w / wide * side;
                    b.c.stretched(&picture.px, picture.w, Rect::around(now.centre().0, now.centre().1, grown, grown), there);
                }
                b.middle(&file.name, Style::ui(13.0, 500), (w / 2.0, h - 22.0), theme::WHITE.fade(there * 0.8));
                b.hot.push((Rect::around(w / 2.0, h - 22.0, 260.0, 30.0), Hot::File(usize::MAX, 0)));
            }
            Cover::Emoji { x, y, own, .. } => {
                let (wide, high) = (COLUMNS as f32 * CELL + 16.0, (EMOJI.len().div_ceil(COLUMNS) + own.len().div_ceil(COLUMNS)) as f32 * CELL + 16.0);
                let card = Rect::new((*x - wide).clamp(8.0, w - wide - 8.0), (*y - high).clamp(8.0, h - high - 8.0) + (1.0 - self.there.x) * 10.0, wide, high);
                b.c.shadow(card, 16.0, 26.0, theme::shadow(46).fade(there));
                b.c.fill(card, 16.0, theme::raised().fade(there));
                let all = EMOJI.iter().map(|letters| (*letters, Id::NONE)).chain(own.iter().map(|own| (own.name.as_str(), own.id)));
                for (i, (letters, id)) in all.enumerate() {
                    let spot = Rect::new(card.x + 8.0 + (i % COLUMNS) as f32 * CELL, card.y + 8.0 + (i / COLUMNS) as f32 * CELL, CELL, CELL);
                    let hot = Hot::Emoji(i);
                    if b.is_over(&hot) {
                        b.c.fill(spot.inset(1.0), 10.0, theme::press());
                    }
                    let grow = if there < 1.0 { 0.6 + 0.4 * self.there.x } else { b.give(&hot) };
                    if there < 1.0 { b.picture(&emoji(letters, id, 24.0), spot.x + 7.0, spot.y + 7.0, there) } else { b.letter(&emoji(letters, id, 24.0), Rect::new(spot.x + 7.0, spot.y + 7.0, 24.0, 24.0), grow); 1.0 };
                    b.hot.push((spot, hot));
                }
            }
        }
        if self.is_leaving {
            b.hot.truncate(from);
        }
    }
}

fn find(b: &mut Brush, world: &World, input: &Input, chosen: &mut usize, there: f32, w: f32, h: f32) {
    b.c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgba(0x000000, if theme::is_dark() { 120 } else { 50 }).fade(there));
    let list = found(world, input.text());
    *chosen = (*chosen).min(list.len().saturating_sub(1));
    let wide = (w - 80.0).min(520.0);
    let high = 58.0 + if list.is_empty() { 44.0 } else { list.len() as f32 * 44.0 + 10.0 };
    let card = Rect::new((w - wide) / 2.0, h * 0.16 - (1.0 - there) * 14.0, wide, high);
    b.c.shadow(card, 18.0, 34.0, theme::shadow(60).fade(there));
    b.c.fill(card, 18.0, theme::raised().fade(there));
    b.middle("\u{E721}", Style::icon(15.0), (card.x + 27.0, card.y + 29.0), theme::muted().fade(there));
    let style = Style::ui(17.0, 400);
    let field = Rect::new(card.x + 50.0, card.y + 12.0, wide - 70.0, 34.0);
    if input.is_empty() {
        b.say("Go to a conversation or channel", style, (field.x + 1.0, field.centre().1 - 0.5), theme::faint().fade(there));
    }
    input.draw(b.c, b.text, style, field, theme::ink().fade(there));
    b.c.fill(Rect::new(card.x, card.y + 57.0, wide, 1.0), 0.0, theme::line().fade(there));
    if list.is_empty() {
        b.middle("Nothing with that name", Style::ui(13.5, 400), (card.centre().0, card.y + 80.0), theme::muted().fade(there));
    }
    for (i, (channel, name, place)) in list.iter().enumerate() {
        let row = Rect::new(card.x + 7.0, card.y + 63.0 + i as f32 * 44.0, wide - 14.0, 42.0);
        if i == *chosen {
            b.c.fill(row, 11.0, theme::tint(0.16).fade(there));
        }
        let y = row.centre().1;
        match (channel.kind, channel.people.first()) {
            (Kind::Direct, Some(one)) => b.face(*one, world.people.get(one).unwrap_or(&Default::default()), row.x + 23.0, y, 28.0, there),
            (Kind::Crowd, _) => b.crowd(channel.id, name, &channel.picture, row.x + 23.0, y, 28.0, there),
            _ => b.middle("#", Style::ui(17.0, 500), (row.x + 23.0, y - 1.0), theme::muted().fade(there)),
        }
        let used = b.fit(name, Style::ui(14.0, 550), (row.x + 46.0, y - 0.5), row.w * 0.6, theme::ink().fade(there));
        b.fit(place, Style::ui(12.5, 400), (row.x + 56.0 + used, y), row.w - used - 70.0, theme::muted().fade(there));
        b.hot.push((row, Hot::Found(i)));
    }
}

/// The line above Discord's own page.
pub const BAR: f32 = 50.0;

/// The page for signing in.
pub fn door(b: &mut Brush, door: &Door, w: f32, h: f32) {
    if let Door::Page { line, is_there } = door {
        b.button(28.0, BAR / 2.0, "\u{E72B}", 13.0, Hot::Door);
        b.fit(line, Style::ui(13.0, 450), (54.0, BAR / 2.0 - 0.5), w - 180.0, theme::muted());
        if !is_there {
            waves(b, (w / 2.0, h / 2.0));
        }
        return;
    }
    let (x, y) = (w / 2.0, (h / 2.0 - 216.0).max(40.0));
    let (title, line) = match door {
        Door::Seen(name) => (format!("Hello {name}"), "Now confirm on your phone."),
        Door::Entering => ("Signing in".into(), "Getting your conversations."),
        Door::Failed(_) => ("That didn't work".into(), ""),
        Door::Choice => ("Discord in Kcord".into(), "How should it be shown? You can change that later."),
        Door::Refused => ("Discord ended the session".into(), "It took back the key that Kcord had, most likely because Kcord isn't its own app."),
        _ => ("Sign in with your phone".into(), "Open Discord on your phone, tap your picture, then Scan QR Code."),
    };
    b.middle(&title, Style::ui(24.0, 700), (x, y), theme::ink());
    b.middle(if let Door::Failed(why) = door { why } else { line }, Style::ui(13.5, 400), (x, y + 30.0), theme::muted());
    match door {
        Door::Choice => return ways(b, x, y + 30.0, "Discord ended every sign-in we tried in it. Only for an account that you can do without."),
        Door::Refused => {
            let warning = "That doesn't mean your password is wrong. Signing in here again and again can cost you the account.";
            b.middle(warning, Style::ui(13.5, 400), (x, y + 50.0), theme::muted());
            return ways(b, x, y + 50.0, "Only with an account that you can do without.");
        }
        _ => {}
    }
    let card = Rect::around(x, y + 170.0, 224.0, 224.0);
    b.c.shadow(card, 22.0, 24.0, theme::shadow(26));
    b.c.fill(card, 22.0, rgb(0xFFFFFF));
    match door {
        Door::Code(text) => code(b, text, card.inset(20.0)),
        Door::Old | Door::Failed(_) => {
            let button = Rect::around(card.centre().0, card.centre().1, 124.0, 36.0);
            b.c.fill(button, 12.0, theme::accent().fade(if b.is_over(&Hot::Door) { 0.86 } else { 1.0 }));
            b.middle("New code", Style::ui(13.5, 600), (button.centre().0, button.centre().1 - 0.5), theme::WHITE);
            b.hot.push((button, Hot::Door));
        }
        Door::Seen(_) => b.middle("\u{E8EA}", Style::icon(58.0), card.centre(), theme::accent()),
        _ => waves(b, card.centre()),
    }
    if !matches!(door, Door::Seen(_) | Door::Entering) {
        let words = [("Use email and password", Hot::Page), ("Use Discord's own app here", Hot::App)];
        let style = Style::ui(13.5, 600);
        let wide = words.each_ref().map(|(words, _)| b.text.width(words, style) + 36.0);
        let mut left = x - (wide[0] + wide[1] + 10.0) / 2.0;
        for ((words, hot), wide) in words.into_iter().zip(wide) {
            choice(b, Rect::new(left, card.bottom() + 22.0, wide, 36.0), words, false, hot);
            left += wide + 10.0;
        }
    }
    let style = Style::ui(12.5, 400);
    b.middle("This view is not Discord's own app. Discord may end it at any time, or even close the account.", style, (x, card.bottom() + 88.0), theme::muted());
    b.middle("Use Discord's own app for an account that matters to you.", style, (x, card.bottom() + 107.0), theme::muted());
}

/// The two ways to have Discord in this window, the one that Discord allows first.
fn ways(b: &mut Brush, x: f32, y: f32, warning: &str) {
    let style = Style::ui(12.5, 400);
    choice(b, Rect::around(x, y + 66.0, 264.0, 44.0), "Use Discord's own app here", true, Hot::App);
    b.middle("Servers, calls and streams, in Kcord's window and look. It needs more memory.", style, (x, y + 104.0), theme::muted());
    choice(b, Rect::around(x, y + 158.0, 264.0, 40.0), "Use Kcord's own view", false, Hot::Door);
    b.middle(warning, style, (x, y + 194.0), theme::muted());
}

fn choice(b: &mut Brush, area: Rect, words: &str, is_first: bool, hot: Hot) {
    let (is_over, (x, y)) = (b.is_over(&hot), area.centre());
    let (back, ink) = match is_first {
        true => (theme::accent().fade(if is_over { 0.86 } else { 1.0 }), theme::WHITE),
        false => (if is_over { theme::press() } else { theme::hover() }, theme::ink()),
    };
    let give = b.give(&hot);
    b.c.fill(Rect::around(x, y, area.w * give, area.h * give), 12.0, back);
    b.middle(words, Style::ui(13.5, 600), (x, y - 0.5), ink);
    b.hot.push((area, hot));
}

/// Three dots that jump while something is on its way.
pub fn waves(b: &mut Brush, (x, y): (f32, f32)) {
    let turn = (crate::model::now() % 1000) as f32 / 1000.0;
    for i in 0..3 {
        let wave = ((turn - i as f32 * 0.16) * std::f32::consts::TAU).sin().max(0.0);
        b.c.fill(Rect::around(x + (i as f32 - 1.0) * 16.0, y - wave * 6.0, 9.0, 9.0), 4.5, theme::accent());
    }
}

fn code(b: &mut Brush, text: &str, area: Rect) {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return };
    let size = code.size();
    // Whole pixels, so that a camera sees clean edges.
    let scale = b.c.scale;
    let cell = (area.w * scale / size as f32).floor() / scale;
    let snap = |middle: f32| ((middle - cell * size as f32 / 2.0) * scale).round() / scale;
    let (left, top) = (snap(area.centre().0), snap(area.centre().1));
    for y in 0..size {
        let mut x = 0;
        while x < size {
            let begin = x;
            while x < size && code.get_module(x, y) {
                x += 1;
            }
            if x > begin {
                b.c.fill(Rect::new(left + begin as f32 * cell, top + y as f32 * cell, (x - begin) as f32 * cell, cell), 0.0, rgb(0x1D1D1F));
            }
            x += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_name_comes_first() {
        let world = crate::demo::world();
        let names: Vec<String> = found(&world, "ge").into_iter().map(|(_, name, _)| name).collect();
        assert_eq!(names.first().map(String::as_str), Some("general"), "{names:?}");
        assert!(found(&world, "zzz").is_empty());
        assert_eq!(found(&world, "").len(), SHOWN);
    }
}
