//! Notifications on the screen. New ones come in from the right and leave by themselves; the bell
//! brings all of them back on a sheet.

use super::store::{now, Notice, Notices};
use super::toast::{Act, Sound};
use super::{NEWS, SAID, TOGGLE};
use crate::bar::Shared;
use crate::{spawn, status, REVEAL};
use kit::notices::{is_quiet, level, set_quiet, Level};
use kit::settings::Settings;
use kit::window::{screen_at, trim_memory};
use kit::{registry, rgb, rgba, theme, Align, Button, Canvas, Event, Icon, Rect, Scroll, Shelf, Spring, Style, Text, View, Win};
use std::collections::HashSet;
use std::sync::Arc;
use windows::Win32::Foundation::{FILETIME, POINT, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNA, WM_APP};

pub const ATTACH: u32 = WM_APP + 18;

const CARD: f32 = 356.0;
const GAP: f32 = 10.0;
const PAD: f32 = 14.0;
/// Between the cards and the edge of their sheet.
const RIM: f32 = 12.0;
/// Between the sheet and the edge of the screen.
const EDGE: f32 = 12.0;
/// Room for shadows to the left and below.
const SHADE: f32 = 30.0;
const TOP: f32 = 10.0;
const WIDTH: f32 = SHADE + RIM + CARD + RIM + EDGE;
const HEAD: f32 = 52.0;
const LOGO: f32 = 34.0;
/// Where texts begin in a card, and how wide they may be.
const LEFT: f32 = PAD + LOGO + 12.0;
const ROOM: f32 = CARD - LEFT - PAD;
const PICTURE: f32 = 150.0;
const BUTTON: f32 = 30.0;
/// From its place to where a card is out of sight.
const AWAY: f32 = CARD + RIM + EDGE + SHADE;
/// A card that was pulled this far to the right goes.
const PULLED: f32 = 90.0;

const NAME: Style = Style::ui(11.5, 550);
const TITLE: Style = Style::ui(13.5, 650);
const WORDS: Style = Style::ui(12.5, 450);
const LABEL: Style = Style::ui(12.0, 600);

/// At most this many at once, so they never cover the screen.
const MOST_POPUPS: usize = 4;
const LONG: f32 = 25.0;
const LIFE: usize = 1;
const TICK: f32 = 0.25;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Card(i64),
    Cross(i64),
    Button(i64, usize),
    Quiet,
    Clear,
}

struct Card {
    notice: Arc<Notice>,
    look: Option<Look>,
    /// How many seconds it still stays on the screen by itself.
    stays: Option<f32>,
    /// 1 while it is on the screen by itself. The sheet shows it either way.
    here: Spring,
    y: Spring,
    pull: Spring,
    is_going: bool,
}

/// The texts of a card, broken into rows, and how tall that makes it.
struct Look {
    title: Vec<String>,
    words: Vec<String>,
    height: f32,
}

pub struct Desk {
    key: &'static str,
    hub: Option<Shared>,
    text: Option<Text>,
    icons: Shelf,
    pictures: Shelf,
    /// What Windows collected, and what programs said with their icons.
    theirs: Notices,
    said: Notices,
    /// The newest first.
    cards: Vec<Card>,
    is_open: bool,
    open: Spring,
    tall: Spring,
    scroll: Scroll,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    is_over: bool,
    held: Option<(Hot, f32)>,
    was_pulled: bool,
    /// Only what comes after this shows up by itself.
    since: u64,
    seen: u64,
    /// What was closed here. Windows still has it until it expires.
    closed: HashSet<i64>,
    /// The part of the screen it may use, and how large things are shown there.
    area: Rect,
    scale: f32,
    seconds: f32,
    has_sound: bool,
    half_day: bool,
}

impl Desk {
    /// `key` is where it remembers what was seen and closed.
    pub fn new(key: &'static str) -> Self {
        let settings = Settings::load();
        let closed = registry::bytes(registry::USER, key, "Closed").unwrap_or_default();
        Self {
            key,
            hub: None,
            text: None,
            icons: Shelf::new(LOGO as i32),
            pictures: Shelf::new(420),
            theirs: Vec::new(),
            said: Vec::new(),
            cards: Vec::new(),
            is_open: false,
            open: Spring::at(0.0),
            tall: Spring::at(0.0),
            scroll: Scroll::default(),
            hot: Vec::new(),
            over: None,
            is_over: false,
            held: None,
            was_pulled: false,
            since: now(),
            seen: registry::text(registry::USER, key, "Seen").and_then(|seen| seen.parse().ok()).unwrap_or(0),
            closed: closed.chunks_exact(8).map(|id| i64::from_le_bytes(id.try_into().unwrap())).collect(),
            area: Rect::default(),
            scale: 1.0,
            seconds: settings.number("notification time", 2.0, 60.0),
            has_sound: settings.text("notification sound") != "no",
            half_day: settings.text("clock") == "12",
        }
    }

