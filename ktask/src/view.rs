//! The window: overview cards, running programs and startup apps.

use crate::details::{self, Details, Part, Place};
use crate::sample::{Focus, Program, Sampler};
use crate::native::{self, startup};
use crate::actions;
use kit::canvas::Cut;
use kit::{hours, theme, Align, Button, Canvas, Event, Hit, Icon, Magnet, Rect, Scroll, Shelf, Shuffle, Spot, Spring, Stretch, Style, Text, View, Win};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{SC_MINIMIZE, WM_COPYDATA};

pub const TICK: usize = 1;

pub const WIDTH: i32 = 940;
pub const HEIGHT: i32 = 556;

const HEADER: f32 = 60.0;
const FOOTER: f32 = 76.0;
const EDGE: f32 = 22.0;
const GAP: f32 = 12.0;
const ROW: f32 = 42.0;
pub const LIST_HEAD: f32 = 44.0;
/// Between two buttons of the dock, and across the highlight behind one.
const STEP: f32 = 50.0;
const MARK: f32 = 38.0;

const BIG: Style = Style::ui(38.0, 600);
const VALUE: Style = Style::ui(21.0, 600);
const STRONG: Style = Style::ui(13.5, 600);
pub const PLAIN: Style = Style::ui(13.0, 400);
pub const SMALL: Style = Style::ui(12.0, 400);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Page {
    Overview,
    Programs,
    Details,
    Startup,
}

const PAGES: [(Page, &str, &str); 4] = [
    (Page::Overview, "System", "\u{EEA1}"),
    (Page::Programs, "Programs", "\u{E71D}"),
    (Page::Details, "Details", details::GLYPH),
    (Page::Startup, "Startup", "\u{E945}"),
];

impl Page {
    pub fn named(name: &str) -> Self {
        PAGES.iter().find(|(_, title, _)| title.eq_ignore_ascii_case(name)).map_or(Self::Overview, |page| page.0)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    Page(usize),
    Programs,
    Settings,
    ByCpu,
    ByMemory,
    End(usize),
    Row(usize),
    Switch(usize),
    Detail(Part),
}

/// The numbers on the cards glide to each new reading.
#[derive(Default)]
struct Gauges {
    cpu: Spring,
    gpu: Spring,
    memory: Spring,
    disk: Spring,
}

pub struct Tasks {
    page: Page,
    sampler: Sampler,
    gauges: Gauges,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    magnet: Magnet,
    /// Pages lie side by side: which way the next one comes from, how far it still has to go,
    /// and the picture of the page it pushes out.
    turn: Option<f32>,
    slide: Spring,
    leaving: Option<(Cut, f32)>,
    mark: Stretch,
    scroll: Scroll,
    rows: Vec<Program>,
    shuffle: Shuffle,
    details: Details,
    by_cpu: bool,
    find: String,
    /// The program whose End button was pressed once.
    asking: Option<String>,
    entries: Vec<startup::Entry>,
    switches: Vec<Spring>,
    icons: Shelf,
    paused: bool,
    /// Another window is in use, often a game, so nothing here is worth animating.
    aside: bool,
}

impl Tasks {
    pub fn new(page: Page) -> Self {
        let mut tasks = Self {
            page,
            sampler: Sampler::new(),
            gauges: Gauges::default(),
            text: Text::new(),
            hot: Vec::new(),
            over: None,
            magnet: Magnet::default(),
            turn: None,
            slide: Spring::default(),
            leaving: None,
            mark: Stretch::default(),
            scroll: Scroll::default(),
            rows: Vec::new(),
            shuffle: Shuffle::default(),
            details: Details::default(),
            by_cpu: false,
            find: String::new(),
            asking: None,
            entries: Vec::new(),
            switches: Vec::new(),
            icons: Shelf::new(32),
            paused: false,
            aside: false,
        };
        tasks.go(page);
        let (low, high) = tasks.marked();
        tasks.mark.jump(low, high);
        tasks
    }

    fn number(&self) -> usize {
        PAGES.iter().position(|(page, ..)| *page == self.page).unwrap_or(0)
    }

    /// Where the highlight in the dock belongs, from the middle of the first button.
    fn marked(&self) -> (f32, f32) {
        let middle = self.number() as f32 * STEP;
        (middle - MARK / 2.0, middle + MARK / 2.0)
    }

    fn go(&mut self, page: Page) {
        let before = self.number();
        self.page = page;
        self.turn = Some(self.number() as f32 - before as f32).filter(|way| *way != 0.0).map(f32::signum).or(self.turn);
        self.scroll = Scroll::default();
        self.shuffle.forget();
        self.details.leave();
        self.find.clear();
        self.asking = None;
        if page == Page::Startup {
            self.entries = startup::entries();
            self.switches = self.entries.iter().map(|e| Spring::at(e.on as u8 as f32)).collect();
        }
        self.sample();
    }

