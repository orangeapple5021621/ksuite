//! The window: a sidebar with search, and the page as cards of rows.

use crate::pages::{display, file, is_file, is_panel, panel, sidebar, Page, INDEX};
use crate::rows::{Act, Change, Chart, Control, Group, Row, Shape};
use crate::worker;
use kit::canvas::Cut;
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Icon, Input, Rect, Scroll, Shelf, Spring, Stretch, Style, Text, Win};
use std::collections::HashMap;
use std::sync::Arc;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::SC_MINIMIZE;

/// Another start of the program asks this one to show a page.
const TICK: usize = 1;
/// Reads a page again and again whose values never rest.
const LIVE: usize = 2;

pub const WIDTH: i32 = 900;
pub const HEIGHT: i32 = 690;
/// The size of the Control Panel.
pub const PANEL: (i32, i32) = (1000, 720);
/// The size of the window about files.
pub const FILE: (i32, i32) = (560, 690);

const SIDE: f32 = 208.0;
const HEADER: f32 = 58.0;
const EDGE: f32 = 24.0;
const ROW: f32 = 50.0;
/// What every further line of a note adds to its row, and how many there may be.
const LINE: f32 = 16.0;
const LINES: usize = 6;
const TITLE: f32 = 34.0;
const GAP: f32 = 16.0;
/// The height of an entry in the sidebar, if there is room for it.
const ITEM: f32 = 37.0;
const ITEMS_TOP: f32 = 66.0;
const CHOICE: f32 = 32.0;
const SLIDER: f32 = 190.0;
const FIELD: f32 = 250.0;
/// The least width of a tile, its height, and what lies between two; then the same for a card.
const TILE: (f32, f32, f32) = (225.0, 62.0, 6.0);
const CARD: (f32, f32, f32) = (330.0, 118.0, 8.0);
/// How large their pictures are, and those in the sidebar.
const PICTURES: (f32, f32, f32) = (32.0, 48.0, 20.0);
/// How many lines of words a tile has room for.
const TILE_LINES: usize = 3;
/// The same for one with a picture, and how tall the picture is.
const CHART: (f32, f32, f32) = (136.0, 188.0, 12.0);
const PICTURE: f32 = 116.0;
/// Where the words of a row begin.
const LEFT: f32 = 50.0;
const SURE: &str = "Sure?";

const STRONG: Style = Style::ui(13.5, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const SMALL: Style = Style::ui(11.5, 400);
const LABEL: Style = Style::ui(12.0, 600);

/// A row by its group and its place in it.
type At = (usize, usize);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    /// From a tool back to all of them.
    Up,
    Find,
    Page(usize),
    Row(At),
    Slider(At),
    Field(At),
    /// One of several buttons in a row: a segment, a colour or Remove.
    Part(At, usize),
    Choice(usize),
    Keep,
    GoBack,
}

/// The list of choices that hangs from a row.
struct Menu {
    at: At,
    open: Spring,
    scroll: Spring,
}

impl Menu {
    fn new(at: At, scroll: f32) -> Self {
        Self { at, open: Spring { x: 0.0, v: 0.0, to: 1.0 }, scroll: Spring::at(scroll) }
    }
}

/// The room a group takes up. It changes smoothly when rows come and go, and what is below follows.
struct Room {
    /// What is left of groups above that are gone.
    lead: Spring,
    height: Spring,
    /// The note of each row, broken to the room beside its control.
    notes: Vec<Vec<String>>,
}

/// The page that was there before, while it makes way.
struct Leaving {
    picture: Cut,
    title: String,
    down: f32,
    way: Spring,
    /// How long it stays if the next page takes its time.
    patience: f32,
}

/// How far a new page glides to its place.
const GLIDE: f32 = 30.0;
/// The pause between one card and the next as they arrive.
const STAGGER: f32 = 0.035;
/// Seconds until a page that is still being read says so.
const PATIENCE: f32 = 0.7;

/// From 0 to 1 without overshooting, quick at first, as long as `seconds` is counted from 0.
fn settled(seconds: f32) -> f32 {
    let t = seconds.max(0.0) * 15.0;
    1.0 - (1.0 + t) * (-t).exp()
}

fn mixed(from: f32, to: f32, part: f32) -> f32 {
    from + (to - from) * part
}

pub struct View {
    page: Page,
    /// The pages that led here, in the Control Panel.
    trail: Vec<Page>,
    groups: Vec<Group>,
    /// Where each search result leads; empty while a page is shown.
    leads: Vec<(Page, &'static str)>,
    /// The group with those results.
    results: usize,
    /// The installed programs, once their page was open, for the search.
    apps: Vec<Row>,
    /// The page has not arrived yet.
    waiting: bool,
    /// For how many seconds. Most pages come before anybody notices.
    waited: f32,
    text: Text,
    find: Input,
    hot: Vec<(Rect, Hot)>,
    over: Option<Hot>,
    /// Switches, sliders and segments glide to where they are set.
    knobs: HashMap<At, Spring>,
    marker: Stretch,
    /// The chosen page's icon hops a little.
    hop: Spring,
    rooms: Vec<Room>,
    /// The page has to be photographed before the next one is drawn, as it goes this way: up or down.
    turning: Option<(f32, String)>,
    leaving: Option<Leaving>,
    /// The seconds since the page arrived, and the side it comes from.
    arrived: f32,
    from: f32,
    scroll: Scroll,
    menu: Option<Menu>,
    /// The list that was closed last, while it folds up.
    folding: Option<Menu>,
    /// Everything the cursor is on or was on a moment ago.
    glows: Vec<(Hot, Spring)>,
    /// What the button is held on, and how much it gives.
    held: Option<Hot>,
    give: Spring,
    /// The button went down here and not in a window that has closed since.
    pressed_here: bool,
    /// The row whose words are being typed.
    typing: Option<(At, Input)>,
    /// The slider that is being dragged.
    drag: Option<At>,
    asking: Option<At>,
    /// How much of the question shows, on the button that asks or asked last.
    asked: Option<(At, Spring)>,
    /// The setting a search led to, which lights up once.
    sought: Option<&'static str>,
    lit: Option<At>,
    light: Spring,
    icons: Shelf,
    /// The seconds in which a new picture on the screen still has to be confirmed.
    trial_left: fn() -> Option<u64>,
    size: (f32, f32),
}

impl View {
    pub fn new(page: Page) -> Self {
        let mut view = Self {
            page,
            trail: Vec::new(),
            groups: Vec::new(),
            leads: Vec::new(),
            results: 0,
            apps: Vec::new(),
            waiting: true,
            waited: 0.0,
            text: Text::new(),
            find: Input::default(),
            hot: Vec::new(),
            over: None,
            knobs: HashMap::new(),
            marker: Stretch::default(),
            hop: Spring::default(),
            rooms: Vec::new(),
            turning: None,
            leaving: None,
            arrived: 0.0,
            from: 1.0,
            scroll: Scroll::default(),
            menu: None,
            folding: None,
            glows: Vec::new(),
            held: None,
            give: Spring::default(),
            pressed_here: false,
            typing: None,
            drag: None,
            asking: None,
            asked: None,
            sought: worker::sought(),
            lit: None,
            light: Spring::default(),
            icons: Shelf::new(32),
            trial_left: display::seconds_left,
            size: (WIDTH as f32, HEIGHT as f32),
        };
        let place = view.seat() as f32;
        view.marker.jump(place, place + 1.0);
        view
    }

    /// The entry of the sidebar that the page belongs to.
    fn seat(&self) -> usize {
        let place = |page: Page| sidebar().iter().position(|entry| entry.0 == page);
        std::iter::once(self.page).chain(self.trail.iter().rev().copied()).chain(self.page.above()).find_map(place).unwrap_or(0)
    }

    /// The page that is one step back.
    fn above(&self) -> Option<Page> {
        self.trail.last().copied().or(self.page.above())
    }

    fn go(&mut self, page: Page) {
        self.trail.clear();
        self.turn_to(page);
    }

    /// Goes where something on this page leads, so that there is a way back to it.
    fn go_on(&mut self, page: Page) {
        if is_panel() && page != self.page {
            self.trail.push(self.page);
        }
        self.turn_to(page);
    }

    fn turn_to(&mut self, page: Page) {
        let title = self.title().to_string();
        let (is_back, is_new) = (self.page.above() == Some(page), page != self.page || !self.find.is_empty());
        let before = self.marker.low.to;
        self.page = page;
        let place = self.seat() as f32;
        if is_new {
            self.from = if is_back || place < before { -1.0 } else { 1.0 };
            self.turning = Some((-self.from, title));
            self.hop.v = 9.0;
        }
        self.marker.go(place, place + 1.0);
        self.find.clear();
        self.leads.clear();
        self.groups.clear();
        (self.waiting, self.waited) = (true, 0.0);
        self.scroll = Scroll::default();
        (self.menu, self.folding, self.asking, self.asked) = (None, None, None, None);
        (self.lit, self.drag, self.typing, self.held) = (None, None, None, None);
        self.hot.clear();
        worker::load(page);
    }

    /// Takes a page that was read; one that is shown already only moves what is different.
    fn show(&mut self, groups: Vec<Group>) {
        let old = std::mem::replace(&mut self.groups, groups);
        // What was drawn last may be gone; the next frame says what can be clicked.
        self.hot.clear();
        let kind = |at: At| self.groups.get(at.0).and_then(|group| group.rows.get(at.1)).map(|row| &row.control);
        self.typing.take_if(|(at, _)| !matches!(kind(*at), Some(Control::Field { .. })));
        self.drag.take_if(|at| !matches!(kind(*at), Some(Control::Level(..))));
        self.folding.take_if(|menu| !matches!(kind(menu.at), Some(Control::Pick { .. })));
        if let (Page::Apps, Some(installed)) = (self.page, self.groups.last()) {
            self.apps = installed.rows.clone();
        }
        if self.waiting {
            self.waiting = false;
            self.arrived = 0.0;
            self.settle(&[]);
        } else {
            self.settle(&old);
        }
        if let Some(title) = self.sought.take() {
            self.lit = places(&self.groups).find(|at| self.row(*at).title == title);
            self.light = Spring { x: 1.0, v: 0.0, to: 0.0 };
            if let Some(at) = self.lit {
                let area = self.layout().1.into_iter().find(|(place, _)| *place == at);
                self.scroll.go(area.map_or(0.0, |(_, r)| r.y - HEADER - self.size.1 * 0.3));
            }
        }
    }