    fn update(&mut self, win: Win, all: Notices, may_show: impl Fn(&Notice) -> bool) {
        let before = self.closed.len();
        self.closed.retain(|id| all.iter().any(|notice| notice.id == *id));
        if self.closed.len() != before {
            self.keep_closed();
        }
        for card in self.cards.iter_mut().filter(|card| !all.iter().any(|notice| is_same(notice, &card.notice))) {
            card.go(self.open.x);
        }
        let mut sound = None;
        for notice in all.into_iter().filter(|notice| !self.closed.contains(&notice.id)) {
            let known = self.cards.iter().position(|card| !card.is_going && is_same(&card.notice, &notice));
            let is_news = known.is_none_or(|i| self.cards[i].notice.arrived < notice.arrived);
            let mut card = match known {
                Some(i) if Arc::ptr_eq(&self.cards[i].notice, &notice) => continue,
                Some(i) if !is_news => {
                    (self.cards[i].notice, self.cards[i].look) = (notice, None);
                    continue;
                }
                Some(i) => self.cards.remove(i),
                None => Card::new(notice.clone()),
            };
            (card.notice, card.look) = (notice, None);
            if card.notice.arrived >= self.since && !self.is_open && may_show(&card.notice) {
                let toast = &card.notice.toast;
                card.stays = Some(if toast.waits { f32::INFINITY } else if toast.is_long { LONG } else { self.seconds });
                card.here.to = 1.0;
                sound = Some(toast.sound.clone());
            }
            self.cards.insert(0, card);
        }
        for card in self.cards.iter_mut().filter(|card| card.stays.is_some()).skip(MOST_POPUPS) {
            card.leave();
        }
        if let Some(Sound::Named(name)) = sound.filter(|_| self.has_sound) {
            spawn(&["--sound", &name]);
        }
        self.look_after(win);
    }

    /// Puts everything in its place after a change, and shows the window if there is something to see.
    fn look_after(&mut self, win: Win) {
        if self.is_open {
            self.mark_seen();
        }
        self.arrange();
        self.tell_bell();
        if self.cards.iter().any(|card| card.stays.is_some()) {
            win.timer(LIFE, (TICK * 1000.0) as u32, 60);
        }
        if self.is_open || self.cards.iter().any(|card| card.here.to > 0.0) {
            self.fit(win);
            if !win.visible() {
                win.post(REVEAL, 0, 0);
            }
        }
        win.redraw();
    }

    fn tell_bell(&self) {
        let news = self.cards.iter().filter(|card| !card.is_going && card.notice.arrived > self.seen).count();
        super::tell(news as u32);
        if let Some(hub) = &self.hub {
            crate::bar::catch_up(hub);
        }
    }

    fn mark_seen(&mut self) {
        let newest = self.cards.iter().map(|card| card.notice.arrived).max().unwrap_or(0);
        if newest > self.seen {
            self.seen = newest;
            registry::set_text(self.key, "Seen", &newest.to_string());
        }
    }

    fn keep_closed(&self) {
        let bytes: Vec<u8> = self.closed.iter().flat_map(|id| id.to_le_bytes()).collect();
        registry::set_bytes(self.key, "Closed", &bytes);
    }

    fn list_height(&self) -> f32 {
        let heights = self.cards.iter().filter(|card| !card.is_going).map(|card| card.height() + GAP).sum::<f32>();
        if heights > 0.0 { heights - GAP + RIM } else { 84.0 }
    }

    /// How tall the sheet may get.
    fn most(&self) -> f32 {
        (self.area.h - TOP - SHADE).max(200.0)
    }

    fn arrange(&mut self) {
        let text = self.text.get_or_insert_with(Text::new);
        self.cards.iter_mut().filter(|card| card.look.is_none()).for_each(|card| card.look = Some(Look::new(&card.notice, text)));
        self.tall.to = (HEAD + self.list_height()).min(self.most());
        let mut y = if self.is_open { TOP + HEAD } else { TOP };
        let (is_open, open) = (self.is_open, self.open.x);
        for card in self.cards.iter_mut().filter(|card| !card.is_going && (is_open || card.here.to > 0.0)) {
            card.y.to = y;
            if card.here.x.max(open) < 0.01 {
                card.y.jump(y);
            }
            y += card.height() + GAP;
        }
    }

    /// Makes the window as tall as what it shows. It only shrinks once it is hidden.
    fn fit(&mut self, win: Win) {
        let end = self.cards.iter().filter(|card| card.here.to > 0.0).map(|card| card.y.to + card.height()).fold(TOP + 40.0, f32::max);
        let wanted = if self.is_open { TOP + self.tall.to } else { end } + SHADE;
        let now = if win.visible() { win.size().1 } else { 0.0 };
        let height = wanted.max(now).min(self.area.h);
        win.lay(Rect::new(self.area.right() - WIDTH, self.area.y, WIDTH, height), self.scale);
    }