    fn sample(&mut self) {
        self.sampler.sample(match self.page {
            Page::Overview => Focus::Overview,
            Page::Programs => Focus::Programs,
            Page::Details => Focus::Processes,
            Page::Startup => Focus::Nothing,
        });
        let o = &self.sampler.overview;
        let aside = self.aside;
        let glide = |gauge: &mut Spring, value: f32| {
            // Small changes are not worth a hundred frames of animation.
            if aside || (gauge.x - value).abs() < 0.03 { gauge.jump(value) } else { gauge.to = value }
        };
        glide(&mut self.gauges.cpu, o.cpu);
        glide(&mut self.gauges.gpu, o.gpu);
        glide(&mut self.gauges.memory, o.memory_used as f32 / o.memory_total.max(1) as f32);
        glide(&mut self.gauges.disk, 1.0 - o.disk_free as f32 / o.disk_total.max(1) as f32);
        self.sort();
    }

    fn sort(&mut self) {
        if self.page == Page::Details {
            return self.details.show(&self.sampler.processes, &self.find, self.aside);
        }
        let find = self.find.to_lowercase();
        let fits = |p: &&Program| p.name.to_lowercase().contains(&find) || p.file.to_lowercase().contains(&find);
        self.rows = self.sampler.programs.iter().filter(fits).cloned().collect();
        if self.by_cpu {
            // Memory breaks ties, so idle programs keep still.
            let tenths = |p: &Program| (p.cpu * 1000.0).round() as u32;
            self.rows.sort_by_key(|p| std::cmp::Reverse((tenths(p), p.memory)));
        } else {
            self.rows.sort_by_key(|p| std::cmp::Reverse(p.memory));
        }
        if self.aside { self.shuffle.forget() } else { self.shuffle.begin(0.0) }
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn click(&mut self, win: Win, hot: Hot) {
        let asked = self.asking.take();
        match hot {
            Hot::Close => kit::window::quit(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Page(i) => self.go(PAGES[i].0),
            Hot::Programs => self.go(Page::Programs),
            Hot::Settings => match kit::sibling("ksettings.exe") {
                Some(settings) => _ = std::process::Command::new(settings).spawn(),
                None => native::open_settings(),
            },
            Hot::ByCpu | Hot::ByMemory => {
                self.by_cpu = hot == Hot::ByCpu;
                self.scroll.go(0.0);
                self.sort();
            }
            Hot::End(i) => {
                let program = &self.rows[i];
                if asked.as_ref() == Some(&program.file) {
                    actions::end_all(program);
                    win.timer(TICK, 300, 0);
                } else {
                    self.asking = Some(program.file.clone());
                }
            }
            Hot::Switch(i) => {
                let entry = &mut self.entries[i];
                if startup::set(entry, !entry.on) {
                    entry.on = !entry.on;
                    self.switches[i].to = entry.on as u8 as f32;
                }
            }
            Hot::Row(_) => {}
            Hot::Detail(part) => {
                if self.details.click(part) {
                    win.timer(TICK, 300, 0);
                }
                self.reveal(win.size().1);
            }
        }
    }

    fn furthest(&self, h: f32) -> f32 {
        (self.long() + 12.0 - (h - HEADER - FOOTER - LIST_HEAD)).max(0.0)
    }

    /// The height of all rows of the page.
    fn long(&self) -> f32 {
        match self.page {
            Page::Details => self.details.height(),
            Page::Startup => self.entries.len() as f32 * ROW,
            _ => self.rows.len() as f32 * ROW,
        }
    }

    /// Scrolls until all of a process that was just opened up can be seen.
    fn reveal(&mut self, h: f32) {
        if let Some((top, bottom)) = self.details.opened() {
            let room = h - HEADER - FOOTER - LIST_HEAD - 12.0;
            self.scroll.go(self.scroll.goal().clamp((bottom - room).min(top), top));
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.details.close() => return win.redraw(),
            VK_ESCAPE if !self.find.is_empty() => self.find.clear(),
            VK_ESCAPE => return kit::window::quit(),
            VK_DELETE => {
                if self.details.delete() {
                    win.timer(TICK, 300, 0);
                }
                return win.redraw();
            }
            VK_BACK => _ = self.find.pop(),
            VK_TAB => {
                let at = self.number();
                let step = if kit::window::key_down(VK_SHIFT) { PAGES.len() - 1 } else { 1 };
                return self.go(PAGES[(at + step) % PAGES.len()].0);
            }
            VK_NEXT | VK_DOWN => self.scroll.go(self.scroll.goal() + if key == VK_DOWN.0 { ROW } else { ROW * 8.0 }),
            VK_PRIOR | VK_UP => self.scroll.go(self.scroll.goal() - if key == VK_UP.0 { ROW } else { ROW * 8.0 }),
            VK_HOME => self.scroll.go(0.0),
            VK_END => self.scroll.go(f32::MAX),
            _ => return,
        }
        self.sort();
        win.redraw();
    }
}

impl View for Tasks {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Timer(TICK) => {
                self.sample();
                win.timer(TICK, 1000, 100);
            }
            Event::User(WM_COPYDATA, ..) => {
                while let Some(page) = win.handed() {
                    if !page.is_empty() {
                        self.go(Page::named(&page));
                    }
                }
                win.focus();
            }
            Event::Active(on) => {
                self.aside = !on;
                return;
            }
            Event::Shown(false) => {
                self.paused = true;
                win.stop_timer(TICK);
                kit::window::trim_memory();
                return;
            }
            Event::Shown(true) | Event::Resized if self.paused => {
                self.paused = false;
                win.timer(TICK, 100, 0);
            }
            Event::Move(x, y) => {
                self.over = self.at(x, y);
                self.magnet.follow(x, y, matches!(self.over, Some(Hot::Page(_))));
            }
            Event::Leave => {
                self.over = None;
                self.magnet.release();
            }
            Event::Up(Button::Left, x, y) => match self.at(x, y) {
                Some(hot) => self.click(win, hot),
                None => {
                    self.asking = None;
                    self.details.forget_question();
                }
            },
            Event::Wheel(turns) => self.scroll.wheel(-turns * ROW * 2.5, self.furthest(win.size().1)),
            Event::Key(key) => self.key(win, key),
            Event::Char(c) if matches!(self.page, Page::Programs | Page::Details) && !c.is_control() => {
                self.find.push(c);
                self.scroll.go(0.0);
                self.sort();
            }
            Event::Close => kit::window::quit(),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }
}

impl Tasks {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let furthest = self.furthest(h);
        let body = Rect::new(EDGE, HEADER, w - EDGE * 2.0, h - HEADER - FOOTER);
        let pages = Rect::new(0.0, HEADER, w, body.h);
        if let Some(way) = self.turn.take() {
            self.leaving = Some((c.cut(pages), way));
            self.slide = Spring { x: way, v: 0.0, to: 0.0 };
        }
        let (low, high) = self.marked();
        self.mark.go(low, high);
        let g = &mut self.gauges;
        let mut moving = self.slide.step(dt, 0.44, 1.0) | self.mark.step(dt) | self.scroll.step(dt, furthest) | self.magnet.step(dt, 0.8);
        moving |= self.icons.collect();
        for gauge in [&mut g.cpu, &mut g.gpu, &mut g.memory, &mut g.disk] {
            moving |= gauge.step(dt, 0.45, 1.0);
        }
        for switch in &mut self.switches {
            moving |= switch.step(dt, 0.26, 0.8);
        }
        c.clear(theme::page());
        self.hot.clear();
        let aside = (self.slide.x * w).round();
        let body = Rect { x: body.x + aside, ..body };
        self.shuffle.step(dt);
        moving |= self.details.step(dt);
        match self.page {
            Page::Overview => self.overview(c, body),
            Page::Programs => self.programs(c, body),
            Page::Details => self.processes(c, body),
            Page::Startup => self.startup(c, body),
        }
        moving |= self.shuffle.moving() | self.details.moving();
        self.leaving = self.leaving.take().filter(|_| aside != 0.0);
        if let Some((page, way)) = &self.leaving {
            c.paste(page, (aside - way * w) as i32, HEADER as i32, 1.0);
        }
        self.header(c, w);
        self.footer(c, w, h);
        moving | self.icons.is_waiting()
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let (_, title, _) = PAGES.iter().find(|(page, ..)| *page == self.page).unwrap();
        let y = HEADER / 2.0;
        let own = Rect::around(EDGE + 14.0, y, 28.0, 28.0);
        if let Icon::Ready(icon) = self.icons.get(&std::env::current_exe().unwrap_or_default().to_string_lossy()) {
            c.sprite(icon, own, 1.0);
        }
        let x = own.right() + 11.0;
        let wide = self.text.draw(c, title, Style::ui(15.5, 600), (x, y - 0.5), Align::Left, theme::ink());
        c.fill(Rect::new(x + wide + 14.0, y - 8.0, 1.0, 16.0), 0.0, theme::line().fade(1.6));
        self.text.draw(c, &today(), PLAIN, (x + wide + 28.0, y), Align::Left, theme::muted());
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            let area = Rect::around(w - EDGE - 15.0 - i as f32 * 36.0, y, 32.0, 32.0);
            if self.over == Some(hot) {
                c.fill(area, 10.0, theme::hover());
            }
            self.text.draw(c, glyph, Style::icon(11.0), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
        }
    }

