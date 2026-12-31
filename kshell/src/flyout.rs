//! Small cards that drop down from the bar: calendar, sound, wallpapers, power, screens, the programs in the
//! background and ways to put windows side by side.

use crate::bar::Shared;
use crate::status::{self, Channel, Order, MONTHS};
use crate::host::slate::Icon;
use crate::tray::{self, Click};
use crate::running::{self, Task};
use crate::{apps, clocks, screens, snap, spawn, volume, wallpaper};
use kit::window::{pointer, trim_memory};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Color, Event, Rect, Spring, Sprite, Style, Text, View, Win};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::WindowsAndMessaging::*;

const OPEN: u32 = WM_APP + 7;
pub const ATTACH: u32 = WM_APP + 8;
const TRAY: u32 = WM_APP + 41;

/// The size of one layout, the room between two, and the line above them.
const LAYOUT: (f32, f32) = (116.0, 72.0);
const LAYOUT_GAP: f32 = 14.0;
const HEAD: f32 = 50.0;

/// Space around the card for its shadow.
const MARGIN: f32 = 28.0;
const PAD: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
#[repr(usize)]
pub enum Kind {
    #[default]
    Calendar,
    Sound,
    Wallpapers,
    Power,
    Screens,
    Tray,
    Layouts,
}

const KINDS: [Kind; 7] = [Kind::Calendar, Kind::Sound, Kind::Wallpapers, Kind::Power, Kind::Screens, Kind::Tray, Kind::Layouts];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Earlier,
    Later,
    Today,
    /// The line of the next alarm, or of another place, below it.
    Clock(usize),
    Play,
    Next,
    Previous,
    /// The title, while Spotify wears one of Kify's looks.
    Player,
    Looks,
    /// 0 is the main volume, the rest are programs.
    Slider(usize),
    Wallpaper(usize),
    Power(usize),
    Screens(usize),
    Tray(usize),
    /// Which layout, and which part of it.
    Part(usize, usize),
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn create() -> Result<Win> {
    let win = Win::overlay("kshell flyout", WS_EX_TOPMOST, Box::new(Flyout::default()))?;
    WINDOW.store(win.hwnd.0 as isize, Relaxed);
    Ok(win)
}

/// Lets a card drop down from a point at the lower edge of the bar, or closes it.
pub fn open(kind: Kind, at: POINT) {
    let win = Win { hwnd: HWND(WINDOW.load(Relaxed) as *mut _) };
    win.post(OPEN, kind as usize, (at.y as isize) << 32 | at.x as u32 as isize);
}

pub fn open_in_the_middle(kind: Kind) {
    let area = kit::window::monitor_at_cursor();
    open(kind, POINT { x: area.centre().0 as i32, y: area.y as i32 });
}

/// The icons of programs in the background have changed.
pub fn follow_tray() {
    Win { hwnd: HWND(WINDOW.load(Relaxed) as *mut _) }.post(TRAY, 0, 0);
}

const POWER_ORDER: [usize; 5] = [3, 2, 4, 1, 0];
/// So many programs fit below each other.
const COLUMN: usize = 14;

#[derive(Default)]
pub struct Flyout {
    hub: Option<Shared>,
    kind: Kind,
    text: Option<Text>,
    open: Spring,
    closing: bool,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    held: Option<Hot>,
    /// Months away from the current one.
    month: i32,
    channels: Vec<Channel>,
    clocks: Vec<clocks::Clock>,
    /// The next alarm or timer.
    due: Option<String>,
    pictures: Vec<(String, Sprite)>,
    /// The row that waits for a second click, or that is in use already.
    confirming: Option<usize>,
    programs: Vec<(Icon, String)>,
    /// The windows that still have no place, the next one first, and the layout that is being filled with them.
    windows: Vec<Task>,
    filling: Option<(usize, Vec<usize>)>,
    first: Option<HWND>,
    is_tall: bool,
    anchor: POINT,
}