    /// `at` is somewhere on the screen that it belongs to.
    fn stand_on(&mut self, at: POINT) {
        (self.area, self.scale) = screen_at(at, true);
    }

    fn toggle(&mut self, win: Win, at: POINT) {
        if self.is_open {
            return self.close(win);
        }
        self.stand_on(at);
        self.is_open = true;
        self.open.to = 1.0;
        self.scroll = Scroll::default();
        for card in &mut self.cards {
            card.stays = None;
            card.here.to = card.here.x.round();
        }
        self.look_after(win);
        self.tall.jump(self.tall.to);
        win.post(REVEAL, 0, 0);
    }

    fn close(&mut self, win: Win) {
        self.is_open = false;
        self.open.to = 0.0;
        self.cards.iter_mut().filter(|card| !card.is_going).for_each(|card| card.here.jump(0.0));
        win.redraw();
    }

    fn dismiss(&mut self, win: Win, id: i64) {
        self.closed.insert(id);
        self.keep_closed();
        self.cards.iter_mut().filter(|card| card.notice.id == id).for_each(|card| card.go(self.open.x));
        self.look_after(win);
    }

    fn press(&mut self, win: Win, hot: Hot) {
        let notice = |id| self.cards.iter().find(|card| card.notice.id == id).map(|card| card.notice.clone());
        match hot {
            Hot::Card(id) => {
                let Some(notice) = notice(id) else { return };
                answer(&notice, &notice.toast.click);
                self.dismiss(win, id);
                if self.is_open {
                    self.close(win);
                }
            }
            Hot::Button(id, which) => {
                let Some(notice) = notice(id) else { return };
                if let Some((_, act)) = notice.toast.buttons.get(which) {
                    answer(&notice, act);
                }
                self.dismiss(win, id);
            }
            Hot::Cross(id) => self.dismiss(win, id),
            Hot::Quiet => {
                set_quiet(!is_quiet());
                self.tell_bell();
            }
            Hot::Clear => {
                let apps: HashSet<&str> = self.cards.iter().map(|card| card.notice.from.as_str()).collect();
                spawn(&[vec!["--forget"], apps.into_iter().collect()].concat());
                self.closed.extend(self.cards.iter().map(|card| card.notice.id));
                self.keep_closed();
                self.cards.iter_mut().for_each(|card| card.go(1.0));
                self.look_after(win);
            }
        }
        win.redraw();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        // Buttons lie on top of their cards, so they were added later.
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }
}

/// Runs in a helper, so nothing that answering loads stays with the bar.
fn answer(notice: &Notice, act: &Act) {
    match act {
        Act::App(words) => spawn(&["--answer", &notice.from, words]),
        Act::Open(address) => spawn(&["--run", address]),
        Act::Program(line) => crate::tray::answer(*line),
        Act::Close => {}
    }
}

/// The same one, or a newer one that takes its place.
fn is_same(a: &Notice, b: &Notice) -> bool {
    a.id == b.id || (a.from == b.from && a.tag == b.tag && !a.tag.trim().is_empty())
}

/// Whether something may appear on the screen now: nobody is in a game, a film or a presentation.
fn is_welcome() -> bool {
    kit::sight::stage() == kit::sight::Stage::Free
}

impl Card {
    fn new(notice: Arc<Notice>) -> Self {
        Self { notice, look: None, stays: None, here: Spring::at(0.0), y: Spring::at(TOP), pull: Spring::at(0.0), is_going: false }
    }

    fn height(&self) -> f32 {
        self.look.as_ref().map_or(0.0, |look| look.height)
    }

    /// Leaves the screen and stays in the list.
    fn leave(&mut self) {
        self.stays = None;
        self.here.to = 0.0;
    }

    /// Goes for good.
    fn go(&mut self, open: f32) {
        if !self.is_going {
            self.is_going = true;
            self.here.jump(self.here.x.max(open).min(1.0));
            self.leave();
        }
    }
}

impl Look {
    fn new(notice: &Notice, text: &mut Text) -> Self {
        let toast = &notice.toast;
        let title = rows(text, &toast.title, TITLE, 2);
        let words = rows(text, &toast.text, WORDS, 4);
        let mut height = PAD + 16.0 + title.len() as f32 * 18.0 + words.len() as f32 * 17.0;
        if toast.progress.is_some() {
            height += 30.0;
        }
        height = height.max(PAD + LOGO);
        if toast.picture.is_some() {
            height += PICTURE + 10.0;
        }
        if !toast.buttons.is_empty() {
            height += BUTTON + 12.0;
        }
        Self { title, words, height: (height + PAD).round() }
    }
}