    fn footer(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let y = h - FOOTER / 2.0;
        self.button(c, EDGE, y, "\u{E9D9}", "Task Manager", Hot::Programs, false);
        self.button(c, w - EDGE, y, "\u{E713}", "Settings", Hot::Settings, true);

        let dock = Rect::around(w / 2.0, y, 14.0 + PAGES.len() as f32 * STEP, 50.0);
        c.fill(dock, 25.0, theme::card());
        c.stroke(dock, 25.0, 1.0, theme::line());
        let first = dock.x + 32.0;
        let swell = |x: f32| {
            let pull = self.magnet.pull(x, y, 90.0, 4.0);
            (x + pull.dx, 1.0 + 0.28 * pull.strength)
        };
        let middle = (self.mark.low.x + self.mark.high.x) / 2.0;
        let (x, grown) = swell(first + middle);
        c.fill(Rect::around(x, y, (self.mark.high.x - self.mark.low.x) * grown, MARK * grown), MARK * grown / 2.0, theme::accent());
        for (i, (_, _, glyph)) in PAGES.iter().enumerate() {
            let along = i as f32 * STEP;
            let (x, grown) = swell(first + along);
            let ink = if (middle - along).abs() < STEP / 2.0 { theme::WHITE } else { theme::ink() };
            self.text.draw_zoomed(c, glyph, Style::icon(17.0), (x, y), grown, Align::Centre, ink);
            self.hot.push((Rect::around(first + along, y, STEP, STEP), Hot::Page(i)));
        }
    }