    /// Lets everything that was there before move from where it is, and the rest start in its place.
    /// Rows are known by their names, as others may come and go above them.
    fn settle(&mut self, old: &[Group]) {
        let (knobs, rooms) = (std::mem::take(&mut self.knobs), std::mem::take(&mut self.rooms));
        let was = |g: usize, r: usize| -> Option<At> {
            let (group, title) = (&self.groups[g].title, &self.groups[g].rows[r].title);
            let old_group = old.iter().position(|was| was.title == *group)?;
            let rows = &old[old_group].rows;
            let same = |i: &usize| rows.get(*i).is_some_and(|row| row.title == *title);
            Some((old_group, Some(r).filter(same).or_else(|| (0..rows.len()).find(same))?))
        };
        for (g, group) in self.groups.iter().enumerate() {
            for (r, row) in group.rows.iter().enumerate() {
                let Some(to) = resting(&row.control) else { continue };
                let start = if matches!(row.control, Control::Meter(..)) { 0.0 } else { to };
                let knob = was(g, r).and_then(|at| knobs.get(&at)).copied().unwrap_or(Spring::at(start));
                self.knobs.insert((g, r), Spring { to, ..knob });
            }
        }
        let mut next = 0;
        for group in &self.groups {
            let notes = notes_of(&mut self.text, group, self.size.0);
            let height = Spring::at(height_of(group, &notes, room_in(self.size.0)));
            let found = old[next.min(old.len())..].iter().position(|was| was.title == group.title).map(|at| at + next);
            self.rooms.push(match found {
                Some(at) => {
                    let gone: f32 = rooms[next..at].iter().map(|room| room.lead.x + room.height.x).sum();
                    next = at + 1;
                    let (lead, now) = (rooms[at].lead, rooms[at].height);
                    Room { lead: Spring { x: lead.x + gone, to: 0.0, ..lead }, height: Spring { to: height.to, ..now }, notes }
                }
                None if old.is_empty() => Room { lead: Spring::default(), height, notes },
                None => Room { lead: Spring::default(), height: Spring { x: 0.0, ..height }, notes },
            });
        }
    }

    fn title(&self) -> &'static str {
        if self.find.is_empty() { self.page.looks().0 } else { "Search" }
    }

    fn row(&self, (g, r): At) -> &Row {
        &self.groups[g].rows[r]
    }

    fn search(&mut self) {
        (self.menu, self.asking, self.lit, self.typing, self.drag) = (None, None, None, None, None);
        (self.folding, self.asked, self.held) = (None, None, None);
        self.scroll = Scroll::default();
        if self.find.is_empty() {
            self.turning = Some((1.0, "Search".into()));
            self.from = -1.0;
            return self.go(self.page);
        }
        let was_page = self.leads.is_empty() || self.waiting;
        let (leads, mut groups) = found(self.find.text(), &self.apps);
        self.results = 0;
        let items = if is_panel() { panel::found(seeking(self.find.text())) } else { Vec::new() };
        if !items.is_empty() {
            groups.insert(0, Group::tiles("", items));
            groups[1].title = "Settings".into();
            self.results = 1;
        }
        groups.retain(|group| !group.rows.is_empty());
        self.leads = leads;
        let old = std::mem::replace(&mut self.groups, groups);
        self.hot.clear();
        self.waiting = false;
        self.settle(if was_page { &[] } else { &old });
        // Results have to be there at once while somebody types.
        self.arrived = 1.0;
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    /// Shows a change at once, carries it out, and then asks Windows what really happened.
    fn change(&mut self, at: At, change: Change) {
        let row = &mut self.groups[at.0].rows[at.1];
        match (&mut row.control, change.clone()) {
            (Control::Pick { chosen, .. } | Control::Colours { chosen, .. }, Change::Pick(new)) if *chosen == new => return,
            (Control::Switch(on), Change::On(new)) => *on = new,
            (Control::Level(level, _), Change::Level(new)) => *level = new,
            (Control::Field { text, .. }, Change::Text(new)) => *text = new,
            (Control::Pick { chosen, .. } | Control::Colours { chosen, .. }, Change::Pick(new)) => *chosen = new,
            _ => {}
        }
        if let (Some(knob), Some(to)) = (self.knobs.get_mut(&at), resting(&row.control)) {
            knob.to = to;
        }
        if let Some(act) = &row.act {
            worker::change(act, change);
        }
        if self.leads.is_empty() && self.drag.is_none() {
            worker::load(self.page);
        }
    }

    fn click(&mut self, win: Win, hot: Hot) {
        let asked = self.asking.take();
        let menu = self.menu.take();
        self.fold(menu.as_ref());
        self.typing.take_if(|(at, _)| hot != Hot::Field(*at));
        match hot {
            Hot::Close => self.quit(),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::Up => self.go_up(),
            Hot::Page(i) => self.go(sidebar()[i].0),
            Hot::Find | Hot::Slider(_) | Hot::Field(_) => {}
            Hot::Keep => self.decide(display::keep),
            Hot::GoBack => self.decide(display::go_back),
            Hot::Choice(i) => {
                if let Some(menu) = menu {
                    self.change(menu.at, Change::Pick(i));
                }
            }
            Hot::Part(at, i) => match self.row(at).control {
                Control::Careful(_) if asked != Some(at) => {
                    self.asking = Some(at);
                    self.asked = Some((at, Spring::default()));
                }
                Control::Careful(_) => self.change(at, Change::Press),
                _ => self.change(at, Change::Pick(i)),
            },
            Hot::Row(at) => match self.row(at).control {
                _ if at.0 == self.results && at.1 < self.leads.len() => {
                    let (page, title) = self.leads[at.1];
                    self.go_on(page);
                    self.sought = Some(title);
                }
                Control::Switch(on) => self.change(at, Change::On(!on)),
                Control::Pick { chosen, .. } if menu.is_none_or(|menu| menu.at != at) => {
                    let start = (chosen as f32 - 3.0).max(0.0) * CHOICE;
                    self.menu = Some(Menu::new(at, start));
                }
                Control::Button(_) | Control::Link | Control::Fold(_) | Control::Ways(_) => self.change(at, Change::Press),
                Control::Field { ref text, .. } => self.typing = Some((at, Input::new(text, text.len()))),
                _ => {}
            },
        }
    }

    fn fold(&mut self, menu: Option<&Menu>) {
        self.folding = menu.map(|menu| Menu { at: menu.at, open: Spring { to: 0.0, ..menu.open }, scroll: menu.scroll });
    }

    /// In a long list of choices a letter leads to the next one that starts with it.
    fn jump(&mut self, letter: char) {
        let Some(menu) = &mut self.menu else { return };
        let Control::Pick { options, .. } = &self.groups[menu.at.0].rows[menu.at.1].control else { return };
        let starts = |i: &usize| options[*i].to_lowercase().starts_with(letter.to_lowercase().next().unwrap_or(letter));
        let first = (menu.scroll.to / CHOICE).round() as usize + 1;
        if let Some(i) = (first..options.len()).chain(0..first.min(options.len())).find(starts) {
            menu.scroll.to = i as f32 * CHOICE;
        }
    }

    /// Answers whether a new picture stays, on the worker like every other change.
    fn decide(&mut self, answer: fn()) {
        let act: Act = Arc::new(move |_| answer());
        worker::change(&act, Change::Press);
        worker::load(self.page);
    }

    /// From a tool back to all of them, or to where one came from.
    fn go_up(&mut self) {
        if let Some(above) = self.above().filter(|_| self.find.is_empty()) {
            self.turning = Some((1.0, self.title().to_string()));
            let mut trail = std::mem::take(&mut self.trail);
            trail.pop();
            self.page = above;
            self.trail = trail;
            self.turn_to(above);
            self.from = -1.0;
        }
    }

    fn quit(&self) {
        display::go_back();
        kit::window::quit();
    }

    fn slide(&mut self, x: f32) {
        let Some(at) = self.drag else { return };
        let track = self.track(at);
        self.change(at, Change::Level(((x - track.x) / track.w).clamp(0.0, 1.0)));
        if let Some(knob) = self.knobs.get_mut(&at) {
            knob.jump(knob.to);
        }
    }

    fn key(&mut self, win: Win, key: u16) {
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.typing.is_some() => self.typing = None,
            VK_RETURN if self.typing.is_some() => {
                if let Some((at, input)) = self.typing.take() {
                    self.change(at, Change::Text(input.text().trim().to_string()));
                }
            }
            _ if self.typing.is_some() => {
                if let Some((_, input)) = &mut self.typing {
                    input.key(key);
                }
            }
            VK_ESCAPE if self.menu.is_some() => {
                let menu = self.menu.take();
                self.fold(menu.as_ref());
            }
            VK_ESCAPE if !self.find.is_empty() => {
                self.find.clear();
                self.search();
            }
            VK_ESCAPE if self.above().is_some() => self.go_up(),
            VK_BACK if self.find.is_empty() && self.above().is_some() => self.go_up(),
            VK_ESCAPE => self.quit(),
            VK_RETURN if !self.find.is_empty() => {
                let first = places(&self.groups).next();
                if let Some(first) = first {
                    self.click(win, Hot::Row(first));
                }
            }
            VK_TAB => {
                let entries = sidebar();
                if entries.is_empty() {
                    return;
                }
                let step = if kit::window::key_down(VK_SHIFT) { entries.len() - 1 } else { 1 };
                self.go(entries[(self.seat() + step) % entries.len()].0);
            }
            VK_DOWN => self.scroll.go(self.scroll.goal() + ROW),
            VK_UP => self.scroll.go(self.scroll.goal() - ROW),
            VK_NEXT => self.scroll.go(self.scroll.goal() + ROW * 8.0),
            VK_PRIOR => self.scroll.go(self.scroll.goal() - ROW * 8.0),
            _ if is_file() => {}
            _ => {
                let before = self.find.text().to_string();
                self.find.key(key);
                if self.find.text() != before {
                    self.search();
                }
            }
        }
    }

    /// The groups, the rows and the full height of the page, before scrolling.
    fn layout(&self) -> (Vec<Rect>, Vec<(At, Rect)>, f32) {
        let (x, w) = (side() + EDGE, room_in(self.size.0));
        let (mut blocks, mut rows, mut y) = (Vec::new(), Vec::new(), HEADER + 2.0);
        for ((g, group), room) in self.groups.iter().enumerate().zip(&self.rooms) {
            y += room.lead.x.max(0.0);
            let block = Rect::new(x, y, w, room.height.x.max(0.0));
            rows.extend(cells(group, &room.notes, w).into_iter().enumerate().map(|(r, cell)| ((g, r), Rect { x: x + cell.x, y: y + cell.y, ..cell })));
            blocks.push(block);
            y = block.bottom();
        }
        (blocks, rows, y - HEADER + 8.0)
    }