/// Breaks a text into at most `most` rows. The last one says so if there is more.
fn rows(text: &mut Text, all: &str, style: Style, most: usize) -> Vec<String> {
    let starts = text.rows(all, style, ROOM);
    let end = |i: usize| starts.get(i + 1).map_or(all.len(), |next| *next as usize);
    let mut rows: Vec<String> = (0..starts.len().min(most)).map(|i| all[starts[i] as usize..end(i)].trim_end().to_string()).collect();
    if starts.len() > most {
        let last = format!("{}\u{2026}", rows[most - 1]);
        rows[most - 1] = text.fit(&last, style, ROOM);
    }
    rows.retain(|row| !row.is_empty() || !all.is_empty());
    rows
}

fn local(time: u64) -> SYSTEMTIME {
    let file = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut world);
        let _ = SystemTimeToTzSpecificLocalTime(None, &world, &mut here);
    }
    here
}

fn when(arrived: u64, now: u64, half_day: bool) -> String {
    let seconds = now.saturating_sub(arrived) / 10_000_000;
    let (then, today, yesterday) = (local(arrived), local(now), local(now.saturating_sub(24 * 3600 * 10_000_000)));
    let day = |time: &SYSTEMTIME| (time.wYear, time.wMonth, time.wDay);
    match seconds {
        0..60 => "now".into(),
        60..3600 => format!("{} min", seconds / 60),
        _ if day(&then) == day(&today) => status::time(&then, half_day),
        _ if day(&then) == day(&yesterday) => "Yesterday".into(),
        _ if seconds < 6 * 24 * 3600 => status::weekday(&then).into(),
        _ => status::date(&then),
    }
}