    /// A quiet button that starts at `x`, or ends there when `from_right`.
    fn button(&mut self, c: &mut Canvas, x: f32, y: f32, glyph: &str, label: &str, hot: Hot, from_right: bool) {
        let wide = self.text.width(label, PLAIN) + 50.0;
        let area = Rect::new(if from_right { x - wide } else { x }, y - 17.0, wide, 34.0);
        c.fill(area, 17.0, if self.over == Some(hot) { theme::press() } else { theme::hover() });
        self.text.draw(c, glyph, Style::icon(14.0), (area.x + 21.0, y), Align::Centre, theme::ink());
        self.text.draw(c, label, PLAIN, (area.x + 35.0, y - 0.5), Align::Left, theme::ink());
        self.hot.push((area, hot));
    }

    fn overview(&mut self, c: &mut Canvas, body: Rect) {
        let third = ((body.w - GAP * 2.0) / 4.0).round();
        let low = 108.0;
        let high = body.h - low - GAP;
        let wide = body.w - (third + GAP) * 2.0;
        let accent = theme::accent();
        let o = &self.sampler.overview;
        let text = &mut self.text;

        let r = card(c, Rect::new(body.x, body.y, wide, high));
        text.draw(c, "Processor", STRONG, (r.x + 20.0, r.y + 26.0), Align::Left, theme::ink());
        text.draw(c, &o.processor, SMALL, (r.right() - 20.0, r.y + 26.0), Align::Right, theme::muted());
        text.draw(c, &percent(self.gauges.cpu.x), BIG, (r.x + 19.0, r.y + 66.0), Align::Left, theme::ink());
        let peak = o.history.iter().fold(0.2f32, |a, b| a.max(*b)) * 1.1;
        let line: Vec<f32> = o.history.iter().map(|v| v / peak).collect();
        c.graph(Rect::new(r.x + 16.0, r.y + 104.0, r.w - 32.0, r.h - 124.0), &line, 2.4, accent);

        let used = format!("{:.1} of {:.0} GB", gigabytes(o.memory_used), gigabytes(o.memory_total));
        let heat = match (o.gpu_heat, o.gpu_is_known) {
            (Some(heat), _) => format!("{heat:.0} \u{B0}C"),
            (None, known) => if known { "" } else { "Its driver says nothing" }.into(),
        };
        for (i, (name, value, note)) in [("Graphics", self.gauges.gpu.x, heat), ("Memory", self.gauges.memory.x, used)].into_iter().enumerate() {
            let x = body.x + wide + GAP + i as f32 * (third + GAP);
            let r = card(c, Rect::new(x, body.y, third, high));
            let radius = (third * 0.31).min((high - 104.0) / 2.0);
            let (cx, cy) = (r.centre().0, r.y + (high - 52.0) / 2.0);
            c.ring(cx, cy, radius, 10.0, 1.0, theme::shade(14));
            if value > 0.004 {
                c.ring(cx, cy, radius, 10.0, value, accent);
            }
            text.draw(c, &percent(value), VALUE, (cx, cy - 1.0), Align::Centre, theme::ink());
            text.draw(c, name, STRONG, (cx, r.bottom() - 46.0), Align::Centre, theme::ink());
            text.draw(c, &note, SMALL, (cx, r.bottom() - 25.0), Align::Centre, theme::muted());
        }

        let y = body.y + high + GAP;
        let each = (body.w - GAP * 2.0) / 3.0;
        let r = card(c, Rect::new(body.x, y, each, low));
        text.draw(c, native::DISK, STRONG, (r.x + 20.0, r.y + 30.0), Align::Left, theme::ink());
        let free = format!("{:.0} GB free", gigabytes(o.disk_free));
        text.draw(c, &free, SMALL, (r.right() - 20.0, r.y + 30.0), Align::Right, theme::muted());
        let track = Rect::new(r.x + 20.0, r.y + 66.0, r.w - 40.0, 9.0);
        c.fill(track, 4.5, theme::shade(14));
        c.fill(Rect { w: (track.w * self.gauges.disk.x).max(9.0), ..track }, 4.5, accent);

        let r = card(c, Rect::new(body.x + each + GAP, y, each, low));
        text.draw(c, "Network", STRONG, (r.x + 20.0, r.y + 30.0), Align::Left, theme::ink());
        for (i, (glyph, speed, ink)) in [("\u{E74B}", o.down, accent), ("\u{E74A}", o.up, theme::muted())].into_iter().enumerate() {
            let x = r.x + 20.0 + i as f32 * (r.w - 40.0) / 2.0;
            text.draw(c, glyph, Style::icon(15.0), (x + 8.0, r.y + 70.0), Align::Centre, ink);
            text.draw(c, &per_second(speed), Style::ui(14.5, 600), (x + 24.0, r.y + 69.5), Align::Left, theme::ink());
        }

        let r = card(c, Rect::new(body.x + (each + GAP) * 2.0, y, each, low));
        let value = if each < 230.0 { Style::ui(17.0, 600) } else { VALUE };
        for (title, reading, x, side) in [
            ("Running for", duration(o.uptime), r.x + 20.0, Align::Left),
            ("Processes", o.processes.to_string(), r.right() - 20.0, Align::Right),
        ] {
            text.draw(c, title, STRONG, (x, r.y + 30.0), side, theme::ink());
            text.draw(c, &reading, value, (x, r.y + 69.0), side, theme::ink());
        }
    }