    fn track(&self, at: At) -> Rect {
        let (_, rows, _) = self.layout();
        let row = rows.iter().find(|(place, _)| *place == at).map_or(Rect::default(), |(_, r)| *r);
        track_in(Rect { y: row.y - self.scroll.x(), ..row })
    }
}

fn track_in(row: Rect) -> Rect {
    Rect::new(row.right() - 66.0 - SLIDER, row.centre().1 - 2.5, SLIDER, 5.0)
}

fn title_of(group: &Group) -> f32 {
    if group.title.is_empty() { 0.0 } else { TITLE }
}

/// Every line has to be as thin as one point of the screen, so nothing here follows the size of text and apps.
fn squares(c: &mut Canvas, chart: Chart, area: Rect) {
    let area = c.grow(area);
    let area = Rect::new(area.x.round(), area.y.round(), area.w.round(), area.h.round());
    let grey = |value: u32| rgb(value * 0x010101);
    let shown = |values: [u32; 4]| {
        let side = (area.w / 4.0).min(area.h) * 0.62;
        let step = area.w / 4.0;
        values.into_iter().enumerate().map(move |(i, value)| (Rect::around(area.x + step * (i as f32 + 0.5), area.centre().1, side, side), grey(value)))
    };
    c.exactly(|c| match chart {
        Chart::Middle => {
            c.fill(area, 0.0, grey(0));
            (0..area.h as u32).step_by(2).for_each(|y| c.fill(Rect::new(area.x, area.y + y as f32, area.w, 1.0), 0.0, grey(255)));
            // Half the light of white, in the numbers of a picture.
            let side = area.h * 0.5;
            c.fill(Rect::around(area.centre().0, area.centre().1, side, side), 0.0, grey(188));
        }
        Chart::Dark => {
            c.fill(area, 0.0, grey(0));
            shown([6, 12, 20, 30]).for_each(|(place, ink)| c.fill(place, 0.0, ink));
        }
        Chart::Light => {
            c.fill(area, 0.0, grey(255));
            shown([252, 247, 240, 230]).for_each(|(place, ink)| c.fill(place, 0.0, ink));
        }
        Chart::Grey => {
            c.fill(area, 0.0, grey(128));
            shown([40, 90, 170, 220]).for_each(|(place, ink)| c.fill(place, 0.0, ink));
        }
    });
}

/// How wide the sidebar is, where there is one.
fn side() -> f32 {
    if is_file() { 0.0 } else { SIDE }
}

/// How wide the rows of a page are in a window.
fn room_in(window: f32) -> f32 {
    window - side() - EDGE * 2.0
}

/// Where the rows of a group lie, counted from its corner.
fn cells(group: &Group, notes: &[Vec<String>], w: f32) -> Vec<Rect> {
    let mut top = title_of(group);
    let (least, tall, gap) = match group.shape {
        Shape::Rows => {
            return notes.iter().map(|note| {
                let row = Rect::new(0.0, top, w, row_height(note));
                top = row.bottom();
                row
            }).collect();
        }
        Shape::Tiles => TILE,
        Shape::Cards => CARD,
        Shape::Charts => CHART,
    };
    let across = (((w + gap) / (least + gap)) as usize).max(1);
    let wide = (w - gap * (across - 1) as f32) / across as f32;
    (0..group.rows.len()).map(|i| Rect::new((i % across) as f32 * (wide + gap), top + (i / across) as f32 * (tall + gap), wide, tall)).collect()
}

fn height_of(group: &Group, notes: &[Vec<String>], w: f32) -> f32 {
    cells(group, notes, w).last().map_or(title_of(group), Rect::bottom) + GAP
}

fn row_height(note: &[String]) -> f32 {
    ROW + note.len().saturating_sub(1) as f32 * LINE
}

fn notes_of(text: &mut Text, group: &Group, window: f32) -> Vec<Vec<String>> {
    let w = room_in(window);
    if group.shape == Shape::Rows {
        return group.rows.iter().map(|row| lines_of(text, row, w)).collect();
    }
    let wide = cells(group, &[], w).first().map_or(w, |cell| cell.w);
    let room = if group.shape == Shape::Charts { wide - 28.0 } else { beside_sign(wide) };
    group.rows.iter().map(|row| broken(text, &row.note, SMALL, room, TILE_LINES - 1)).collect()
}

/// The room for words next to the picture of a tile that is `wide`.
fn beside_sign(wide: f32) -> f32 {
    (wide - 77.0).max(40.0)
}

/// Words in lines of that width, `most` of them at the most.
fn broken(text: &mut Text, words: &str, style: Style, room: f32, most: usize) -> Vec<String> {
    if words.is_empty() || text.width(words, style) <= room {
        return vec![words.into()];
    }
    let starts: Vec<usize> = text.rows(words, style, room).into_iter().map(|start| start as usize).collect();
    let ends = starts.iter().skip(1).copied().chain([words.len()]);
    let mut lines: Vec<String> = starts.iter().zip(ends).map(|(from, to)| words[*from..to].trim_end().to_string()).collect();
    if lines.len() > most {
        lines.truncate(most - 1);
        lines.push(text.fit(&words[starts[most - 1]..], style, room));
    }
    lines
}

/// The note of a row of width `w` in as many lines as it needs next to the control.
fn lines_of(text: &mut Text, row: &Row, w: f32) -> Vec<String> {
    if row.note.is_empty() {
        return Vec::new();
    }
    let room = (w - LEFT - beside(text, &row.control, w) - 16.0).max(40.0);
    let has_room = matches!(&row.control, Control::Value(value) if value.is_empty());
    broken(text, &row.note, SMALL, room, if has_room { usize::MAX } else { LINES })
}

/// How much of the right end of a row its control takes at rest.
fn beside(text: &mut Text, control: &Control, w: f32) -> f32 {
    let mut wide = |words: &str, most: f32| text.width(words, PLAIN).min(w * most);
    18.0 + match control {
        Control::Value(value) => wide(value, 0.6),
        Control::Switch(_) => 38.0,
        Control::Level(..) => SLIDER + 48.0,
        Control::Pick { options, .. } if is_short(options) => {
            (options.iter().map(|option| wide(option, 1.0)).fold(0.0, f32::max) + 26.0) * options.len() as f32 + 4.0
        }
        Control::Pick { options, chosen } => 18.0 + options.get(*chosen).map_or(0.0, |option| wide(option, 0.55)),
        Control::Colours { options, .. } => options.len() as f32 * 28.0,
        // As wide as it is while somebody types in it.
        Control::Field { .. } => FIELD,
        Control::Meter(_, value) => 164.0 + wide(value, 1.0),
        Control::Button(label) | Control::Careful(label) => text.width(label, LABEL) + 28.0,
        Control::Link | Control::Fold(_) | Control::Ways(_) | Control::Chart(_) => 12.0,
    }
}

/// Low windows still have room for all pages.
fn item_height(window: f32) -> f32 {
    ((window - ITEMS_TOP - 10.0) / sidebar().len() as f32).clamp(22.0, ITEM)
}

fn places(groups: &[Group]) -> impl Iterator<Item = At> + '_ {
    groups.iter().enumerate().flat_map(|(g, group)| (0..group.rows.len()).map(move |r| (g, r)))
}

/// Where the moving part of a control comes to rest.
fn resting(control: &Control) -> Option<f32> {
    Some(match control {
        Control::Switch(on) => *on as u8 as f32,
        Control::Level(at, _) | Control::Meter(at, _) => *at,
        Control::Pick { chosen, .. } => *chosen as f32,
        _ => return None,
    })
}

/// A few short choices fit next to each other; more of them hang from the row as a list.
fn is_short(options: &[String]) -> bool {
    options.len() <= 3 && options.iter().all(|option| option.chars().count() <= 9)
}

/// Whether every word of the search begins one of a text.
fn seeking(query: &str) -> impl Fn(&str) -> bool {
    let query = query.to_lowercase();
    move |text| {
        let text = text.to_lowercase();
        let begins = |at: usize| !text[..at].ends_with(char::is_alphanumeric);
        query.split_whitespace().all(|part| text.match_indices(part).any(|(at, _)| begins(at)))
    }
}

/// Settings that fit the search, and then `apps`.
fn found(query: &str, apps: &[Row]) -> (Vec<(Page, &'static str)>, Vec<Group>) {
    let fits = seeking(query);
    let query = query.to_lowercase();
    let mut own: Vec<_> = INDEX.iter().filter(|(title, others, page)| fits(&format!("{title} {others} {}", page.looks().0))).collect();
    own.sort_by_key(|(title, ..)| !title.to_lowercase().starts_with(query.trim()));
    let leads = own.iter().map(|(title, _, page)| (*page, *title)).collect();
    let result = |(title, _, page): &&(&'static str, &str, Page)| {
        let (name, glyph) = page.looks();
        Row::link(glyph, *title, "").note(name)
    };
    let mut groups = vec![Group::new("", own.iter().map(result).collect())];
    let programs: Vec<Row> = apps.iter().filter(|row| fits(&row.title)).cloned().collect();
    if !programs.is_empty() {
        groups.push(Group::new("Installed", programs));
    }
    (leads, groups)
}

impl kit::View for View {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(worker::LOADED, ..) => {
                let Some((page, groups)) = worker::take() else { return };
                if page == self.page && self.leads.is_empty() && self.find.is_empty() && self.drag.is_none() {
                    self.show(groups);
                    match self.page.rests() {
                        Some(pause) => win.timer(LIVE, pause, pause / 5),
                        None => win.stop_timer(LIVE),
                    }
                }
                if (self.trial_left)().is_some() {
                    win.timer(TICK, 250, 0);
                }
            }
            Event::User(worker::GO, page, item) => {
                if let Some(page) = Page::all().find(|known| *known as usize == page) {
                    self.go_on(page);
                    // An item comes as its place among all of them, one higher, if another program sent it.
                    let row = (item as usize).checked_sub(1).and_then(panel::row_of).filter(|row| !row.is_empty());
                    self.sought = worker::sought().or(row);
                }
            }
            Event::Up(Button::Back, ..) => self.go_up(),
            Event::Timer(LIVE) => {
                // Once more after the last change, too: only that page knows that it was the last.
                if !self.waiting {
                    worker::load(self.page);
                }
                return;
            }
            Event::Timer(TICK) => match (self.trial_left)() {
                Some(0) => {
                    win.stop_timer(TICK);
                    self.decide(display::go_back);
                }
                Some(_) => {}
                None => win.stop_timer(TICK),
            },
            Event::Active(true) if self.find.is_empty() && !self.waiting => return worker::load(self.page),
            Event::Shown(false) => return kit::window::trim_memory(),
            Event::Move(x, _) if self.drag.is_some() => self.slide(x),
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => (self.over, self.held) = (None, None),
            Event::Down(Button::Left, x, y) => {
                self.held = self.at(x, y);
                self.pressed_here = true;
                self.give.to = 1.0;
                let Some(Hot::Slider(at)) = self.held else { return win.redraw() };
                self.drag = Some(at);
                win.capture(true);
                self.slide(x);
            }
            Event::Up(Button::Left, ..) if !std::mem::take(&mut self.pressed_here) => return,
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                self.give.to = 0.0;
                if self.drag.take().is_some() {
                    worker::load(self.page);
                } else if let Some(hot) = self.at(x, y) {
                    if self.held == Some(hot) {
                        self.click(win, hot);
                    }
                } else {
                    self.asking = None;
                    let menu = self.menu.take();
                    self.fold(menu.as_ref());
                }
            }
            Event::Wheel(turns) => match &mut self.menu {
                Some(menu) => menu.scroll.to -= turns * CHOICE * 2.0,
                None => {
                    let most = (self.layout().2 - (self.size.1 - HEADER)).max(0.0);
                    self.scroll.wheel(-turns * ROW * 2.0, most);
                }
            },
            Event::Key(key) => self.key(win, key),
            Event::Char(c) if self.typing.is_some() => {
                if let Some((_, input)) = &mut self.typing {
                    input.char(c);
                }
            }
            Event::Char(c) if self.menu.is_some() => self.jump(c),
            Event::Char(c) if !c.is_control() && !is_file() => {
                self.find.char(c);
                self.search();
            }
            Event::Resized => {}
            Event::Close => self.quit(),
            _ => return,
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.menu.is_none() && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }
}