impl Desk {
    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        self.hot.clear();
        let open = self.open.x;
        let mut text = self.text.take().unwrap_or_default();
        let sheet = Rect::new(SHADE + (1.0 - open) * AWAY, TOP, CARD + RIM * 2.0, self.tall.x);
        if open > 0.01 {
            c.shadow(Rect { y: sheet.y + 6.0, ..sheet }, 18.0, 20.0, rgba(0x000000, 62));
            c.fill(sheet, 18.0, theme::pick(rgb(0xF7F7F9), theme::panel()));
            c.stroke(sheet, 18.0, 1.0, theme::shade(24));
            self.head(c, &mut text, sheet);
        }
        // Popups that were there before the sheet come from above its head.
        let head = open.clamp(0.0, 1.0) * (TOP + HEAD);
        let list = if self.is_open || open > 0.01 { Rect::new(0.0, head, c.w as f32, sheet.bottom() - 1.0 - head) } else { Rect::new(0.0, 0.0, c.w as f32, c.h as f32) };
        let mut cards = std::mem::take(&mut self.cards);
        c.clipped(list, |c| {
            for card in cards.iter_mut().rev() {
                self.card(c, &mut text, card, list);
            }
        });
        self.cards = cards;
        self.text = Some(text);
    }

    fn head(&mut self, c: &mut Canvas, text: &mut Text, sheet: Rect) {
        let y = sheet.y + HEAD / 2.0 + 1.0;
        let left = sheet.x + RIM + 4.0;
        let is_quiet = is_quiet();
        let title = if is_quiet { "Do not disturb" } else { "Notifications" };
        text.draw(c, title, Style::ui(15.0, 650), (left, y), Align::Left, theme::ink());
        let is_empty = self.cards.iter().all(|card| card.is_going);
        let mut right = sheet.right() - RIM;
        if !is_empty {
            let area = Rect::new(right - 54.0, y - 14.0, 54.0, 28.0);
            self.pill(c, area, Hot::Clear);
            text.draw(c, "Clear", LABEL, area.centre(), Align::Centre, theme::ink());
            right -= 60.0;
        } else if self.open.x > 0.5 {
            let at = (sheet.centre().0, sheet.y + HEAD + 30.0);
            text.draw(c, "Nothing new", Style::ui(13.0, 500), at, Align::Centre, theme::muted());
        }
        let area = Rect::new(right - 30.0, y - 14.0, 30.0, 28.0);
        self.pill(c, area, Hot::Quiet);
        let ink = if is_quiet { theme::accent() } else { theme::ink() };
        text.draw(c, "\u{E708}", Style::icon(14.0), area.centre(), Align::Centre, ink);
    }

    fn pill(&mut self, c: &mut Canvas, area: Rect, hot: Hot) {
        let is_held = self.held.is_some_and(|(held, _)| held == hot);
        if self.over == Some(hot) {
            c.fill(area, area.h / 2.0, if is_held { theme::press() } else { theme::hover() });
        }
        self.hot.push((area, hot));
    }

    fn card(&mut self, c: &mut Canvas, text: &mut Text, card: &mut Card, list: Rect) {
        let open = self.open.x;
        let here = if card.is_going { card.here.x } else { card.here.x.max(open) };
        let Some(look) = card.look.as_ref().filter(|_| here > 0.01) else { return };
        let x = SHADE + RIM + (1.0 - here) * AWAY + card.pull.x;
        let area = Rect::new(x, card.y.x - self.scroll.x() * open.clamp(0.0, 1.0), CARD, look.height);
        if area.bottom() < list.y - 1.0 || area.y > list.bottom() + SHADE {
            return;
        }
        let (toast, id) = (&card.notice.toast, card.notice.id);
        let alone = 1.0 - open.clamp(0.0, 1.0);
        c.shadow(Rect { y: area.y + 5.0, ..area }, 16.0, 16.0, rgba(0x000000, 56).fade(alone));
        c.fill(area, 16.0, theme::pick(rgb(0xFFFFFF), rgb(0x1C1C1F)));
        c.stroke(area, 16.0, 1.0, theme::shade(20));
        let is_over = matches!(self.over, Some(Hot::Card(over) | Hot::Cross(over) | Hot::Button(over, _)) if over == id);
        if self.over == Some(Hot::Card(id)) && toast.click != Act::Close {
            c.fill(area, 16.0, theme::shade(6));
        }
        if !card.is_going {
            self.hot.push((area, Hot::Card(id)));
        }

        let logo = Rect::new(area.x + PAD, area.y + PAD, LOGO, LOGO);
        self.logo(c, text, &card.notice, logo);
        let (left, right) = (area.x + LEFT, area.right() - PAD);
        let mut y = area.y + PAD + 6.0;
        let cross = Rect::around(right - 6.0, y, 22.0, 22.0);
        if !card.is_going {
            self.pill(c, cross, Hot::Cross(id));
        }
        if is_over {
            text.draw(c, "\u{E711}", Style::icon(9.0), cross.centre(), Align::Centre, theme::muted());
        } else {
            text.draw(c, &when(card.notice.arrived, now(), self.half_day), NAME, (right, y), Align::Right, theme::faint());
        }
        let name = &card.notice.app.name;
        let from = if toast.source.is_empty() { name.clone() } else { format!("{name}  \u{B7}  {}", toast.source) };
        text.draw_fit(c, &from, NAME, (left, y), ROOM - 66.0, theme::muted());
        y += 1.0;
        for row in &look.title {
            y += 18.0;
            text.draw_fit(c, row, TITLE, (left, y), ROOM, theme::ink());
        }
        for row in &look.words {
            y += 17.0;
            text.draw_fit(c, row, WORDS, (left, y), ROOM, theme::pick(rgb(0x4A4A50), rgb(0xC4C4CA)));
        }
        if let Some((value, told)) = &toast.progress {
            text.draw_fit(c, told, NAME, (left, y + 18.0), ROOM, theme::muted());
            let track = Rect::new(left, y + 30.0, ROOM, 4.0);
            c.fill(track, 2.0, theme::shade(24));
            // Without a value the app only says that it is busy.
            c.fill(Rect { w: ROOM * value.unwrap_or(0.35).max(0.02), ..track }, 2.0, theme::accent());
        }
        let mut end = area.bottom() - PAD;
        if !toast.buttons.is_empty() {
            let count = toast.buttons.len() as f32;
            let wide = (CARD - PAD * 2.0 - 8.0 * (count - 1.0)) / count;
            for (i, (label, _)) in toast.buttons.iter().enumerate() {
                let hot = Hot::Button(id, i);
                let at = Rect::new(area.x + PAD + i as f32 * (wide + 8.0), end - BUTTON, wide, BUTTON);
                let is_held = self.held.is_some_and(|(held, _)| held == hot);
                let shade = if is_held { 34 } else if self.over == Some(hot) { 22 } else { 13 };
                c.fill(at, 9.0, theme::shade(shade));
                let label = text.fit(label, LABEL, wide - 16.0);
                text.draw(c, &label, LABEL, (at.centre().0, at.centre().1 - 0.5), Align::Centre, theme::ink());
                self.hot.push((at, hot));
            }
            end -= BUTTON + 12.0;
        }
        if let Some(path) = &toast.picture {
            let frame = Rect::new(area.x + PAD, end - PICTURE, CARD - PAD * 2.0, PICTURE);
            match self.pictures.get(&path.to_string_lossy()) {
                Icon::Ready(picture) => c.cover(picture, frame, 10.0, 1.0),
                _ => c.fill(frame, 10.0, theme::shade(10)),
            }
        }
    }

    /// What the app chose to show for this one, with the app's own icon in its corner, or only that icon.
    fn logo(&mut self, c: &mut Canvas, text: &mut Text, notice: &Notice, at: Rect) {
        let mut icon = at;
        if let Some(path) = &notice.toast.logo {
            if let Icon::Ready(logo) = self.icons.get(&path.to_string_lossy()) {
                c.cover(logo, at, if notice.toast.round_logo { LOGO / 2.0 } else { 8.0 }, 1.0);
                icon = Rect::around(at.right() - 3.0, at.bottom() - 3.0, 16.0, 16.0);
            }
        }
        match self.icons.get(&notice.app.icon) {
            Icon::Ready(sprite) => c.sprite(sprite, icon, 1.0),
            Icon::Missing if icon == at => {
                c.fill(at, 10.0, theme::shade(14));
                text.draw(c, "\u{EA8F}", Style::icon(16.0), at.centre(), Align::Centre, theme::muted());
            }
            _ => {}
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut moving = self.open.step(dt, 0.36, 0.9) | self.tall.step(dt, 0.3, 1.0);
        let most = (self.list_height() + HEAD - self.tall.to).max(0.0);
        moving |= self.scroll.step(dt, most);
        for card in &mut self.cards {
            moving |= card.here.step(dt, 0.4, 0.84) | card.y.step(dt, 0.34, 0.9) | card.pull.step(dt, 0.26, 0.86);
        }
        self.cards.retain(|card| !card.is_going || card.here.x > 0.02);
        moving | self.icons.collect() | self.pictures.collect()
    }
}