    /// Draws the frame of a list and returns where its rows go.
    fn list(&mut self, c: &mut Canvas, body: Rect) -> Rect {
        let frame = card(c, body);
        c.fill(Rect::new(frame.x + 1.0, frame.y + LIST_HEAD - 1.0, frame.w - 2.0, 1.0), 0.0, theme::line());
        Rect::new(frame.x, frame.y + LIST_HEAD, frame.w, frame.h - LIST_HEAD - 1.0)
    }

    fn row_areas(&self, area: Rect, count: usize) -> Vec<(usize, Rect)> {
        let top = area.y + 6.0 - self.scroll.x();
        let first = ((area.y - top) / ROW).floor().max(0.0) as usize;
        let place = |i: usize| (i, Rect::new(area.x + 8.0, top + i as f32 * ROW, area.w - 16.0, ROW));
        (first..count).map(place).take_while(|(_, r)| r.y < area.bottom()).collect()
    }

    /// What was typed to find something, or a hint that this works.
    fn finder(&mut self, c: &mut Canvas, body: Rect) {
        let y = body.y + LIST_HEAD / 2.0;
        self.text.draw(c, "\u{E721}", Style::icon(13.0), (body.x + 27.0, y), Align::Centre, theme::muted());
        let (hint, ink) = if self.find.is_empty() { ("Type to find", theme::faint()) } else { (self.find.as_str(), theme::ink()) };
        self.text.draw(c, hint, PLAIN, (body.x + 48.0, y - 0.5), Align::Left, ink);
    }

    fn processes(&mut self, c: &mut Canvas, body: Rect) {
        let area = self.list(c, body);
        self.finder(c, body);
        let over = self.over.and_then(|hot| if let Hot::Detail(part) = hot { Some(part) } else { None });
        let mut place = Place { text: &mut self.text, icons: &mut self.icons, over, hot: Vec::new(), scroll: self.scroll.x() };
        self.details.head(c, &mut place, body);
        c.clipped(area, |c| self.details.draw(c, &mut place, area));
        self.hot.extend(place.hot.into_iter().map(|(area, part)| (area, Hot::Detail(part))));
        self.scrollbar(c, area);
    }