impl Flyout {
    fn size(&self) -> (f32, f32) {
        match self.kind {
            Kind::Calendar => (292.0, 322.0 + if self.lines() == 0 { 0.0 } else { 14.0 + self.lines() as f32 * 30.0 }),
            Kind::Sound => (320.0, 150.0 + self.channels.len() as f32 * 44.0),
            Kind::Power => (200.0, 16.0 + POWER_ORDER.len() as f32 * 40.0),
            Kind::Screens => (232.0, 16.0 + screens::WAYS.len() as f32 * 40.0),
            Kind::Tray => {
                let count = self.programs.len().max(1);
                (16.0 + count.div_ceil(COLUMN) as f32 * 244.0, 16.0 + count.min(COLUMN) as f32 * 40.0)
            }
            Kind::Layouts => (LAYOUT.0 * 3.0 + LAYOUT_GAP * 2.0 + PAD * 2.0, HEAD + LAYOUT.1 * 2.0 + LAYOUT_GAP + PAD),
            Kind::Wallpapers => {
                let columns = self.pictures.len().clamp(1, 5) as f32;
                let rows = self.pictures.len().div_ceil(5).max(1) as f32;
                (columns * 172.0 + PAD * 2.0 - 12.0, rows * 102.0 + PAD * 2.0 - 12.0)
            }
        }
    }

    /// How many there are under the calendar.
    fn lines(&self) -> usize {
        self.clocks.len() + self.due.is_some() as usize
    }

    fn prepare(&mut self, kind: Kind) {
        let hub = self.hub.take();
        *self = Self { hub, kind, text: Some(Text::new()), ..Default::default() };
        match kind {
            Kind::Calendar => {
                let kept = kit::clock::Clock::read();
                let half_day = kit::settings::Settings::load().text("clock") == "12";
                self.clocks = clocks::read(&kept, half_day);
                self.due = kept.next().map(|at| status::moment(&kit::clock::local(at), half_day));
            }
            Kind::Sound => self.channels = status::mixer().unwrap_or_default(),
            Kind::Wallpapers => self.pictures = wallpaper::thumbnails(),
            Kind::Screens => self.confirming = screens::now(),
            Kind::Tray => self.programs = programs(),
            Kind::Layouts => {
                self.windows = running::list().into_iter().filter(|task| snap::is_flexible(task.window)).collect();
                self.is_tall = self.windows.first().is_some_and(|task| snap::is_tall(task.window));
            }
            Kind::Power => {}
        }
        self.open.to = 1.0;
    }

    fn show(&mut self, win: Win, kind: Kind, anchor: POINT) {
        if win.visible() && self.kind == kind && !self.closing {
            return self.close(win);
        }
        self.prepare(kind);
        self.anchor = anchor;
        self.stand(win);
        win.post(crate::REVEAL, 0, 0);
    }

    fn stand(&self, win: Win) {
        let (anchor, (w, h)) = (self.anchor, self.size());
        let (w, h) = (w + MARGIN * 2.0, h + MARGIN * 2.0);
        let (screen, scale) = kit::window::screen_at(anchor, false);
        let x = (anchor.x as f32 / scale - w / 2.0).clamp(screen.x + 10.0 - MARGIN, screen.right() - w - 10.0 + MARGIN);
        win.lay(Rect::new(x, anchor.y as f32 / scale - MARGIN + 4.0, w, h), scale);
    }

    fn close(&mut self, win: Win) {
        self.closing = true;
        self.open.to = 0.0;
        win.redraw();
    }

    fn at(&self, x: f32, y: f32) -> Option<(Rect, Hot)> {
        self.hot.iter().find(|(area, _)| area.has(x, y)).copied()
    }