impl View for Desk {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(ATTACH, hub, _) => self.hub = Some(*unsafe { Box::from_raw(hub as *mut Shared) }),
            Event::User(what @ (NEWS | SAID), all, _) => {
                let all = *unsafe { Box::from_raw(all as *mut Notices) };
                *if what == NEWS { &mut self.theirs } else { &mut self.said } = all;
                let mut all: Notices = self.theirs.iter().chain(&self.said).cloned().collect();
                all.sort_by_key(|notice| notice.arrived);
                if !win.visible() {
                    self.stand_on(POINT::default());
                }
                let is_free = !is_quiet() && is_welcome();
                self.update(win, all, |notice| is_free && level(&notice.from) == Level::Shown);
            }
            Event::User(TOGGLE, _, at) => self.toggle(win, POINT { x: at as i32, y: (at >> 32) as i32 }),
            Event::User(REVEAL, ..) => {
                win.show(SW_SHOWNA);
                if self.is_open {
                    win.focus();
                }
            }
            Event::Active(false) if self.is_open => self.close(win),
            Event::Shown(false) => {
                (self.text, self.icons, self.pictures) = (None, Shelf::new(LOGO as i32), Shelf::new(420));
                (self.over, self.is_over, self.held) = (None, false, None);
                trim_memory();
            }
            Event::Timer(LIFE) => {
                // Nothing leaves from under the pointer.
                let is_waiting = self.is_over || self.held.is_some();
                let mut left = false;
                for card in self.cards.iter_mut().filter(|_| !is_waiting) {
                    if let Some(stays) = &mut card.stays {
                        *stays -= TICK;
                        if *stays <= 0.0 {
                            card.leave();
                            left = true;
                        }
                    }
                }
                if left {
                    self.arrange();
                    win.redraw();
                }
                if !self.cards.iter().any(|card| card.stays.is_some()) {
                    win.stop_timer(LIFE);
                }
            }
            Event::Move(x, y) => {
                self.is_over = true;
                if let Some((Hot::Card(id), from)) = self.held {
                    let by = x - from;
                    self.was_pulled |= by.abs() > 6.0;
                    if self.was_pulled {
                        let to = if by > 0.0 { by } else { by / 5.0 };
                        self.cards.iter_mut().filter(|card| card.notice.id == id).for_each(|card| card.pull.jump(to));
                    }
                } else {
                    self.over = self.at(x, y);
                }
                win.redraw();
            }
            Event::Leave => {
                (self.over, self.is_over) = (None, false);
                win.redraw();
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y).map(|hot| (hot, x));
                self.was_pulled = false;
                win.capture(self.held.is_some());
                win.redraw();
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                let Some((held, from)) = self.held.take() else { return };
                match held {
                    Hot::Card(id) if self.was_pulled => {
                        if x - from > PULLED {
                            self.dismiss(win, id);
                        } else {
                            self.cards.iter_mut().filter(|card| card.notice.id == id).for_each(|card| card.pull.to = 0.0);
                        }
                    }
                    hot if self.at(x, y) == Some(hot) => self.press(win, hot),
                    _ => {}
                }
                win.redraw();
            }
            Event::Wheel(turns) if self.is_open => {
                let most = (self.list_height() + HEAD - self.tall.to).max(0.0);
                self.scroll.wheel(-turns * 90.0, most);
                win.redraw();
            }
            Event::Key(27) | Event::Close if self.is_open => self.close(win),
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.step(dt);
        self.draw(canvas);
        let is_seen = self.is_open || self.open.x > 0.01 || self.cards.iter().any(|card| card.here.to > 0.0 || card.here.x > 0.01);
        if !is_seen {
            win.hide();
        }
        moving && is_seen
    }
}