    fn programs(&mut self, c: &mut Canvas, body: Rect) {
        let area = self.list(c, body);
        self.finder(c, body);
        let y = body.y + LIST_HEAD / 2.0;
        let (cpu_x, memory_x) = (body.right() - 218.0, body.right() - 108.0);
        for (x, label, hot, on) in [(cpu_x, "Processor", Hot::ByCpu, self.by_cpu), (memory_x, "Memory", Hot::ByMemory, !self.by_cpu)] {
            let ink = if on { theme::ink() } else { theme::muted() };
            let style = if on { Style::ui(12.0, 600) } else { SMALL };
            let wide = self.text.draw(c, label, style, (x, y - 0.5), Align::Right, ink);
            self.hot.push((Rect::new(x - wide - 8.0, body.y, wide + 16.0, LIST_HEAD), hot));
        }
        let count = match self.rows.iter().map(|p| p.ids.len()).sum() {
            1 => "1 process".to_string(),
            count => format!("{count} processes"),
        };
        self.text.draw(c, &count, SMALL, (cpu_x - 100.0, y - 0.5), Align::Right, theme::muted());

        let visible = self.row_areas(area, self.rows.len());
        c.clipped(area, |c| {
            for (i, home) in visible {
                let program = &self.rows[i];
                let place = home.y + self.scroll.x();
                let (spot, there) = self.shuffle.place(&program.file, Spot { y: place, ..Spot::default() });
                let r = Rect { y: home.y + spot.y - place, ..home };
                let y = r.centre().1;
                let over = matches!(self.over, Some(Hot::Row(o) | Hot::End(o)) if o == i);
                let asking = self.asking.as_ref() == Some(&program.file);
                if over || asking {
                    c.fill(r.inset(1.0), 10.0, theme::hover());
                }
                let spot = Rect::around(r.x + 20.0, y, 22.0, 22.0);
                match self.icons.get(native::own_icon(&program.file).as_ref().unwrap_or(&program.path)) {
                    Icon::Ready(icon) => c.sprite(icon, spot, there),
                    Icon::Coming => {}
                    Icon::Missing => _ = self.text.draw(c, "\u{E74C}", Style::icon(17.0), spot.centre(), Align::Centre, theme::faint().fade(there)),
                }
                let name = self.text.draw_fit(c, &program.name, PLAIN, (r.x + 42.0, y - 0.5), cpu_x - r.x - 160.0, theme::ink().fade(there));
                if program.ids.len() > 1 {
                    let count = program.ids.len().to_string();
                    self.text.draw(c, &count, SMALL, (r.x + 50.0 + name, y - 0.5), Align::Left, theme::faint().fade(there));
                }
                let ink = if program.cpu >= 0.05 { theme::accent() } else { theme::muted() };
                self.text.draw(c, &format!("{:.1}%", program.cpu * 100.0), PLAIN, (cpu_x, y - 0.5), Align::Right, ink.fade(there));
                self.text.draw(c, &megabytes(program.memory), PLAIN, (memory_x, y - 0.5), Align::Right, theme::ink().fade(there));
                let shown = home.y + ROW > area.y && home.y < area.bottom();
                if shown {
                    self.hot.push((home, Hot::Row(i)));
                }
                if shown && (over || asking) && !actions::is_needed(&program.file) {
                    let pill = Rect::new(r.right() - 80.0, y - 13.0, 72.0, 26.0);
                    let restart = native::comes_back(&program.file);
                    let (label, fill, ink) = match (asking, restart) {
                        (true, _) => ("Sure?", theme::danger(), theme::WHITE),
                        (_, true) => ("Restart", theme::raised(), theme::ink()),
                        _ => ("End", theme::raised(), theme::ink()),
                    };
                    c.fill(pill, 13.0, fill);
                    if !asking {
                        c.stroke(pill, 13.0, 1.0, theme::line());
                    }
                    self.text.draw(c, label, Style::ui(12.0, 600), (pill.centre().0, y - 0.5), Align::Centre, ink);
                    self.hot.push((pill, Hot::End(i)));
                }
            }
        });
        self.fence(area);
        self.scrollbar(c, area);
    }

    fn startup(&mut self, c: &mut Canvas, body: Rect) {
        let area = self.list(c, body);
        let y = body.y + LIST_HEAD / 2.0;
        let on = self.entries.iter().filter(|e| e.on).count();
        let summary = format!("{on} of {} {}", self.entries.len(), native::STARTS);
        self.text.draw(c, &summary, PLAIN, (body.x + 20.0, y - 0.5), Align::Left, theme::muted());
        let visible = self.row_areas(area, self.entries.len());
        c.clipped(area, |c| {
            for (i, r) in visible {
                let entry = &self.entries[i];
                let y = r.centre().1;
                if self.over == Some(Hot::Switch(i)) {
                    c.fill(r.inset(1.0), 10.0, theme::hover());
                }
                let ink = if entry.on { theme::ink() } else { theme::muted() };
                let name = entry.name.trim();
                let name = if name.starts_with('.') { "(no name)" } else { name.trim_end_matches(".lnk") };
                self.text.draw_fit(c, name, PLAIN, (r.x + 12.0, y - 0.5), 210.0, ink);
                let room = r.w - 320.0;
                self.text.draw_fit(c, &entry.command, SMALL, (r.x + 236.0, y - 0.5), room, theme::faint());
                let t = self.switches[i].x;
                let track = Rect::new(r.right() - 52.0, y - 11.0, 38.0, 22.0);
                c.fill(track, 11.0, theme::shade(34));
                c.fill(track, 11.0, theme::accent().fade(t.clamp(0.0, 1.0)));
                c.fill(Rect::around(track.x + 11.0 + 16.0 * t, y, 18.0, 18.0), 9.0, theme::WHITE);
                self.hot.push((r, Hot::Switch(i)));
            }
        });
        self.fence(area);
        self.scrollbar(c, area);
    }