impl View {
    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        if w != self.size.0 {
            for (group, room) in self.groups.iter().zip(&mut self.rooms) {
                room.notes = notes_of(&mut self.text, group, w);
                room.height = Spring::at(height_of(group, &room.notes, room_in(w)));
            }
        }
        self.size = (w, h);
        let area = Rect::new(side(), HEADER, w - side(), h - HEADER);
        if let Some((down, title)) = self.turning.take() {
            self.leaving = Some(Leaving { picture: c.cut(area), title, down, way: Spring::default(), patience: 0.3 });
        }
        let mut moving = self.step(dt);
        let (blocks, rows, full) = self.layout();
        moving |= self.scroll.step(dt, (full - area.h).max(0.0));

        c.clear(theme::page());
        self.hot.clear();
        let mut rows = rows.into_iter().peekable();
        c.clipped(area, |c| {
            for (g, block) in blocks.into_iter().enumerate() {
                let there = settled(self.arrived - g.min(8) as f32 * STAGGER);
                moving |= there < 0.999;
                let shift = (1.0 - there) * GLIDE * self.from - self.scroll.x();
                let block = Rect { y: (block.y + shift).round(), ..block };
                let own: Vec<(At, Rect)> = std::iter::from_fn(|| rows.next_if(|((of, _), _)| *of == g)).collect();
                if block.bottom() > area.y && block.y < area.bottom() {
                    c.clipped(block, |c| self.draw_group(c, g, block, own, there));
                }
            }
            if let Some(old) = &self.leaving {
                let way = old.way.x.clamp(0.0, 1.0);
                c.paste(&old.picture, area.x as i32, (area.y + old.down * GLIDE * way) as i32, 1.0 - way);
            }
        });
        for (r, _) in &mut self.hot {
            let (top, bottom) = (r.y.max(area.y), r.bottom().min(area.bottom()));
            (r.y, r.h) = (top, (bottom - top).max(0.0));
        }
        if full > area.h && !self.waiting {
            let long = (area.h * area.h / full).max(28.0);
            let y = area.y + (area.h - long) * (self.scroll.x() / (full - area.h)).clamp(0.0, 1.0);
            c.fill(Rect::new(w - 9.0, y + 3.0, 4.0, long - 6.0), 2.0, theme::shade(40).fade(settled(self.arrived)));
        }
        let (words, there) = if self.waiting { ("One moment\u{2026}", ((self.waited - PATIENCE) / 0.3).clamp(0.0, 1.0)) } else { ("Nothing found", 1.0) };
        if self.groups.iter().all(|group| group.rows.is_empty()) && there > 0.0 {
            self.text.draw(c, words, PLAIN, (area.centre().0, area.y + 60.0), Align::Centre, theme::muted().fade(there));
        }
        if !is_file() {
            self.sidebar(c, h);
        }
        self.header(c, w);
        moving |= self.choices(c, dt);
        self.trial(c, w, h);
        moving | self.icons.is_waiting()
    }

    /// Moves everything on by `dt`. Returns true while something is on its way.
    fn step(&mut self, dt: f32) -> bool {
        let mut moving = self.marker.step(dt) | self.hop.step(dt, 0.34, 0.5) | self.icons.collect();
        for knob in self.knobs.values_mut() {
            moving |= knob.step(dt, 0.28, 0.8);
        }
        for room in &mut self.rooms {
            moving |= room.lead.step(dt, 0.32, 0.92) | room.height.step(dt, 0.32, 0.92);
        }
        if self.lit.is_some() {
            moving |= self.light.step(dt, 1.6, 1.0);
        }
        if self.waiting {
            self.waited += dt;
            moving |= self.waited < PATIENCE + 0.3;
        } else {
            self.arrived += dt;
        }
        if let Some(old) = &mut self.leaving {
            old.patience -= dt;
            if !self.waiting || old.patience < 0.0 {
                old.way.to = 1.0;
            }
            old.way.step(dt, 0.2, 1.0);
            moving = true;
        }
        self.leaving.take_if(|old| old.way.x == 1.0);

        for (_, glow) in &mut self.glows {
            glow.to = 0.0;
        }
        if let Some(over) = self.over {
            match self.glows.iter_mut().find(|(hot, _)| *hot == over) {
                Some((_, glow)) => glow.to = 1.0,
                None => self.glows.push((over, Spring { x: 0.0, v: 0.0, to: 1.0 })),
            }
        }
        for (_, glow) in &mut self.glows {
            moving |= glow.step(dt, if glow.to > 0.0 { 0.1 } else { 0.24 }, 1.0);
        }
        self.glows.retain(|(_, glow)| glow.x > 0.0 || glow.to > 0.0);
        moving |= self.give.step(dt, 0.2, 0.72);
        if let Some((at, asks)) = &mut self.asked {
            asks.to = (self.asking == Some(*at)) as u8 as f32;
            moving |= asks.step(dt, 0.26, 0.86);
        }
        moving
    }

    /// How much of the light under the cursor is on something.
    fn glow(&self, hot: Hot) -> f32 {
        self.glows.iter().find(|(lit, _)| *lit == hot).map_or(0.0, |(_, glow)| glow.x.clamp(0.0, 1.0))
    }

    /// How far something gives under the button that is held on it.
    fn pressed(&self, hot: Hot) -> f32 {
        if self.held == Some(hot) { self.give.x.max(0.0) } else { 0.0 }
    }

    fn draw_group(&mut self, c: &mut Canvas, g: usize, block: Rect, rows: Vec<(At, Rect)>, there: f32) {
        let head = title_of(&self.groups[g]);
        if head > 0.0 {
            self.text.draw(c, &self.groups[g].title, STRONG, (block.x + 4.0, block.y + head / 2.0 - 2.0), Align::Left, theme::ink());
        }
        let card = Rect { y: block.y + head, h: block.h - head - GAP, ..block };
        if self.groups[g].shape != Shape::Rows {
            let top = rows.first().map_or(0.0, |(_, r)| r.y);
            for (at, r) in rows {
                let r = Rect { y: card.y + r.y - top, ..r };
                if r.bottom() <= HEADER || r.y >= self.size.1 {
                    continue;
                }
                match self.groups[g].rows[at.1].control {
                    Control::Chart(chart) => self.draw_chart(c, at, chart, r),
                    _ => self.draw_tile(c, at, r),
                }
            }
        } else if card.h > 1.0 {
            card_behind(c, card);
            let top = rows.first().map_or(0.0, |(_, r)| r.y);
            c.clipped(card.inset(1.0), |c| {
                for (at, r) in rows {
                    let r = Rect { y: card.y + r.y - top, ..r };
                    if r.y < card.bottom() && r.bottom() > HEADER && r.y < self.size.1 {
                        self.draw_row(c, at, r);
                    }
                }
            });
        }
        // Drawn over with the colour of the page, a card fades without being drawn twice.
        if there < 1.0 {
            c.fill(Rect { x: block.x - 4.0, w: block.w + 8.0, ..block }, 0.0, theme::page().fade(1.0 - there));
        }
    }

    fn header(&mut self, c: &mut Canvas, w: f32) {
        let y = HEADER / 2.0 + 1.0;
        let (place, style) = ((side() + EDGE + 3.0, y), Style::ui(19.0, 600));
        let gone = self.leaving.as_ref().map_or(1.0, |old| old.way.x.clamp(0.0, 1.0));
        if let Some(old) = &self.leaving {
            self.text.draw(c, &old.title, style, place, Align::Left, theme::ink().fade(1.0 - gone));
        }
        let mut place = place;
        if self.above().is_some() && self.find.is_empty() {
            let area = Rect::around(place.0 + 9.0, y, 30.0, 30.0);
            c.fill(area.inset(self.pressed(Hot::Up) * 2.0), 10.0, theme::hover().fade(self.glow(Hot::Up)));
            self.text.draw(c, "\u{E76B}", Style::icon(13.0), area.centre(), Align::Centre, theme::ink().fade(gone));
            self.hot.push((area, Hot::Up));
            place.0 += 32.0;
        }
        self.text.draw(c, self.title(), style, place, Align::Left, theme::ink().fade(gone));
        for (i, (hot, glyph)) in [(Hot::Close, "\u{E8BB}"), (Hot::Minimise, "\u{E921}")].into_iter().enumerate() {
            let area = Rect::around(w - EDGE - 12.0 - i as f32 * 36.0, y, 32.0, 32.0);
            c.fill(area.inset(self.pressed(hot) * 2.0), 10.0, theme::hover().fade(self.glow(hot)));
            self.text.draw(c, glyph, Style::icon(11.0), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, hot));
        }
    }

    fn sidebar(&mut self, c: &mut Canvas, h: f32) {
        c.fill(Rect::new(0.0, 0.0, SIDE, h), 0.0, theme::pick(rgb(0xECECEF), theme::side()));
        c.fill(Rect::new(SIDE - 1.0, 0.0, 1.0, h), 0.0, theme::line().fade(0.6));
        let field = Rect::new(12.0, 15.0, SIDE - 24.0, 32.0);
        c.fill(field, 10.0, theme::card());
        c.stroke(field, 10.0, 1.0, theme::line());
        self.text.draw(c, "\u{E721}", Style::icon(12.0), (field.x + 17.0, field.centre().1), Align::Centre, theme::muted());
        let inside = Rect::new(field.x + 33.0, field.y, field.w - 44.0, field.h);
        if self.find.is_empty() {
            self.text.draw(c, "Search", PLAIN, (inside.x, inside.centre().1 - 0.5), Align::Left, theme::faint());
        } else {
            let find = &self.find;
            let text = &mut self.text;
            c.clipped(inside, |c| find.draw(c, text, PLAIN, inside, theme::ink()));
        }
        self.hot.push((field, Hot::Find));

        let seeking = !self.find.is_empty();
        let item = item_height(h);
        let (from, to) = (self.marker.low.x * item, self.marker.high.x * item);
        let marker = Rect::new(12.0, ITEMS_TOP + from + 1.0, SIDE - 24.0, (to - from - 2.0).max(1.0));
        // The pictures have the highlight colour themselves.
        let has_art = is_panel();
        if !seeking {
            c.fill(marker, 10.0, if has_art { theme::shade(34) } else { theme::accent() });
        }
        let seat = self.seat();
        for (i, (page, title, glyph)) in sidebar().iter().enumerate() {
            let area = Rect::new(12.0, ITEMS_TOP + i as f32 * item + 1.0, SIDE - 24.0, item - 2.0);
            let y = area.centre().1;
            let is_chosen = !seeking && i == seat;
            if !is_chosen {
                c.fill(area.inset(self.pressed(Hot::Page(i)) * 1.5), 10.0, theme::hover().fade(self.glow(Hot::Page(i))));
            }
            // The words change colour as the marker passes over them.
            let covered = !has_art && !seeking && marker.y < y && marker.bottom() > y;
            let ink = if covered { theme::WHITE } else { theme::ink() };
            let hop = if is_chosen { self.hop.x } else { 0.0 };
            if has_art {
                let side = PICTURES.2 * (1.0 + hop);
                self.draw_art(c, Some(kit::art::name(panel::art(*page), PICTURES.2)), glyph, Rect::around(area.x + 21.0, y, side, side));
            } else if hop.abs() > 0.004 {
                self.text.draw_zoomed(c, glyph, Style::icon(15.0), (area.x + 19.0, y), 1.0 + hop, Align::Centre, ink);
            } else {
                self.text.draw(c, glyph, Style::icon(15.0), (area.x + 19.0, y), Align::Centre, ink);
            }
            self.text.draw(c, title, PLAIN, (area.x + if has_art { 41.0 } else { 38.0 }, y - 0.5), Align::Left, ink);
            self.hot.push((area, Hot::Page(i)));
        }
    }

    /// Draws one of several that lie side by side: a sign with words beside it, or a card with several ways on.
    fn draw_tile(&mut self, c: &mut Canvas, at: At, r: Rect) {
        const RADIUS: f32 = 14.0;
        let row = self.groups[at.0].rows[at.1].clone();
        let (glow, frame) = (self.glow(Hot::Row(at)), r.inset(self.pressed(Hot::Row(at)) * 1.5));
        c.fill(frame, RADIUS, theme::hover().fade(glow));
        if row.act.is_some() {
            self.hot.push((r, Hot::Row(at)));
        }
        let (side, top) = if matches!(row.control, Control::Ways(_)) { (PICTURES.1, r.y + 14.0) } else { (PICTURES.0, r.centre().1 - PICTURES.0 / 2.0) };
        let spot = Rect::new(r.x + 14.0, top, side, side);
        self.draw_art(c, row.art.map(|art| kit::art::name(art, side)).or(row.icon), row.glyph, spot);
        let (left, room) = (spot.right() + 13.0, beside_sign(r.w));
        if let Control::Ways(ways) = &row.control {
            self.text.draw_fit(c, &row.title, Style::ui(15.0, 600), (left, r.y + 24.0), room, theme::ink());
            for (i, way) in ways.iter().enumerate() {
                let (y, hot) = (r.y + 47.0 + i as f32 * 20.0, Hot::Part(at, i));
                let wide = self.text.width(way, PLAIN).min(room);
                let ink = theme::muted().towards(theme::accent(), self.glow(hot));
                self.text.draw_fit(c, way, PLAIN, (left, y), room, ink);
                c.fill(Rect::new(left, y + 9.0, wide, 1.0), 0.0, ink.fade(self.glow(hot)));
                self.hot.push((Rect::new(left - 4.0, y - 10.0, wide + 8.0, 20.0), hot));
            }
            return;
        }
        let title = broken(&mut self.text, &row.title, PLAIN, room, TILE_LINES - 1);
        let mut notes: Vec<String> = self.rooms[at.0].notes[at.1].iter().filter(|line| !line.is_empty()).cloned().collect();
        let most = TILE_LINES - title.len();
        if notes.len() > most {
            let rest = notes.split_off(most - 1).join(" ");
            notes.push(self.text.fit(&rest, SMALL, room));
        }
        let mut y = r.centre().1 - (title.len() + notes.len() - 1) as f32 * LINE / 2.0 - 0.5;
        let lines = title.iter().map(|line| (line, PLAIN, theme::ink())).chain(notes.iter().map(|line| (line, SMALL, theme::muted())));
        for (line, style, ink) in lines {
            self.text.draw_fit(c, line, style, (left, y), room, ink);
            y += LINE;
        }
    }

    /// Draws a picture, or its sign where this Windows does not have it.
    fn draw_art(&mut self, c: &mut Canvas, name: Option<String>, glyph: &str, spot: Rect) {
        match name.map_or(Icon::Missing, |name| self.icons.get(&name)) {
            Icon::Ready(picture) => c.sprite(picture, c.settled(spot), 1.0),
            Icon::Coming => {}
            Icon::Missing => _ = self.text.draw(c, glyph, Style::icon(spot.w * 0.75), spot.centre(), Align::Centre, theme::accent()),
        }
    }

    fn draw_chart(&mut self, c: &mut Canvas, at: At, chart: Chart, r: Rect) {
        const RADIUS: f32 = 14.0;
        c.fill(r, RADIUS, theme::card());
        c.stroke(r, RADIUS, 1.0, theme::line());
        squares(c, chart, Rect { h: PICTURE, ..r }.inset(8.0));
        let (left, mut y) = (r.x + 14.0, r.y + PICTURE + 12.0);
        self.text.draw_fit(c, &self.groups[at.0].rows[at.1].title, PLAIN, (left, y), r.w - 28.0, theme::ink());
        for line in &self.rooms[at.0].notes[at.1] {
            y += LINE;
            self.text.draw_fit(c, line, SMALL, (left, y), r.w - 28.0, theme::muted());
        }
    }

    fn draw_row(&mut self, c: &mut Canvas, at: At, r: Rect) {
        let last = self.groups[at.0].rows.len() - 1;
        let row = self.groups[at.0].rows[at.1].clone();
        if at.1 < last {
            c.fill(Rect::new(r.x + LEFT, r.bottom() - 1.0, r.w - LEFT - 1.0, 1.0), 0.0, theme::line().fade(0.7));
        }
        let y = r.centre().1;

        let opens = match &row.control {
            Control::Switch(_) | Control::Button(_) | Control::Link | Control::Fold(_) => true,
            Control::Field { .. } => self.typing.as_ref().is_none_or(|(place, _)| *place != at),
            Control::Pick { options, .. } => !is_short(options),
            _ => false,
        };
        if opens {
            let held = self.menu.as_ref().is_some_and(|menu| menu.at == at);
            let glow = if held { 1.0 } else { self.glow(Hot::Row(at)) };
            c.fill(r.inset(4.0 + self.pressed(Hot::Row(at)) * 1.5), 10.0, theme::hover().fade(glow));
        }
        if self.lit == Some(at) {
            c.fill(r.inset(4.0), 10.0, theme::accent().fade(0.28 * self.light.x.clamp(0.0, 1.0)));
        }
        if opens {
            self.hot.push((r, Hot::Row(at)));
        }

        let spot = Rect::around(r.x + 27.0, y, 22.0, 22.0);
        match row.icon.as_ref().map_or(Icon::Missing, |path| self.icons.get(path)) {
            Icon::Ready(icon) => c.sprite(icon, spot, 1.0),
            Icon::Coming => {}
            Icon::Missing => _ = self.text.draw(c, row.glyph, Style::icon(16.0), spot.centre(), Align::Centre, theme::ink()),
        }
        let left = r.x + LEFT;
        let right = self.control(c, at, &row.control, r);
        let room = (right - left - 16.0).max(40.0);
        if row.note.is_empty() {
            self.text.draw_fit(c, &row.title, PLAIN, (left, y - 0.5), room, theme::ink());
            return;
        }
        let first = r.y + ROW / 2.0;
        self.text.draw_fit(c, &row.title, PLAIN, (left, first - 9.0), room, theme::ink());
        for (i, line) in self.rooms[at.0].notes[at.1].iter().enumerate() {
            self.text.draw_fit(c, line, SMALL, (left, first + 8.5 + i as f32 * LINE), room, theme::muted());
        }
    }

    /// Draws a control at the right end of its row and returns where it starts.
    fn control(&mut self, c: &mut Canvas, at: At, control: &Control, r: Rect) -> f32 {
        let (right, y) = (r.right() - 18.0, r.centre().1);
        let knob = self.knobs.get(&at).map_or(0.0, |knob| knob.x);
        match control {
            Control::Value(value) => {
                let value = self.text.fit(value, PLAIN, r.w * 0.6);
                right - self.text.draw(c, &value, PLAIN, (right, y - 0.5), Align::Right, theme::muted())
            }
            Control::Switch(_) => {
                let track = Rect::new(right - 38.0, y - 11.0, 38.0, 22.0);
                c.fill(track, 11.0, theme::shade(34));
                c.fill(track, 11.0, theme::accent().fade(knob.clamp(0.0, 1.0)));
                // It widens under the button and while it moves, always towards the middle.
                let speed = self.knobs.get(&at).map_or(0.0, |knob| knob.v.abs() * 0.3);
                let wide = 18.0 + (self.pressed(Hot::Row(at)) * 4.0 + speed).min(5.0);
                let place = track.x + 2.0 + (34.0 - wide) * knob.clamp(-0.03, 1.03);
                c.fill(Rect::new(place, y - 9.0, wide, 18.0), 9.0, theme::WHITE);
                track.x
            }
            Control::Level(_, shown) => {
                let track = track_in(r);
                let x = track.x + track.w * knob.clamp(0.0, 1.0);
                c.fill(track, 2.5, theme::shade(26));
                c.fill(Rect { w: (x - track.x).max(5.0), ..track }, 2.5, theme::accent());
                let wide = 17.0 + self.pressed(Hot::Slider(at)) * 3.5;
                c.shadow(Rect::around(x, y + 1.0, wide, wide), wide / 2.0, 4.0, rgba(0x000000, 46));
                c.fill(Rect::around(x, y, wide, wide), wide / 2.0, theme::WHITE);
                self.text.draw(c, &shown(knob.clamp(0.0, 1.0)), PLAIN, (right, y - 0.5), Align::Right, theme::muted());
                self.hot.push((Rect::new(track.x - 12.0, r.y, track.w + 24.0, r.h), Hot::Slider(at)));
                track.x
            }
            Control::Pick { options, chosen } if is_short(options) => {
                let widest = options.iter().map(|option| self.text.width(option, PLAIN)).fold(0.0, f32::max) + 26.0;
                let pressed = self.pressed(Hot::Part(at, *chosen));
                let frame = Rect::new(right - widest * options.len() as f32 - 4.0, y - 15.0, widest * options.len() as f32 + 4.0, 30.0);
                c.fill(frame, 10.0, theme::hover());
                let mark = Rect::new(frame.x + 2.0 + knob * widest, frame.y + 2.0, widest, 26.0).inset(pressed * 1.5);
                c.fill(mark, 8.0, theme::raised());
                c.stroke(mark, 8.0, 1.0, theme::line());
                for (i, option) in options.iter().enumerate() {
                    let area = Rect::new(frame.x + 2.0 + i as f32 * widest, frame.y, widest, 30.0);
                    let ink = if i == *chosen { theme::ink() } else { theme::muted().towards(theme::ink(), self.glow(Hot::Part(at, i))) };
                    self.text.draw(c, option, PLAIN, (area.centre().0, y - 0.5), Align::Centre, ink);
                    self.hot.push((area, Hot::Part(at, i)));
                }
                frame.x
            }
            Control::Pick { options, chosen } => {
                self.text.draw(c, "\u{E70D}", Style::icon(10.0), (right - 4.0, y + 0.5), Align::Centre, theme::muted());
                let value = self.text.fit(options.get(*chosen).map_or("", String::as_str), PLAIN, r.w * 0.55);
                right - 18.0 - self.text.draw(c, &value, PLAIN, (right - 18.0, y - 0.5), Align::Right, theme::ink())
            }
            Control::Colours { options, chosen } => {
                let start = right - options.len() as f32 * 28.0;
                for (i, colour) in options.iter().enumerate() {
                    let swell = self.glow(Hot::Part(at, i)) * 1.5 - self.pressed(Hot::Part(at, i)) * 3.0;
                    let spot = Rect::around(start + 14.0 + i as f32 * 28.0, y, 18.0, 18.0);
                    c.fill(spot.inset(-swell), 9.0 + swell, rgb(*colour));
                    if i == *chosen {
                        c.stroke(spot.inset(-3.5), 12.5, 2.0, rgb(*colour));
                    }
                    self.hot.push((spot.inset(-5.0), Hot::Part(at, i)));
                }
                start
            }
            Control::Field { text, hint, hidden } => {
                let Some((_, input)) = self.typing.as_ref().filter(|(place, _)| *place == at) else {
                    let shown = if *hidden { "\u{2022}".repeat(text.chars().count()) } else { self.text.fit(text, PLAIN, r.w * 0.5) };
                    let (words, ink) = if text.is_empty() { (*hint, theme::faint()) } else { (shown.as_str(), theme::ink()) };
                    self.text.draw(c, "\u{E70F}", Style::icon(11.0), (right - 5.0, y), Align::Centre, theme::muted());
                    return right - 20.0 - self.text.draw(c, words, PLAIN, (right - 20.0, y - 0.5), Align::Right, ink);
                };
                let frame = Rect::new(right - FIELD, y - 15.0, FIELD, 30.0);
                c.fill(frame, 9.0, theme::raised());
                c.stroke(frame, 9.0, 1.5, theme::accent());
                let inside = Rect::new(frame.x + 11.0, frame.y, frame.w - 22.0, frame.h);
                if input.is_empty() {
                    self.text.draw_fit(c, hint, PLAIN, (inside.x + 4.0, y - 0.5), inside.w - 4.0, theme::faint());
                }
                let field = if *hidden { &input.hidden() } else { input };
                field.draw(c, &mut self.text, PLAIN, inside, theme::ink());
                self.hot.push((frame, Hot::Field(at)));
                frame.x
            }
            Control::Meter(full, value) => {
                let track = Rect::new(right - 150.0, y - 3.0, 150.0, 6.0);
                c.fill(track, 3.0, theme::shade(20));
                let shown = knob.clamp(0.0, 1.0);
                let ink = if *full > 0.92 { theme::danger() } else { theme::accent() };
                c.fill(Rect { w: (track.w * shown).max(6.0), ..track }, 3.0, ink);
                track.x - 14.0 - self.text.draw(c, value, PLAIN, (track.x - 14.0, y - 0.5), Align::Right, theme::muted())
            }
            Control::Button(label) | Control::Careful(label) => {
                let style = LABEL;
                let asks = self.asked.filter(|(place, _)| *place == at).map_or(0.0, |(_, asks)| asks.x.clamp(0.0, 1.0));
                let wide = mixed(self.text.width(label, style), self.text.width(SURE, style), asks) + 28.0;
                let hot = if matches!(control, Control::Careful(_)) { Hot::Part(at, 0) } else { Hot::Row(at) };
                let pill = Rect::new(right - wide, y - 13.0, wide, 26.0);
                let shape = pill.inset(self.pressed(hot) * 1.6);
                c.fill(shape, shape.h / 2.0, theme::hover().towards(theme::press(), self.glow(hot)));
                c.fill(shape, shape.h / 2.0, theme::danger().fade(asks));
                self.text.draw(c, label, style, (pill.centre().0, y - 0.5), Align::Centre, theme::ink().fade(1.0 - asks));
                self.text.draw(c, SURE, style, (pill.centre().0, y - 0.5), Align::Centre, theme::WHITE.fade(asks));
                if matches!(control, Control::Careful(_)) {
                    self.hot.push((pill, hot));
                }
                pill.x
            }
            Control::Link | Control::Fold(_) | Control::Ways(_) | Control::Chart(_) => {
                let glyph = if matches!(control, Control::Fold(true)) { "\u{E70D}" } else { "\u{E76C}" };
                self.text.draw(c, glyph, Style::icon(10.0), (right - 4.0, y), Align::Centre, theme::faint());
                right - 12.0
            }
        }
    }

    /// The open list of choices, and the one that folds up. Returns true while either moves.
    fn choices(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let mut moving = false;
        if let Some(mut menu) = self.folding.take() {
            moving |= self.list(c, &mut menu, false, dt);
            if menu.open.x > 0.01 {
                self.folding = Some(menu);
            }
        }
        if let Some(mut menu) = self.menu.take() {
            // Everything below the list waits until it is closed.
            self.hot.retain(|(_, hot)| matches!(hot, Hot::Close | Hot::Minimise));
            moving |= self.list(c, &mut menu, true, dt);
            self.menu = Some(menu);
        }
        moving
    }

    fn list(&mut self, c: &mut Canvas, menu: &mut Menu, is_open: bool, dt: f32) -> bool {
        let (_, rows, _) = self.layout();
        let at = menu.at;
        let Some((_, row)) = rows.into_iter().find(|(place, _)| *place == at) else { return false };
        let Control::Pick { options, chosen } = &self.groups[at.0].rows[at.1].control else { return false };
        let (options, chosen) = (options.clone(), *chosen);
        let widest = options.iter().map(|option| self.text.width(option, PLAIN)).fold(0.0, f32::max);
        let full = options.len() as f32 * CHOICE + 12.0;
        let tall = full.min(CHOICE * 8.5 + 12.0);
        menu.scroll.to = menu.scroll.to.clamp(0.0, full - tall);
        let moving = menu.open.step(dt, if is_open { 0.24 } else { 0.16 }, if is_open { 0.84 } else { 1.0 }) | menu.scroll.step(dt, 0.2, 1.0);

        let wide = (widest + 62.0).clamp(150.0, 420.0);
        let y = row.bottom() - self.scroll.x() - 6.0;
        let above = y + tall > self.size.1 - 10.0;
        let y = if above { (row.y - self.scroll.x() - tall + 6.0).max(10.0) } else { y };
        // It unfolds from the row it belongs to, also upwards.
        let shown = tall * mixed(0.55, 1.0, menu.open.x.max(0.0));
        let frame = Rect::new(row.right() - wide - 8.0, if above { y + tall - shown } else { y }, wide, shown);
        let scroll = menu.scroll.x;
        let there = (menu.open.x * 1.6).clamp(0.0, 1.0);
        let around = Rect::new(frame.x - 40.0, frame.y - 40.0, frame.w + 80.0, frame.h + 90.0);
        let behind = (there < 1.0).then(|| c.cut(around));

        c.shadow(Rect { y: frame.y + 6.0, ..frame }, 14.0, 22.0, rgba(0x000000, 54));
        c.fill(frame, 14.0, theme::raised());
        c.stroke(frame, 14.0, 1.0, theme::line());
        let inside = Rect::new(frame.x, frame.y + 5.0, frame.w, (frame.h - 10.0).max(0.0));
        c.clipped(inside, |c| {
            for (i, option) in options.iter().enumerate() {
                let r = Rect::new(frame.x + 6.0, frame.y + 6.0 + i as f32 * CHOICE - scroll, wide - 12.0, CHOICE);
                if r.bottom() < inside.y || r.y > inside.bottom() {
                    continue;
                }
                if is_open {
                    c.fill(r.inset(1.0), 8.0, theme::hover().fade(self.glow(Hot::Choice(i))));
                }
                if i == chosen {
                    self.text.draw(c, "\u{E73E}", Style::icon(12.0), (r.x + 16.0, r.centre().1), Align::Centre, theme::accent());
                }
                self.text.draw_fit(c, option, PLAIN, (r.x + 32.0, r.centre().1 - 0.5), wide - 56.0, theme::ink());
                if is_open {
                    let (top, bottom) = (r.y.max(inside.y), r.bottom().min(inside.bottom()));
                    self.hot.push((Rect { y: top, h: (bottom - top).max(0.0), ..r }, Hot::Choice(i)));
                }
            }
        });
        if let Some(behind) = behind {
            c.paste_back(&behind, 1.0 - there);
        }
        moving
    }

    /// Asks whether a new picture is fine. No answer means it is not, as the screen may be black.
    fn trial(&mut self, c: &mut Canvas, w: f32, h: f32) {
        let Some(seconds) = (self.trial_left)() else { return };
        self.hot.retain(|(_, hot)| matches!(hot, Hot::Close | Hot::Minimise));
        c.fill(Rect::new(0.0, 0.0, w, h), 0.0, rgba(0x000000, if theme::is_dark() { 130 } else { 60 }));
        let card = Rect::around(w / 2.0, h / 2.0, 360.0, 156.0);
        c.shadow(Rect { y: card.y + 8.0, ..card }, 20.0, 30.0, rgba(0x000000, 70));
        c.fill(card, 20.0, theme::raised());
        self.text.draw(c, "Keep this picture?", Style::ui(16.0, 600), (card.centre().0, card.y + 36.0), Align::Centre, theme::ink());
        let note = format!("It goes back by itself in {seconds} s");
        self.text.draw(c, &note, PLAIN, (card.centre().0, card.y + 64.0), Align::Centre, theme::muted());
        let buttons = [(Hot::GoBack, "Go back", theme::hover(), theme::ink()), (Hot::Keep, "Keep", theme::accent(), theme::WHITE)];
        for (i, (hot, label, fill, ink)) in buttons.into_iter().enumerate() {
            let area = Rect::new(card.x + 20.0 + i as f32 * 164.0, card.bottom() - 56.0, 156.0, 36.0);
            let shape = area.inset(self.pressed(hot) * 2.0);
            c.fill(shape, shape.h / 2.0, fill.towards(theme::ink(), 0.1 * self.glow(hot)));
            self.text.draw(c, label, STRONG, (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink);
            self.hot.push((area, hot));
        }
    }
}

