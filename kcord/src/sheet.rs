//! A card over the window for a while: the settings, the window of a plugin, and what has to be said at the beginning.

use crate::book::Book;
use crate::brush::{edge, Brush, Hot};
use crate::model::World;
use crate::native;
use crate::panel::{Act, Kind, Knobs, Panel};
use crate::phone::Phone;
use crate::plugins;
use crate::scene::{self, Scene};
use kit::{rgba, theme, Rect, Scroll, Spring, Style};
use std::sync::atomic::Ordering::Relaxed;

/// The line with the title.
const TITLE: f32 = 46.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Settings,
    Plugin(u32),
    Welcome,
    /// A page about people, a server or what was pinned.
    Book,
}

pub struct Sheet {
    pub what: What,
    there: Spring,
    scroll: Scroll,
    /// How high everything in it is, and how much of that is seen.
    high: f32,
    seen: f32,
}

/// The program's own choices.
pub mod choice {
    pub const MOVES: u32 = 1;
    pub const NOTICES: u32 = 2;
    pub const STAYS: u32 = 3;
    pub const TYPING: u32 = 4;
    pub const HIDDEN: u32 = 6;
    pub const MUSIC: u32 = 7;
    pub const MICROPHONE: u32 = 8;
    pub const SPEAKERS: u32 = 9;
    pub const RELOAD: u32 = 10;
    pub const FOLDER: u32 = 11;
    pub const UNDERSTOOD: u32 = 12;
    /// The first plugin, and everything that belongs to them.
    pub const PLUGINS: u32 = 100;
}

const WARNING: &str = "Kcord is made by the people of K Suite. It is not made, checked or approved by Discord.\n\nDiscord's rules don't allow changed apps or apps by others. Discord can sign this account out, limit it or close it because Kcord is used with it. Nobody can promise that this doesn't happen, so think about which account you use here.\n\nKcord says honestly what it is when it talks to Discord, sends nothing to anybody else, and keeps the key to your account in Windows' own safe.";

pub fn settings(scene: &Scene, phone: &Phone) -> Panel {
    let mut panel = Panel::new(14.0, 22.0);
    let header = |title: &str, below: &str| Kind::Header { title: title.into(), below: below.into() };
    let switch = |label: &str, below: &str, is_on| Kind::Switch { label: label.into(), below: below.into(), is_on };
    let mut add = |id, kind| panel.add(id, kind, Act::None);
    add(0, header("Look", ""));
    add(0, Kind::Looks(scene::samples(scene.chosen())));
    add(choice::MOVES, switch("Moving background", "Snow, stars and petals behind the conversation. Without it Kcord needs less power.", native::moves()));
    add(0, Kind::Line);
    add(0, header("Calls", ""));
    add(choice::MUSIC, switch("Always send", "For music. Otherwise only what is louder than the room is sent.", phone.taste.is_open.load(Relaxed)));
    add(choice::MICROPHONE, Kind::Button("Microphone".into()));
    add(choice::SPEAKERS, Kind::Button("Speakers".into()));
    add(0, Kind::Line);
    add(0, header("Privacy", ""));
    add(choice::TYPING, switch("Show others when I type", "", native::tells_typing()));
    add(choice::HIDDEN, switch("Hide from screen sharing", "Kcord's window is left out when the screen is shared or recorded.", native::is_hidden()));
    add(0, Kind::Line);
    add(0, header("Window", ""));
    add(choice::NOTICES, switch("Notifications", "", native::may_notify()));
    add(choice::STAYS, switch("Stay when the window is closed", "So that calls and messages still arrive.", native::stays()));
    add(0, Kind::Line);
    add(0, header("Plugins", "A plugin can do everything that Kcord can, and also read your messages. Only switch on those you trust. Plugins for Akeno work here too."));
    plugins::list(&mut panel, choice::PLUGINS);
    let mut add = |id, kind| panel.add(id, kind, Act::None);
    add(0, Kind::Line);
    add(choice::RELOAD, Kind::Button("Reload".into()));
    add(choice::FOLDER, Kind::Button("Open folder".into()));
    panel
}

fn welcome() -> Panel {
    let mut panel = Panel::new(18.0, 26.0);
    panel.add(0, Kind::Header { title: "Before you begin".into(), below: String::new() }, Act::None);
    panel.add(0, Kind::Label(WARNING.into()), Act::None);
    panel.add(choice::UNDERSTOOD, Kind::Button("I understand".into()), Act::None);
    panel
}