/// `--shot-notices SCENE`: a picture of made-up notifications, by themselves or on their sheet.
pub fn shot(scene: &str, path: &str) -> std::io::Result<()> {
    let picture = std::env::var_os("SHOT_PICTURE").map(Into::into);
    let app = |name: &str, icon: &str| kit::app::App { name: name.into(), icon: icon.into() };
    let toast = |title: &str, text: &str| super::toast::Toast { title: title.into(), text: text.into(), ..super::toast::Toast::empty() };
    let minute = 60 * 10_000_000;
    let made = [
        (0, app("Browser", r"C:\Windows\explorer.exe"), super::toast::Toast { source: "example.com".into(), ..toast("Mia", "Are you coming tonight? We start at eight, and there is a seat left next to us if you want it. Bring something to drink, and tell the others that the door is at the back of the house this time, not at the front as usual.") }),
        (3, app("Calendar", r"C:\Windows\System32\notepad.exe"), super::toast::Toast { buttons: vec![("Snooze".into(), Act::App("s".into())), ("Dismiss".into(), Act::Close)], ..toast("Dentist", "10:30, Main Street 12") }),
        (42, app("Camera", ""), super::toast::Toast { picture, ..toast("Someone is at the door", "") }),
        (300, app("Files", r"C:\Windows\explorer.exe"), super::toast::Toast { progress: Some((Some(0.62), "holiday.mp4  \u{B7}  62%".into())), ..toast("Copying", "") }),
        (3000, app("Music", ""), toast("A very long title that goes on and on until it needs a second row and even more than that", "One row")),
    ];
    let mut desk = Desk::new("");
    desk.area = Rect::new(0.0, 0.0, 2560.0, 1000.0);
    for (i, (ago, app, toast)) in made.into_iter().enumerate().filter(|_| scene != "empty") {
        let notice = Notice { id: i as i64, from: String::new(), app, tag: String::new(), arrived: now() - ago * minute, toast };
        let mut card = Card::new(Arc::new(notice));
        card.here.jump((scene == "alone" && i < 3) as i32 as f32);
        desk.cards.push(card);
    }
    desk.is_open = scene != "alone";
    desk.open.jump(desk.is_open as i32 as f32);
    desk.arrange();
    desk.tall.jump(desk.tall.to);
    desk.cards.iter_mut().for_each(|card| card.y.jump(card.y.to));
    desk.over = Some(Hot::Card(0));
    let mut canvas = Canvas::new(WIDTH as i32, 1000);
    let start = std::time::Instant::now();
    while desk.step(0.0) || start.elapsed().as_millis() < 100 {
        desk.draw(&mut canvas);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    desk.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notices::toast::Toast;
    use std::collections::HashMap;
    use windows::Win32::Foundation::HWND;

    const SHORT: f32 = 5.0;
    const NOWHERE: Win = Win { hwnd: HWND(std::ptr::null_mut()) };

    fn notice(id: i64, tag: &str, about: &str) -> Arc<Notice> {
        let xml = format!(r#"<toast {about}><visual><binding template="ToastGeneric"><text>{id}</text><text>Words</text></binding></visual></toast>"#);
        let toast = Toast::read(&xml, &HashMap::new(), |_| None).unwrap();
        Arc::new(Notice { id, from: "app".into(), app: Default::default(), tag: tag.into(), arrived: now() + id as u64 * 1000, toast })
    }

    fn desk(key: &'static str) -> Desk {
        Desk { area: Rect::new(0.0, 0.0, 1920.0, 1000.0), has_sound: false, seconds: SHORT - TICK, ..Desk::new(key) }
    }

    fn settle(desk: &mut Desk) {
        (0..600).for_each(|_| _ = desk.step(1.0 / 120.0));
    }

    fn alone(desk: &Desk) -> Vec<i64> {
        desk.cards.iter().filter(|card| card.here.to > 0.0).map(|card| card.notice.id).collect()
    }

    fn listed(desk: &Desk) -> Vec<i64> {
        desk.cards.iter().filter(|card| !card.is_going).map(|card| card.notice.id).collect()
    }

    fn wait(desk: &mut Desk, seconds: f32) {
        (0..(seconds / TICK) as usize).for_each(|_| desk.event(NOWHERE, Event::Timer(LIFE)));
    }

    #[test]
    fn new_ones_show_up_and_leave_for_the_list() {
        let mut desk = desk(r"Software\ksuite test notices 1");
        let old = Arc::new(Notice { arrived: 5, ..Arc::into_inner(notice(1, "", "")).unwrap() });
        let mut all = vec![old, notice(2, "", ""), notice(3, "", r#"duration="long""#), notice(4, "", r#"scenario="reminder""#)];
        desk.update(NOWHERE, all.clone(), |_| true);
        assert_eq!((alone(&desk), listed(&desk)), (vec![4, 3, 2], vec![4, 3, 2, 1]));
        settle(&mut desk);
        assert_eq!(desk.cards[0].y.x, TOP);
        assert!((desk.cards[1].y.x - (TOP + desk.cards[0].height() + GAP)).abs() < 0.5);

        desk.event(NOWHERE, Event::Move(5.0, 5.0));
        wait(&mut desk, 40.0);
        assert_eq!(alone(&desk), [4, 3, 2], "the pointer keeps them");
        desk.event(NOWHERE, Event::Leave);
        wait(&mut desk, SHORT);
        assert_eq!(alone(&desk), [4, 3]);
        wait(&mut desk, LONG);
        assert_eq!(alone(&desk), [4], "a reminder waits for an answer");

        all.extend((5..12).map(|id| notice(id, "", "")));
        desk.update(NOWHERE, all.clone(), |_| true);
        assert_eq!(alone(&desk), [11, 10, 9, 8]);
        all.push(notice(12, "", ""));
        desk.update(NOWHERE, all, |_| false);
        assert_eq!((alone(&desk), listed(&desk)[0]), (vec![11, 10, 9, 8], 12), "kept off the screen, but not lost");
    }

    #[test]
    fn a_newer_one_takes_the_place_of_the_old() {
        let mut desk = desk(r"Software\ksuite test notices 2");
        let first = notice(1, "chat", "");
        desk.update(NOWHERE, vec![first.clone(), notice(2, "", "")], |_| true);
        wait(&mut desk, SHORT);
        let changed = Arc::new(Notice { arrived: first.arrived, ..Arc::into_inner(notice(1, "chat", "")).unwrap() });
        desk.update(NOWHERE, vec![changed, desk.cards[0].notice.clone()], |_| true);
        assert_eq!((alone(&desk), listed(&desk)), (vec![], vec![2, 1]), "other words are no news");
        desk.update(NOWHERE, vec![desk.cards[0].notice.clone(), notice(7, "chat", "")], |_| true);
        assert_eq!((alone(&desk), listed(&desk)), (vec![7], vec![7, 2]));
        desk.update(NOWHERE, vec![notice(7, "chat", "")], |_| true);
        assert_eq!(listed(&desk), [7], "what the app takes back is gone");
    }

    #[test]
    fn closed_is_closed_for_good() {
        let key = r"Software\ksuite test notices 3";
        let mut first = desk(key);
        let all = vec![notice(1, "", ""), notice(2, "", ""), notice(3, "", "")];
        first.update(NOWHERE, all.clone(), |_| true);
        first.dismiss(NOWHERE, 2);
        settle(&mut first);
        assert_eq!((listed(&first), first.cards.len()), (vec![3, 1], 2));
        first.toggle(NOWHERE, POINT::default());
        first.mark_seen();

        let mut second = desk(key);
        second.update(NOWHERE, all.clone(), |_| false);
        assert_eq!((listed(&second), second.seen), (vec![3, 1], all[2].arrived));
        second.update(NOWHERE, vec![all[0].clone()], |_| false);
        assert!(second.closed.is_empty(), "what expired need not be remembered");
        registry::forget(key, "Seen");
        registry::forget(key, "Closed");
    }

    #[test]
    fn pulling_a_card_away_closes_it() {
        let mut desk = desk(r"Software\ksuite test notices 4");
        desk.update(NOWHERE, vec![notice(1, "", ""), notice(2, "", "")], |_| true);
        settle(&mut desk);
        let mut canvas = Canvas::new(WIDTH as i32, 600);
        let pull = |desk: &mut Desk, by: f32| {
            desk.event(NOWHERE, Event::Down(Button::Left, 200.0, TOP + 20.0));
            desk.event(NOWHERE, Event::Move(200.0 + by, TOP + 20.0));
            desk.event(NOWHERE, Event::Up(Button::Left, 200.0 + by, TOP + 20.0));
            settle(desk);
        };
        desk.draw(&mut canvas);
        pull(&mut desk, 40.0);
        assert_eq!((listed(&desk), desk.cards[0].pull.x.round()), (vec![2, 1], 0.0));
        desk.draw(&mut canvas);
        pull(&mut desk, 120.0);
        assert_eq!(listed(&desk), [1]);
        registry::forget(desk.key, "Closed");
    }

    #[test]
    fn times_are_told_simply() {
        let minute = 60 * 10_000_000;
        // 2026-12-28 12:00 in the world's time.
        let noon = 134_429_328_000_000_000;
        assert_eq!(when(noon - minute / 2, noon, false), "now");
        assert_eq!(when(noon - 5 * minute, noon, false), "5 min");
        assert_eq!(when(noon - 24 * 60 * minute, noon, false), "Yesterday");
        assert_eq!(when(noon - 10 * 24 * 60 * minute, noon, false).split(' ').next_back(), Some("Dec"));
        assert_eq!(when(noon + minute, noon, false), "now", "a clock that was set back");
    }
}