    /// Rows that are scrolled half out of the list only react where they are visible.
    fn fence(&mut self, area: Rect) {
        for (r, hot) in &mut self.hot {
            if matches!(hot, Hot::Row(_) | Hot::End(_) | Hot::Switch(_)) {
                let (top, bottom) = (r.y.max(area.y), r.bottom().min(area.bottom()));
                (r.y, r.h) = (top, (bottom - top).max(0.0));
            }
        }
    }

    fn scrollbar(&self, c: &mut Canvas, area: Rect) {
        let full = self.long() + 12.0;
        if full > area.h {
            let long = (area.h * area.h / full).max(28.0);
            let y = area.y + (area.h - long) * (self.scroll.x() / (full - area.h)).clamp(0.0, 1.0);
            c.fill(Rect::new(area.right() - 8.0, y + 3.0, 4.0, long - 6.0), 2.0, theme::shade(40));
        }
    }
}

fn card(c: &mut Canvas, r: Rect) -> Rect {
    c.fill(r, 18.0, theme::card());
    c.stroke(r, 18.0, 1.0, theme::line());
    r
}

fn percent(value: f32) -> String {
    format!("{:.0}%", (value * 100.0).clamp(0.0, 100.0))
}

fn gigabytes(bytes: u64) -> f64 {
    bytes as f64 / (1u64 << 30) as f64
}

pub fn megabytes(bytes: u64) -> String {
    match bytes as f64 / (1u64 << 20) as f64 {
        size if size >= 1000.0 => format!("{:.2} GB", size / 1024.0),
        size => format!("{size:.0} MB"),
    }
}

fn per_second(bytes: u64) -> String {
    match bytes as f64 / 1024.0 {
        size if size >= 1000.0 => format!("{:.1} MB/s", size / 1024.0),
        size => format!("{size:.0} KB/s"),
    }
}

fn duration(seconds: u64) -> String {
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    if days > 0 { format!("{days}d {hours}h {minutes}m") } else { format!("{hours}h {minutes}m") }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The day and time, or only the time if it is from today.
pub fn moment(then: &SYSTEMTIME, now: &SYSTEMTIME) -> String {
    let clock = format!("{}:{:02}", then.wHour, then.wMinute);
    match (then.wYear, then.wMonth, then.wDay) == (now.wYear, now.wMonth, now.wDay) {
        true => format!("at {clock}"),
        false => format!("on {} {} at {clock}", then.wDay, MONTHS[(then.wMonth as usize).clamp(1, 12) - 1]),
    }
}

fn today() -> String {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    let now = hours::local(hours::now());
    format!("{}, {} {}", DAYS[now.wDayOfWeek as usize % 7], now.wDay, MONTHS[now.wMonth as usize - 1])
}

/// `--shot PAGE FILE`: draws a page with live readings.
pub fn shot(page: Page, path: &str) {
    kit::settings::Settings::load();
    let mut tasks = Tasks::new(page);
    for _ in 0..12 {
        std::thread::sleep(std::time::Duration::from_millis(120));
        tasks.sample();
    }
    let mut canvas = Canvas::new(WIDTH, HEIGHT);
    if page == Page::Details {
        details::open_for_picture(&mut tasks.details, "kshell.exe");
        tasks.reveal(HEIGHT as f32);
    }
    tasks.draw(&mut canvas, 0.0);
    tasks.over = tasks.hot.iter().map(|(_, hot)| *hot).find(|hot| matches!(hot, Hot::Row(2) | Hot::Switch(1)));
    while tasks.draw(&mut canvas, 1.0 / 60.0) {}
    let _ = canvas.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_well() {
        assert_eq!(duration(2 * 86_400 + 6 * 3600 + 5 * 60), "2d 6h 5m");
        assert_eq!(megabytes(1_468_006_400), "1.37 GB");
        assert_eq!(megabytes(52_428_800), "50 MB");
        assert_eq!(per_second(3 << 20), "3.0 MB/s");
    }

    /// `cargo test -p ktask cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn frame_cost() {
        for page in [Page::Overview, Page::Programs, Page::Details, Page::Startup] {
            let mut tasks = Tasks::new(page);
            let mut canvas = Canvas::new(WIDTH, HEIGHT);
            (0..60).for_each(|_| _ = tasks.draw(&mut canvas, 0.03));
            let start = std::time::Instant::now();
            (0..200).for_each(|_| _ = tasks.draw(&mut canvas, 0.005));
            println!("{page:?}: {:.2} ms a frame", start.elapsed().as_secs_f64() * 5.0);
        }
    }

    /// Moves, scrolls, types and changes pages at random. Never touches what ends or starts programs.
    #[test]
    fn nothing_the_user_does_breaks_it() {
        let _alone = crate::ALONE.lock();
        let nowhere = Win { hwnd: Default::default() };
        let mut tasks = Tasks::new(Page::Programs);
        let mut canvas = Canvas::new(WIDTH, HEIGHT);
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % sides
        };
        for step in 0..3000 {
            let (x, y) = (dice(canvas.w as usize + 40) as f32 - 20.0, dice(canvas.h as usize + 40) as f32 - 20.0);
            let harmless = matches!(tasks.at(x, y), Some(Hot::Page(_) | Hot::ByCpu | Hot::ByMemory | Hot::Detail(Part::Row(_) | Part::Sort(_))) | None);
            match dice(8) {
                0 | 1 => tasks.event(nowhere, Event::Move(x, y)),
                2 | 3 if harmless => tasks.event(nowhere, Event::Up(Button::Left, x, y)),
                4 => tasks.scroll.wheel(dice(900) as f32 - 450.0, tasks.furthest(canvas.h as f32)),
                5 => tasks.event(nowhere, Event::Char(['s', 'v', ' ', '\u{1F600}', '\u{5D0}', 'e'][dice(6)])),
                6 => tasks.event(nowhere, Event::Key([VK_BACK, VK_ESCAPE, VK_UP, VK_DOWN][dice(4)].0)),
                7 if dice(40) == 0 => tasks.sample(),
                7 if dice(6) == 0 => canvas = Canvas::new(300 + dice(2000) as i32, 260 + dice(1100) as i32),
                _ => {}
            }
            if step % 2 == 0 {
                tasks.draw(&mut canvas, 0.03);
            }
        }
    }