impl Sheet {
    pub fn new(what: What) -> Self {
        Self { what, there: Spring { x: 0.0, v: 0.0, to: 1.0 }, scroll: Scroll::default(), high: 0.0, seen: 0.0 }
    }

    /// Another page begins at its top.
    pub fn turn(&mut self) {
        self.scroll = Scroll::default();
    }

    pub fn leave(&mut self) {
        self.there.to = 0.0;
    }

    pub fn is_open(&self) -> bool {
        self.there.to > 0.0
    }

    pub fn is_gone(&self) -> bool {
        self.there.to == 0.0 && self.there.x < 0.01
    }

    fn most(&self) -> f32 {
        (self.high - self.seen).max(0.0)
    }

    pub fn wheel(&mut self, by: f32) {
        let most = self.most();
        self.scroll.wheel(by, most);
    }

    pub fn draw(&mut self, b: &mut Brush, scene: &Scene, phone: &Phone, (book, world): (Option<&Book>, &World), focus: u32, knobs: &mut Knobs, w: f32, h: f32) {
        let is_open = self.is_open();
        let most = self.most();
        b.moving |= self.there.step(b.dt, if is_open { 0.36 } else { 0.22 }, if is_open { 0.84 } else { 1.0 }) | self.scroll.step(b.dt, most);
        let there = self.there.x.clamp(0.0, 1.0);
        if there < 0.01 {
            return;
        }
        b.c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgba(0x000000, (90.0 * there) as u8));
        if is_open {
            b.hot.push((Rect::new(0.0, 0.0, w, h), if self.what == What::Welcome { Hot::Nothing } else { Hot::CloseSheet }));
        }
        let (title, own, (wide, high)) = match self.what {
            What::Settings => ("Settings".to_string(), Some(settings(scene, phone)), (560.0, h)),
            What::Welcome => (String::new(), Some(welcome()), (500.0, h)),
            What::Plugin(panel) => (plugins::title(panel), None, plugins::size(panel)),
            What::Book => (book.map(|book| book.page.title(world)).unwrap_or_default(), None, (460.0, h)),
        };
        let top = if title.is_empty() { 0.0 } else { TITLE };
        let wide = wide.min(w - 40.0);
        // As high as what is in it, as long as that fits.
        let wanted = if self.high > 0.0 && (own.is_some() || book.is_some()) { self.high + top } else { high.max(self.high.min(high * 1.6) + top) };
        let card = Rect::around(w / 2.0, h / 2.0 + (1.0 - self.there.x) * 34.0, wide, wanted.min(h - 60.0));
        b.c.shadow(card, 16.0, 40.0, theme::shadow((70.0 * there) as u8));
        b.c.fill(card, 16.0, theme::sheet().fade(there));
        b.c.stroke(card, 16.0, 1.0, edge().fade(there));
        if is_open {
            b.hot.push((card, Hot::Nothing));
        }
        if !title.is_empty() {
            let is_below = book.is_some_and(|book| book.page.above().is_some());
            if is_below {
                b.knob(Rect::around(card.x + 24.0, card.y + TITLE / 2.0, 28.0, 28.0), "\u{E72B}", 12.0, false, Hot::Above);
            }
            b.fit(&title, Style::ui(15.0, 650), (card.x + if is_below { 44.0 } else { 22.0 }, card.y + TITLE / 2.0), wide - 80.0, theme::ink().fade(there));
            b.c.fill(Rect::new(card.x, card.y + TITLE - 1.0, wide, 1.0), 0.0, edge().fade(there));
            b.knob(Rect::around(card.right() - 24.0, card.y + TITLE / 2.0, 28.0, 28.0), "\u{E8BB}", 11.0, false, Hot::CloseSheet);
        }
        let area = Rect::new(card.x, card.y + top, wide, card.h - top - 1.0);
        self.seen = area.h;
        let scrolled = self.scroll.x();
        let mut now = 0.0;
        b.inside(area, |b| {
            now = match (&own, self.what) {
                (Some(panel), _) => panel.draw(b, area, scrolled, focus, knobs),
                (None, What::Book) => book.map_or(0.0, |book| book.panel.draw(b, area, scrolled, focus, knobs)),
                (None, What::Plugin(panel)) => plugins::show(panel, |panel| panel.draw(b, area, scrolled, focus, knobs)),
                _ => 0.0,
            };
        });
        b.moving |= (now - self.high).abs() > 0.5;
        self.high = now;
    }
}