    fn slide(&mut self, area: Rect, which: usize, x: f32) {
        let level = ((x - area.x - 8.0) / (area.w - 16.0)).clamp(0.0, 1.0);
        match which.checked_sub(1) {
            None => volume::set(level),
            Some(channel) => {
                let _ = unsafe { self.channels[channel].control.SetMasterVolume(level, std::ptr::null()) };
            }
        }
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Earlier => self.month -= 1,
            Hot::Later => self.month += 1,
            Hot::Today => self.month = 0,
            Hot::Play => status::media(Order::Toggle),
            Hot::Next => status::media(Order::Next),
            Hot::Previous => status::media(Order::Previous),
            Hot::Player => {
                apps::open_kify("--play");
                return self.close(win);
            }
            Hot::Looks => {
                apps::open_kify("--looks");
                return self.close(win);
            }
            Hot::Clock(line) => {
                crate::alarms::open(if line == 0 { "alarms" } else { "world" });
                return self.close(win);
            }
            Hot::Slider(_) => {}
            // It leaves by itself once the program shows something.
            Hot::Tray(i) => self.click(i, Click::Left),
            Hot::Wallpaper(i) => {
                spawn(&["--wallpaper", &self.pictures[i].0]);
                self.close(win);
            }
            Hot::Screens(i) => {
                spawn(&["--screens", screens::WAYS[i].1]);
                return self.close(win);
            }
            Hot::Part(layout, part) => {
                self.put(layout, part);
                let is_full = self.filling.as_ref().is_some_and(|(layout, used)| used.len() == snap::LAYOUTS[*layout].len());
                if is_full || self.windows.is_empty() {
                    if let Some(first) = self.first {
                        kit::window::switch_to(first);
                    }
                    return self.close(win);
                }
            }
            // Lock and sleep are harmless; the rest ask for a second click.
            Hot::Power(i) => {
                let row = POWER_ORDER[i];
                if row == 2 || row == 3 || self.confirming == Some(i) {
                    spawn(&["--open", apps::POWER[row].1, "open"]);
                    return self.close(win);
                }
                self.confirming = Some(i);
            }
        }
        win.redraw();
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        self.hot.clear();
        let seen = self.open.x.clamp(0.0, 1.0);
        let (w, h) = self.size();
        // The card grows from its top edge, like a macOS menu-bar panel.
        let zoom = 0.94 + 0.06 * self.open.x;
        let card = Rect::new(MARGIN + w * (1.0 - zoom) / 2.0, MARGIN - 10.0 * (1.0 - self.open.x), w * zoom, h * zoom);
        c.shadow(Rect { y: card.y + 6.0, ..card }, 16.0, 20.0, rgba(0x000000, 62).fade(seen));
        c.fill(card, 16.0, theme::pick(rgb(0xFBFBFD), theme::panel()).fade(seen));
        c.stroke(card, 16.0, 1.0, theme::shade(24).fade(seen));
        let mut text = self.text.take().unwrap_or_default();
        c.clipped(card, |c| match self.kind {
            Kind::Calendar => self.calendar(c, &mut text, card, seen),
            Kind::Sound => self.sound(c, &mut text, card, seen),
            Kind::Wallpapers => self.wallpapers(c, card, seen),
            Kind::Power => self.power(c, &mut text, card, seen),
            Kind::Screens => self.screens(c, &mut text, card, seen),
            Kind::Tray => self.tray(c, &mut text, card, seen),
            Kind::Layouts => self.layouts(c, &mut text, card, seen),
        });
        self.text = Some(text);
    }

    fn button(&mut self, c: &mut Canvas, text: &mut Text, glyph: &str, size: f32, (x, y): (f32, f32), hot: Hot, seen: f32) {
        let area = Rect::around(x, y, size * 2.2, size * 2.2);
        if self.over == Some(hot) {
            c.fill(area, area.w / 2.0, theme::hover().fade(seen));
        }
        text.draw(c, glyph, Style::icon(size), (x, y), Align::Centre, theme::ink().fade(seen));
        self.hot.push((area, hot));
    }

    fn calendar(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        let now = unsafe { GetLocalTime() };
        let months = now.wYear as i32 * 12 + now.wMonth as i32 - 1 + self.month;
        let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32);
        let first_day = first_day_of_week();
        let title = format!("{} {year}", MONTHS[month as usize]);
        let top = card.y + 30.0;
        text.draw(c, &title, Style::ui(15.0, 650), (card.x + PAD + 4.0, top), Align::Left, theme::ink().fade(seen));
        self.hot.push((Rect::new(card.x + PAD, top - 14.0, 150.0, 28.0), Hot::Today));
        self.button(c, text, "\u{E70E}", 11.0, (card.right() - 60.0, top), Hot::Earlier, seen);
        self.button(c, text, "\u{E70D}", 11.0, (card.right() - 30.0, top), Hot::Later, seen);

        let step = (card.w - PAD * 2.0) / 7.0;
        let column = |i: u32| card.x + PAD + step * (i as f32 + 0.5);
        for i in 0..7 {
            let name = ["S", "M", "T", "W", "T", "F", "S"][((i + first_day) % 7) as usize];
            text.draw(c, name, Style::ui(11.0, 600), (column(i), top + 34.0), Align::Centre, theme::muted().fade(seen));
        }
        let lead = (weekday(year, month + 1, 1) + 7 - first_day) % 7;
        for day in 1..=days_in(year, month + 1) {
            let cell = lead + day - 1;
            let at = (column(cell % 7), top + 64.0 + (cell / 7) as f32 * 36.0);
            let today = self.month == 0 && day == now.wDay as u32;
            if today {
                c.fill(Rect::around(at.0, at.1, 30.0, 30.0), 15.0, theme::accent().fade(seen));
            }
            let ink = if today { theme::WHITE } else { theme::ink() };
            let weight = if today { 700 } else { 450 };
            text.draw(c, &day.to_string(), Style::ui(13.0, weight), at, Align::Centre, ink.fade(seen));
        }
        let (left, right, mut y) = (card.x + PAD + 6.0, card.right() - PAD - 6.0, card.y + 322.0);
        if self.lines() > 0 {
            c.fill(Rect::new(left, y - 6.0, right - left, 1.0), 0.0, theme::line().fade(seen));
        }
        if let Some(due) = &self.due {
            y += 30.0;
            self.hot.push((self.line(c, card, y, Hot::Clock(0), seen), Hot::Clock(0)));
            text.draw(c, "\u{EA8F}", Style::icon(13.0), (left + 7.0, y - 16.0), Align::Centre, theme::accent().fade(seen));
            text.draw(c, "Rings next", Style::ui(13.0, 450), (left + 22.0, y - 16.0), Align::Left, theme::ink().fade(seen));
            text.draw(c, due, Style::ui(13.0, 650), (right, y - 16.0), Align::Right, theme::ink().fade(seen));
        }
        for (clock, line) in self.clocks.iter().zip(1..) {
            y += 30.0;
            self.hot.push((self.line(c, card, y, Hot::Clock(line), seen), Hot::Clock(line)));
            let wide = text.draw(c, &clock.time, Style::ui(13.0, 650), (right, y - 16.0), Align::Right, theme::ink().fade(seen));
            let day = text.draw(c, clock.day, Style::ui(12.0, 450), (right - wide - 10.0, y - 16.0), Align::Right, theme::muted().fade(seen));
            text.draw_fit(c, &clock.name, Style::ui(13.0, 450), (left, y - 16.0), right - left - wide - day - 24.0, theme::ink().fade(seen));
        }
    }

    /// Where a line under the calendar can be clicked.
    fn line(&self, c: &mut Canvas, card: Rect, y: f32, hot: Hot, seen: f32) -> Rect {
        let area = Rect::new(card.x + PAD - 2.0, y - 30.0, card.w - PAD * 2.0 + 4.0, 28.0);
        if self.over == Some(hot) {
            c.fill(area, 8.0, theme::hover().fade(seen));
        }
        area
    }

    fn sound(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        let Some(status) = self.hub.as_ref().map(|hub| hub.borrow().status.clone()) else { return };
        let left = card.x + PAD + 4.0;
        let (title, artist) = match status.media.title.as_str() {
            "" => ("Nothing playing", ""),
            title => (title, status.media.artist.as_str()),
        };
        let y = card.y + 32.0;
        let is_kify = apps::dressed_spotify().is_some();
        let room = card.w - if is_kify { 184.0 } else { 150.0 };
        if is_kify {
            let area = Rect::new(left - 8.0, y - 22.0, room + 12.0, 44.0);
            if self.over == Some(Hot::Player) {
                c.fill(area, 10.0, theme::hover().fade(seen));
            }
            self.hot.push((area, Hot::Player));
        }
        text.draw_fit(c, title, Style::ui(13.5, 650), (left, y - if artist.is_empty() { 0.0 } else { 8.0 }), room, theme::ink().fade(seen));
        text.draw_fit(c, artist, Style::ui(12.0, 450), (left, y + 10.0), room, theme::muted().fade(seen));
        let play = if status.media.playing { "\u{E769}" } else { "\u{E768}" };
        let end = card.right() - PAD - 12.0;
        if is_kify {
            self.button(c, text, "\u{E790}", 13.0, (end - 102.0, y), Hot::Looks, seen);
        }
        self.button(c, text, "\u{E892}", 13.0, (end - 68.0, y), Hot::Previous, seen);
        self.button(c, text, play, 16.0, (end - 34.0, y), Hot::Play, seen);
        self.button(c, text, "\u{E893}", 13.0, (end, y), Hot::Next, seen);

        c.fill(Rect::new(left, y + 32.0, card.right() - left - PAD - 4.0, 1.0), 0.0, theme::line().fade(seen));
        let level = if status.muted { 0.0 } else { status.volume };
        self.slider(c, text, card, y + 62.0, "Volume", level, 0, seen);
        for i in 0..self.channels.len() {
            let level = unsafe { self.channels[i].control.GetMasterVolume() }.unwrap_or(0.0);
            let name = self.channels[i].name.clone();
            self.slider(c, text, card, y + 106.0 + i as f32 * 44.0, &name, level, i + 1, seen);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn slider(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, y: f32, name: &str, level: f32, which: usize, seen: f32) {
        let left = card.x + PAD + 4.0;
        let track = Rect::new(left, y + 12.0, card.right() - left - PAD - 4.0, 6.0);
        let style = Style::ui(12.0, 550);
        text.draw_fit(c, name, style, (left, y - 4.0), track.w - 50.0, theme::ink().fade(seen));
        let percent = format!("{}%", (level * 100.0).round());
        text.draw(c, &percent, style, (track.right(), y - 4.0), Align::Right, theme::muted().fade(seen));
        let knob = track.x + 8.0 + (track.w - 16.0) * level.clamp(0.0, 1.0);
        c.fill(track, 3.0, theme::shade(24).fade(seen));
        c.fill(Rect { w: knob - track.x, ..track }, 3.0, theme::accent().fade(seen));
        let grip = Rect::around(knob, track.y + 3.0, 16.0, 16.0);
        c.shadow(Rect { y: grip.y + 1.0, ..grip }, 8.0, 4.0, rgba(0x000000, 70).fade(seen));
        c.fill(grip, 8.0, theme::WHITE.fade(seen));
        self.hot.push((Rect::new(track.x, y - 12.0, track.w, 40.0), Hot::Slider(which)));
    }

    fn wallpapers(&mut self, c: &mut Canvas, card: Rect, seen: f32) {
        for (i, (_, picture)) in self.pictures.iter().enumerate() {
            let at = Rect::new(card.x + PAD + (i % 5) as f32 * 172.0, card.y + PAD + (i / 5) as f32 * 102.0, 160.0, 90.0);
            let grown = if self.over == Some(Hot::Wallpaper(i)) { at.inset(-4.0) } else { at };
            c.shadow(Rect { y: grown.y + 2.0, ..grown }, 8.0, 7.0, rgba(0x000000, 50).fade(seen));
            c.picture(picture, grown, 9.0, seen);
            self.hot.push((at, Hot::Wallpaper(i)));
        }
    }

    fn power(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        for (i, entry) in POWER_ORDER.iter().enumerate() {
            let (name, _, glyph, _) = apps::POWER[*entry];
            let sure = self.confirming == Some(i);
            self.row(c, text, card, i, (glyph, if sure { "Click again" } else { name }), sure.then(theme::danger), Hot::Power(i), seen);
        }
    }

    fn screens(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        for (i, (name, _, glyph)) in screens::WAYS.iter().enumerate() {
            self.row(c, text, card, i, (glyph, name), (self.confirming == Some(i)).then(theme::accent), Hot::Screens(i), seen);
        }
    }

    fn tray(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        if self.programs.is_empty() {
            text.draw(c, "No programs in the background", Style::ui(12.5, 500), card.centre(), Align::Centre, theme::muted().fade(seen));
        }
        for (i, (icon, name)) in self.programs.iter().enumerate() {
            let at = (card.x + 8.0 + (i / COLUMN) as f32 * 244.0, card.y + 8.0 + (i % COLUMN) as f32 * 40.0);
            let row = Rect::new(at.0, at.1, 244.0, 40.0);
            if self.over == Some(Hot::Tray(i)) {
                c.fill(row, 10.0, theme::hover().fade(seen));
            }
            let y = row.centre().1;
            if let Some(picture) = &icon.picture {
                c.sprite(picture, Rect::around(row.x + 21.0, y, 18.0, 18.0), seen);
            }
            text.draw_fit(c, name, Style::ui(13.0, 550), (row.x + 42.0, y - 0.5), row.w - 54.0, theme::ink().fade(seen));
            self.hot.push((row, Hot::Tray(i)));
        }
    }

    /// Gives the next window that part of the screen. Those after it can have the other parts.
    fn put(&mut self, layout: usize, part: usize) {
        if self.windows.is_empty() {
            return;
        }
        let window = self.windows.remove(0).window;
        snap::lay_into(window, self.share(layout, part));
        self.first.get_or_insert(window);
        self.filling.get_or_insert((layout, Vec::new())).1.push(part);
        self.over = None;
    }

    fn share(&self, layout: usize, part: usize) -> [f32; 4] {
        let share = snap::LAYOUTS[layout][part];
        if self.is_tall { snap::on_its_side(share) } else { share }
    }

    fn layouts(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        let Some(task) = self.windows.first().cloned() else {
            text.draw(c, "No window that could be moved", Style::ui(12.5, 500), card.centre(), Align::Centre, theme::muted().fade(seen));
            return;
        };
        let (left, y) = (card.x + PAD, card.y + HEAD / 2.0);
        if let Some(icon) = task.icon() {
            c.sprite(&icon, Rect::around(left + 11.0, y, 22.0, 22.0), seen);
        }
        let asks = if self.filling.is_some() { "Where should this one go?" } else { "" };
        let wide = if asks.is_empty() { 0.0 } else { text.draw(c, asks, Style::ui(12.0, 450), (card.right() - PAD, y - 0.5), Align::Right, theme::muted().fade(seen)) + 12.0 };
        text.draw_fit(c, &task.title, Style::ui(13.0, 600), (left + 32.0, y - 0.5), card.w - PAD * 2.0 - 32.0 - wide, theme::ink().fade(seen));
        let area = Rect { y: card.y + HEAD, h: card.h - HEAD - PAD, x: left, w: card.w - PAD * 2.0 };
        match self.filling.clone() {
            Some((layout, used)) => {
                let wide = area.h * LAYOUT.0 / LAYOUT.1;
                self.layout(c, layout, &used, Rect { x: area.centre().0 - wide / 2.0, w: wide, ..area }, seen);
            }
            None => (0..snap::LAYOUTS.len()).for_each(|i| {
                let at = ((i % 3) as f32 * (LAYOUT.0 + LAYOUT_GAP), (i / 3) as f32 * (LAYOUT.1 + LAYOUT_GAP));
                self.layout(c, i, &[], Rect::new(area.x + at.0, area.y + at.1, LAYOUT.0, LAYOUT.1), seen);
            }),
        }
    }

    fn layout(&mut self, c: &mut Canvas, layout: usize, used: &[usize], area: Rect, seen: f32) {
        for part in 0..snap::LAYOUTS[layout].len() {
            let [x, y, w, h] = self.share(layout, part);
            let tile = Rect::new(area.x + area.w * x, area.y + area.h * y, area.w * w, area.h * h).inset(1.5);
            let hot = Hot::Part(layout, part);
            let color = match () {
                _ if used.contains(&part) => theme::accent().fade(0.35),
                _ if self.over == Some(hot) => theme::accent(),
                _ => theme::shade(26),
            };
            c.fill(tile, 5.0, color.fade(seen));
            if !used.contains(&part) {
                self.hot.push((tile, hot));
            }
        }
    }

    fn click(&self, i: usize, click: Click) {
        if let Some((icon, _)) = self.programs.get(i) {
            tray::click(icon.line, click, pointer());
        }
    }

    /// One of several things to choose from, in a colour of its own if it stands out.
    #[allow(clippy::too_many_arguments)]
    fn row(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, i: usize, (glyph, label): (&str, &str), color: Option<Color>, hot: Hot, seen: f32) {
        let row = Rect::new(card.x + 8.0, card.y + 8.0 + i as f32 * 40.0, card.w - 16.0, 40.0);
        if self.over == Some(hot) || color.is_some() {
            c.fill(row, 10.0, color.map_or(theme::hover(), |color| color.fade(0.12)).fade(seen));
        }
        let ink = color.unwrap_or(theme::ink()).fade(seen);
        let y = row.centre().1;
        text.draw(c, glyph, Style::icon(15.0), (row.x + 20.0, y), Align::Centre, ink);
        text.draw(c, label, Style::ui(13.0, 550), (row.x + 40.0, y - 0.5), Align::Left, ink);
        self.hot.push((row, hot));
    }

    /// The arrow keys walk through what there is to choose.
    fn walk(&mut self, down: bool) {
        let all: Vec<Hot> = self.hot.iter().map(|(_, hot)| *hot).filter(|hot| matches!(hot, Hot::Power(_) | Hot::Screens(_) | Hot::Tray(_) | Hot::Part(..))).collect();
        let now = all.iter().position(|hot| Some(*hot) == self.over);
        self.over = match now {
            _ if all.is_empty() => return,
            Some(i) => all.get((i + if down { 1 } else { all.len() - 1 }) % all.len()).copied(),
            None => if down { all.first() } else { all.last() }.copied(),
        };
    }
}

impl View for Flyout {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(ATTACH, hub, _) => self.hub = Some(*unsafe { Box::from_raw(hub as *mut Shared) }),
            Event::User(OPEN, kind, at) => {
                self.show(win, KINDS[kind.min(KINDS.len() - 1)], POINT { x: at as i32, y: (at >> 32) as i32 });
            }
            Event::User(crate::REVEAL, ..) => {
                win.show(SW_SHOWNA);
                win.focus();
            }
            Event::Active(false) if win.visible() && !self.closing => self.close(win),
            Event::Shown(false) => {
                let hub = self.hub.take();
                *self = Self { hub, ..Default::default() };
                trim_memory();
            }
            _ if self.closing => {}
            Event::User(TRAY, ..) if self.kind == Kind::Tray && win.visible() => {
                let before = self.programs.len();
                self.programs = programs();
                if self.programs.len() != before {
                    self.stand(win);
                }
                win.redraw();
            }
            Event::Move(x, y) => {
                if let Some(Hot::Slider(which)) = self.held {
                    if let Some((area, _)) = self.hot.iter().find(|(_, hot)| *hot == Hot::Slider(which)).copied() {
                        self.slide(area, which, x);
                        self.refresh();
                    }
                }
                self.over = self.at(x, y).map(|(_, hot)| hot);
                win.redraw();
            }
            Event::Leave => {
                self.over = None;
                win.redraw();
            }
            Event::Double(x, y) if self.kind == Kind::Tray => {
                if let Some((_, Hot::Tray(i))) = self.at(x, y) {
                    self.click(i, Click::Double);
                }
            }
            Event::Up(Button::Right, x, y) => {
                if let Some((_, Hot::Tray(i))) = self.at(x, y) {
                    self.click(i, Click::Right);
                }
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                let Some((area, hot)) = self.at(x, y) else { return };
                self.held = Some(hot);
                if let Hot::Slider(which) = hot {
                    win.capture(true);
                    self.slide(area, which, x);
                    self.refresh();
                }
                win.redraw();
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                let held = self.held.take();
                match self.at(x, y) {
                    Some((_, hot)) if held == Some(hot) => self.press(win, hot),
                    _ => {}
                }
            }
            Event::Wheel(turns) if self.kind == Kind::Calendar => {
                self.month -= turns.signum() as i32;
                win.redraw();
            }
            Event::Wheel(turns) => {
                if let Some(level) = self.hub.as_ref().map(|hub| hub.borrow().status.volume) {
                    volume::set(level + turns * 0.02);
                    self.refresh();
                }
            }
            Event::Key(27) | Event::Close => self.close(win),
            Event::Key(key @ (38 | 40)) => {
                self.walk(key == 40);
                win.redraw();
            }
            Event::Key(key @ (37 | 39)) if self.kind == Kind::Layouts => {
                self.walk(key == 39);
                win.redraw();
            }
            Event::Key(13) => if let Some(hot) = self.over {
                self.press(win, hot);
            },
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = if self.closing { self.open.step(dt, 0.14, 1.0) } else { self.open.step(dt, 0.28, 0.76) };
        self.draw(canvas);
        if self.closing && self.open.x < 0.02 {
            win.hide();
            return false;
        }
        moving
    }
}