    /// Pages push each other aside, and both are where they should be all the way.
    #[test]
    fn the_next_page_pushes_the_last_one_out() {
        let _alone = crate::ALONE.lock();
        let mut tasks = Tasks::new(Page::Overview);
        let mut canvas = Canvas::new(WIDTH, HEIGHT);
        while tasks.draw(&mut canvas, 0.03) {}
        let (left, middle) = (|c: &Canvas| c.pixels()[(300 * WIDTH + 40) as usize], HEADER as i32 + 20);
        let before = canvas.pixels()[(middle * WIDTH) as usize..][..WIDTH as usize].to_vec();
        assert_eq!(left(&canvas), 0xFFFF_FFFF);
        tasks.go(Page::Programs);
        tasks.draw(&mut canvas, 0.06);
        let moved = (-tasks.slide.x * WIDTH as f32 + WIDTH as f32) as usize;
        let now = &canvas.pixels()[(middle * WIDTH) as usize..][..WIDTH as usize];
        assert!(moved > 20 && now[..200] == before[moved..moved + 200], "the old page is {moved} further");
        let mut frames = 0;
        while tasks.draw(&mut canvas, 1.0 / 180.0) {
            frames += 1;
            assert!(frames < 400);
        }
        assert!(tasks.leaving.is_none() && tasks.slide.x == 0.0);
        tasks.go(Page::Overview);
        tasks.go(Page::Overview);
        tasks.draw(&mut canvas, 0.0);
        assert!(tasks.slide.x < 0.0, "going back comes from the left");
    }

    /// Every page at several sizes, scrolled past both ends, with every spot clickable.
    #[test]
    fn pages_draw_at_any_size() {
        let _alone = crate::ALONE.lock();
        for page in [Page::Overview, Page::Programs, Page::Details, Page::Startup] {
            let mut tasks = Tasks::new(page);
            for (w, h) in [(620, 420), (940, 612), (1900, 1000)] {
                let mut canvas = Canvas::new(w, h);
                for scroll in [-500.0, 300.0, 1e9] {
                    tasks.scroll.go(scroll);
                    for _ in 0..40 {
                        tasks.draw(&mut canvas, 0.03);
                    }
                    let inside = |r: &Rect| r.h == 0.0 || (r.y > -1.0 && r.bottom() < h as f32 + 1.0);
                    assert!(tasks.hot.iter().all(|(r, _)| inside(r)), "{page:?} leaves a {w}x{h} window");
                }
            }
        }
    }
}