fn card_behind(c: &mut Canvas, card: Rect) {
    const RADIUS: f32 = 16.0;
    let radius = RADIUS.min(card.h / 2.0);
    c.fill(card, radius, theme::card());
    c.stroke(card, radius, 1.0, theme::line());
}

/// `--shot PAGE[,find=WORDS|,menu=ROW|,scroll=PIXELS] FILE`: draws a page as this PC is set.
pub fn shot(what: &str, path: &str) {
    worker::prepare();
    kit::settings::Settings::load();
    let mut parts = what.split(',');
    let what = parts.next().unwrap_or_default();
    let page = if is_file() { file::choose(&[what]); Page::File } else { Page::named(what).unwrap_or(Page::Display) };
    let mut view = View::new(page);
    view.show(page.read());
    for (name, value) in parts.filter_map(|part| part.split_once('=')) {
        let number = value.parse::<usize>().unwrap_or(0);
        match name {
            "find" => {
                value.chars().for_each(|c| view.find.char(c));
                view.search();
            }
            "menu" => view.menu = Some(Menu::new((0, number), 0.0)),
            _ => view.scroll.go(number as f32),
        }
    }
    let (w, h) = match () {
        _ if is_file() => FILE,
        _ if is_panel() => PANEL,
        _ => (WIDTH, HEIGHT),
    };
    let mut canvas = Canvas::new(w, h);
    while view.draw(&mut canvas, 1.0 / 60.0) {}
    let _ = canvas.save(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::View as _;

    fn view(rows: Vec<Row>) -> (View, Canvas) {
        let mut view = View::new(Page::Display);
        view.show(vec![Group::new("Test", rows)]);
        let mut canvas = Canvas::new(WIDTH, HEIGHT);
        while view.draw(&mut canvas, 1.0 / 60.0) {}
        (view, canvas)
    }

    #[test]
    fn a_click_lands_on_what_is_drawn_there() {
        let options = |count: usize| (0..count).map(|i| format!("Choice {i}")).collect::<Vec<_>>();
        let (mut view, mut canvas) = view(vec![
            Row::switch("", "Switch", false, |_| {}),
            Row::pick("", "Few", options(2), 0, |_| {}),
            Row::pick("", "Many", options(20), 4, |_| {}),
            Row::level("", "Level", 0.5, crate::rows::percent, |_| {}),
            Row::fold("", "Fold", false, || {}),
        ]);
        let row = |i: usize| HEADER + 2.0 + TITLE + ROW * (i as f32 + 0.5);
        let right = WIDTH as f32 - EDGE - 30.0;
        assert_eq!(view.at(right, row(0)), Some(Hot::Row((0, 0))));
        assert_eq!(view.at(right, row(1)), Some(Hot::Part((0, 1), 1)));
        assert_eq!(view.at(right, row(2)), Some(Hot::Row((0, 2))));
        assert_eq!(view.at(right, row(4)), Some(Hot::Row((0, 4))));
        let track = view.track((0, 3));
        assert_eq!(view.at(track.centre().0, row(3)), Some(Hot::Slider((0, 3))));

        view.change((0, 0), Change::On(true));
        assert!(matches!(view.row((0, 0)).control, Control::Switch(true)));
        view.menu = Some(Menu { open: Spring::at(1.0), ..Menu::new((0, 2), 0.0) });
        view.draw(&mut canvas, 0.0);
        assert_eq!(view.at(20.0, ITEMS_TOP + item_height(HEIGHT as f32) * 3.4), None, "the list has to be closed first");
        assert!(view.hot.iter().any(|(_, hot)| *hot == Hot::Choice(0)));
    }

    /// Uses every kind of row at random; the rows here change nothing real.
    #[test]
    fn nothing_the_user_does_breaks_it() {
        let nowhere = Win { hwnd: Default::default() };
        let options = |count: usize| (0..count).map(|i| format!("Choice {i}")).collect::<Vec<_>>();
        let rows = || (0..12).map(|i| match i % 6 {
            0 => Row::switch("", "Switch", i > 4, |_| {}),
            1 => Row::pick("", "Few", options(3), 2, |_| {}),
            2 => Row::pick("", "Many", options(40), 39, |_| {}),
            3 => Row::level("", "Level", 0.5, crate::rows::percent, |_| {}),
            4 => Row::field("", "Words", "some", "Type here", |_| {}),
            _ => Row::colours("", "Colours", vec![1, 2, 3, 4], 0, |_| {}),
        }).collect::<Vec<_>>();
        let (mut view, mut canvas) = view(rows());
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % sides
        };
        for step in 0..6000 {
            let (x, y) = (dice(canvas.w as usize + 40) as f32 - 20.0, dice(canvas.h as usize + 40) as f32 - 20.0);
            let harmless = !matches!(view.at(x, y), Some(Hot::Close | Hot::Minimise | Hot::Page(_)));
            match dice(10) {
                0 | 1 => view.event(nowhere, Event::Move(x, y)),
                2 | 3 if harmless => view.event(nowhere, Event::Down(Button::Left, x, y)),
                4 | 5 if harmless => view.event(nowhere, Event::Up(Button::Left, x, y)),
                6 => view.event(nowhere, Event::Wheel(dice(9) as f32 - 4.0)),
                7 if dice(6) == 0 => view.event(nowhere, Event::Char(['s', 'c', ' ', '\u{1F600}', '\u{5D0}', 'e'][dice(6)])),
                8 => view.event(nowhere, Event::Key([VK_BACK, VK_ESCAPE, VK_UP, VK_DOWN, VK_LEFT, VK_RETURN][dice(5)].0)),
                9 if dice(12) == 0 => canvas = Canvas::new(300 + dice(2000) as i32, 260 + dice(1100) as i32),
                9 if dice(12) == 0 => view.show(vec![Group::new("Test", rows()), Group::new("More", rows())]),
                _ => {}
            }
            if step % 3 == 0 {
                view.draw(&mut canvas, 0.03);
            }
        }
    }

    #[test]
    fn nothing_from_the_last_page_can_be_clicked() {
        let (mut view, _) = view(vec![Row::level("", "Level", 0.5, crate::rows::percent, |_| {})]);
        let (x, y) = view.track((0, 0)).centre();
        assert_eq!(view.at(x, y), Some(Hot::Slider((0, 0))));
        view.drag = Some((0, 0));
        view.go(Page::Sound);
        view.slide(x);
        assert_eq!(view.at(x, y), None);
        view.show(Vec::new());
        assert_eq!(view.at(x, y), None);
    }

    /// `KSETTINGS_FILM=folder cargo test -p ksettings film -- --ignored`: pictures of everything that moves.
    #[test]
    #[ignore = "makes pictures to look at"]
    fn film() {
        let folder = std::path::PathBuf::from(std::env::var_os("KSETTINGS_FILM").unwrap());
        let nowhere = Win { hwnd: Default::default() };
        crate::worker::prepare();
        let mut view = View::new(Page::Display);
        view.show(Page::Display.read());
        let mut canvas = Canvas::new(WIDTH, HEIGHT);
        while view.draw(&mut canvas, 1.0 / 60.0) {}
        let mut take = |view: &mut View, name: &str, times: usize| {
            for i in 0..times {
                (0..4).for_each(|_| _ = view.draw(&mut canvas, 0.01));
                canvas.save(&folder.join(format!("{name} {i}.bmp")).to_string_lossy()).unwrap();
            }
            while view.draw(&mut canvas, 1.0 / 60.0) {}
        };
        view.go(Page::Gaming);
        view.show(Page::Gaming.read());
        take(&mut view, "page", 8);
        let place = |view: &View, hot: Hot| view.hot.iter().find(|(_, found)| *found == hot).unwrap().0.centre();
        let press = |view: &mut View, hot: Hot| {
            let (x, y) = place(view, hot);
            view.event(nowhere, Event::Move(x, y));
            view.event(nowhere, Event::Down(Button::Left, x, y));
        };
        view.go(Page::Display);
        view.show(vec![Group::new("Test", vec![
            Row::switch("\u{E706}", "A switch", false, |_| {}),
            Row::pick("\u{E706}", "A list", (0..6).map(|i| format!("Choice {i}")).collect(), 2, |_| {}),
            Row::careful("\u{E74C}", "Something to remove", "Remove", || {}),
        ]), Group::new("Below", vec![Row::value("\u{E706}", "It moves", "Down")])]);
        take(&mut view, "none", 1);
        press(&mut view, Hot::Row((0, 0)));
        take(&mut view, "switch down", 2);
        let (x, y) = place(&view, Hot::Row((0, 0)));
        view.event(nowhere, Event::Up(Button::Left, x, y));
        take(&mut view, "switch", 5);
        view.click(nowhere, Hot::Row((0, 1)));
        take(&mut view, "menu", 6);
        view.click(nowhere, Hot::Choice(3));
        take(&mut view, "menu close", 4);
        view.click(nowhere, Hot::Part((0, 2), 0));
        take(&mut view, "sure", 5);
        let more = (0..3).map(|i| Row::value("\u{E701}", format!("A network {i}"), "Near")).collect();
        view.show(vec![Group::new("Test", vec![Row::switch("\u{E706}", "A switch", true, |_| {})]), Group::new("New", more), Group::new("Below", vec![Row::value("\u{E706}", "It moves", "Down")])]);
        take(&mut view, "change", 8);
    }

    #[test]
    fn only_a_whole_click_counts() {
        let (mut view, _) = view(vec![Row::switch("", "One", false, |_| {}), Row::switch("", "Two", false, |_| {})]);
        let nowhere = Win { hwnd: Default::default() };
        let is_on = |view: &View, r: usize| matches!(view.row((0, r)).control, Control::Switch(true));
        let (one, two) = (view.layout().1[0].1.centre(), view.layout().1[1].1.centre());
        view.event(nowhere, Event::Up(Button::Left, one.0, one.1));
        assert!(!is_on(&view, 0), "it began in another window");
        view.event(nowhere, Event::Down(Button::Left, one.0, one.1));
        view.event(nowhere, Event::Up(Button::Left, two.0, two.1));
        assert!(!is_on(&view, 0) && !is_on(&view, 1), "it ended somewhere else");
        view.event(nowhere, Event::Down(Button::Left, two.0, two.1));
        view.event(nowhere, Event::Up(Button::Left, two.0, two.1));
        assert!(is_on(&view, 1));
    }

    #[test]
    fn enter_does_nothing_where_nothing_was_found() {
        let (mut view, _) = view(vec![Row::value("", "Row", "")]);
        let nowhere = Win { hwnd: Default::default() };
        view.find = Input::new("no setting is called like this", 0);
        view.search();
        assert!(places(&view.groups).next().is_none());
        view.key(nowhere, VK_RETURN.0);
    }

    #[test]
    fn a_long_note_gets_the_lines_it_needs() {
        let long = "Nobody should miss the end of this. ".repeat(5);
        let endless = "And on it goes. ".repeat(200);
        let (mut view, mut canvas) = view(vec![
            Row::button("", "Short", "Press", || {}).note("One line"),
            Row::button("", "Long", "Press", || {}).note(long.clone()),
            Row::button("", "Endless", "Press", || {}).note(endless.clone()),
            Row::switch("", "Last", false, |_| {}),
            Row::value("", "Only words", "").note(endless),
        ]);
        view.draw(&mut canvas, 0.0);
        let notes = view.rooms[0].notes.clone();
        assert_eq!(notes[0], ["One line"]);
        assert!(notes[1].len() > 1 && notes[1].join(" ") == long.trim_end());
        assert_eq!(notes[2].len(), LINES);
        assert!(notes[3].is_empty());
        assert!(notes[4].len() > LINES, "nothing is cut where nothing else is said");
        let rows = view.layout().1;
        for pair in rows.windows(2) {
            assert_eq!(pair[0].1.bottom(), pair[1].1.y);
        }
        let last = rows[3].1;
        assert_eq!(view.at(last.right() - 30.0, last.centre().1), Some(Hot::Row((0, 3))));
    }

    #[test]
    fn what_is_below_follows_when_rows_come_and_go() {
        let rows = |count: usize| (0..count).map(|i| Row::value("", format!("Row {i}"), "")).collect::<Vec<_>>();
        let below = |view: &View| view.layout().0.last().unwrap().y;
        let (mut view, mut canvas) = view(rows(4));
        view.show(vec![Group::new("Test", rows(4)), Group::new("Below", rows(1))]);
        while view.draw(&mut canvas, 1.0 / 60.0) {}
        let start = below(&view);
        view.show(vec![Group::new("Test", rows(1)), Group::new("Below", rows(1))]);
        assert_eq!(below(&view), start, "nothing jumps");
        while view.draw(&mut canvas, 1.0 / 60.0) {}
        assert!((below(&view) - (start - 3.0 * ROW)).abs() < 0.1);
        view.show(vec![Group::new("Below", rows(1))]);
        assert!((below(&view) - (start - 3.0 * ROW)).abs() < 0.1, "a group that is gone leaves its room for a moment");
        while view.draw(&mut canvas, 1.0 / 60.0) {}
        assert_eq!(below(&view), HEADER + 2.0);
    }

    #[test]
    fn a_switch_keeps_its_place_when_others_come_before_it() {
        let (mut view, _) = view(vec![Row::switch("", "Mine", true, |_| {})]);
        view.show(vec![Group::new("Test", vec![Row::switch("", "New", false, |_| {}), Row::switch("", "Mine", true, |_| {})])]);
        assert_eq!((view.knobs[&(0, 0)].x, view.knobs[&(0, 1)].x), (0.0, 1.0));
    }

    #[test]
    fn choosing_what_is_set_already_does_nothing() {
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        let options = vec!["A".to_string(), "B".to_string()];
        let (mut view, _) = view(vec![Row::pick("", "Pick", options, 1, move |_| _ = seen.fetch_add(1, std::sync::atomic::Ordering::Relaxed))]);
        view.change((0, 0), Change::Pick(1));
        assert_eq!(view.knobs[&(0, 0)].to, 1.0);
        view.change((0, 0), Change::Pick(0));
        assert_eq!(view.knobs[&(0, 0)].to, 0.0);
    }

    #[test]
    fn a_page_that_is_read_again_moves_instead_of_jumping() {
        let (mut view, _) = view(vec![Row::switch("", "Switch", false, |_| {})]);
        view.show(vec![Group::new("Test", vec![Row::switch("", "Switch", true, |_| {})])]);
        let knob = view.knobs[&(0, 0)];
        assert_eq!((knob.x, knob.to, view.waiting), (0.0, 1.0, false));
    }

    #[test]
    fn search_finds_own_settings_first_and_then_those_of_windows() {
        let (leads, groups) = found("refresh", &[]);
        assert_eq!(leads, [(Page::Display, "Refresh rate"), (Page::Gaming, "Changing refresh rate in a window")]);
        assert_eq!(groups[0].rows.len(), 2);
        assert_eq!(found("mic vol", &[]).0, [(Page::Sound, "Microphone volume")]);
        assert!(found("mic", &[]).0.iter().all(|(_, title)| *title != "HDR"), "dynamic only ends in mic");
        assert_eq!(found("wi-fi", &[]).0, [(Page::Network, "Wi-Fi"), (Page::Speed, "Wi-Fi at full power")]);
        assert_eq!(found("alt+tab", &[]).0.len(), 1);
        assert_eq!(found("printers", &[]).0, [(Page::Devices, "Add a printer")]);
        assert!(found("zzz", &[]).0.is_empty() && found("zzz", &[]).1.len() == 1);
        let apps = ["Blender", "Brave"].map(|name| Row::value("", name, ""));
        assert_eq!(found("blen", &apps).1[1].rows[0].title, "Blender");
    }

    #[test]
    fn a_new_picture_blocks_everything_until_it_is_answered() {
        let (mut view, mut canvas) = view(vec![Row::switch("", "Switch", false, |_| {})]);
        view.trial_left = || Some(12);
        view.draw(&mut canvas, 0.0);
        let answers: Vec<Hot> = view.hot.iter().map(|(_, hot)| *hot).collect();
        if let Some(path) = std::env::var_os("KSETTINGS_SHOT") {
            canvas.save(&path.to_string_lossy()).unwrap();
        }
        assert_eq!(answers, [Hot::Close, Hot::Minimise, Hot::GoBack, Hot::Keep]);
    }

    /// `cargo test -p ksettings set_again -- --ignored --nocapture`: gives Windows the values it
    /// already has, which shows that it takes them without changing how the PC is set.
    #[test]
    #[ignore = "talks to the real PC"]
    fn what_is_set_can_be_set_again() {
        crate::worker::prepare();
        for page in [Page::Display, Page::Sound, Page::Power, Page::Mouse] {
            let values = |groups: &[Group]| -> Vec<(String, Option<f32>)> {
                groups.iter().flat_map(|group| &group.rows).map(|row| (row.title.clone(), resting(&row.control))).collect()
            };
            let groups = page.read();
            let before = values(&groups);
            for row in groups.iter().flat_map(|group| &group.rows).filter(|row| row.title != "HDR") {
                let change = match row.control {
                    Control::Switch(on) => Change::On(on),
                    Control::Level(at, _) => Change::Level(at),
                    Control::Pick { chosen, .. } => Change::Pick(chosen),
                    _ => continue,
                };
                row.act.as_ref().unwrap()(change);
                if matches!(row.title.as_str(), "Resolution" | "Refresh rate") {
                    assert!(display::seconds_left().is_some(), "{} was refused", row.title);
                    display::go_back();
                }
            }
            for (was, is) in before.iter().zip(values(&page.read())) {
                let same = was.0 == is.0 && (was.1.unwrap_or(0.0) - is.1.unwrap_or(0.0)).abs() < 0.01;
                assert!(same, "{page:?}: {was:?} became {is:?}");
            }
            println!("{page:?}: {} rows, nothing moved", before.len());
        }
    }

    /// `cargo test --release -p ksettings frame_cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn frame_cost() {
        crate::worker::prepare();
        for page in [Page::Display, Page::Apps] {
            let mut view = View::new(page);
            view.show(page.read());
            let mut canvas = Canvas::new(WIDTH, HEIGHT);
            (0..60).for_each(|_| _ = view.draw(&mut canvas, 0.03));
            let start = std::time::Instant::now();
            (0..200).for_each(|_| _ = view.draw(&mut canvas, 0.005));
            println!("{page:?}: {:.2} ms a frame", start.elapsed().as_secs_f64() * 5.0);
        }
    }
}