impl Flyout {
    fn refresh(&self) {
        if let Some(hub) = &self.hub {
            crate::bar::catch_up(hub);
        }
    }
}

fn programs() -> Vec<(Icon, String)> {
    let mut all: Vec<(Icon, String)> = tray::icons().into_iter().map(|icon| (tray::name(&icon), icon)).map(|(name, icon)| (icon, name)).collect();
    all.sort_by_key(|(_, name)| name.to_lowercase());
    all
}

fn first_day_of_week() -> u32 {
    let mut value = [0u16; 4];
    unsafe { GetLocaleInfoEx(None, LOCALE_IFIRSTDAYOFWEEK, Some(&mut value)) };
    // Windows counts from Monday, the calendar from Sunday.
    (value[0].saturating_sub(b'0' as u16) as u32 + 1) % 7
}

/// 0 is Sunday (Sakamoto's method).
fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let shift = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4][month as usize - 1];
    let year = if month < 3 { year - 1 } else { year };
    (year + year / 4 - year / 100 + year / 400 + shift + day as i32).rem_euclid(7) as u32
}

fn days_in(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// `--shot-flyout`: draws a card with sample values.
pub fn shot(kind: usize, hub: Shared, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut flyout = Flyout { hub: Some(hub), ..Default::default() };
    flyout.prepare(KINDS[kind.min(KINDS.len() - 1)]);
    flyout.open = Spring::at(1.0);
    flyout.over = Some([Hot::Later, Hot::Play, Hot::Wallpaper(1), Hot::Power(1), Hot::Screens(0), Hot::Tray(1), Hot::Part(3, 1)][kind.min(KINDS.len() - 1)]);
    let (w, h) = flyout.size();
    let mut canvas = Canvas::new((w + MARGIN * 2.0) as i32, (h + MARGIN * 2.0) as i32);
    flyout.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_dates_are_right() {
        assert_eq!(weekday(2026, 12, 27), 0);
        assert_eq!(weekday(2024, 2, 29), 4);
        assert_eq!(weekday(2000, 1, 1), 6);
        assert_eq!((days_in(2024, 2), days_in(2100, 2), days_in(2000, 2), days_in(2026, 12)), (29, 28, 29, 31));
    }

    /// `cargo test --release -p kshell cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn flyout_cost() {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
        for kind in KINDS {
            let mut flyout = Flyout { hub: Some(crate::bar::sample()), ..Default::default() };
            let begin = std::time::Instant::now();
            flyout.prepare(kind);
            let ready = begin.elapsed();
            let (w, h) = flyout.size();
            let mut canvas = Canvas::new((w + MARGIN * 2.0) as i32, (h + MARGIN * 2.0) as i32);
            flyout.draw(&mut canvas);
            let first = begin.elapsed();
            flyout.open.jump(1.0);
            let begin = std::time::Instant::now();
            (0..100).for_each(|_| flyout.draw(&mut canvas));
            println!("{kind:?}: ready after {ready:.1?}, first frame after {first:.1?}, then {:.1?} a frame", begin.elapsed() / 100);
        }
    }
}
