//! The Start menu: one line to type in, and under it the few programs that somebody pinned. Typing finds the rest.

use crate::apps::{self, Library};
use crate::finder::{self, What, ROWS};
use crate::hunt::Hunt;
use crate::spawn;
use kit::art::Art;
use kit::popup::{self, Item};
use kit::window::{key_down, pointer, screen_at, trim_memory};
use kit::{rgba, theme, Align, Button, Canvas, Event, Input, Magnet, Rect, Spring, Sprite, Style, Text, View, Win};
use std::collections::HashMap;
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The most icons in a row.
const COLUMNS: usize = 6;
const CELL: (f32, f32) = (98.0, 98.0);
const SIZE: f32 = 54.0;
const WIDTH: f32 = 620.0;
/// Room for the shadow around the card.
const SHADE: f32 = 48.0;
const LINE: f32 = 60.0;
const ROW: f32 = 46.0;
const PAD: f32 = 10.0;
const ROUND: f32 = 24.0;
const PICTURE: f32 = 28.0;
/// Where the card hangs, as a part of the height of the screen.
const HANGS: f32 = 0.24;

/// How far the Dock-style magnification reaches, and how strong it is at the cursor.
const REACH: f32 = 150.0;
const MAGNIFY: f32 = 0.26;
const PUSH: f32 = 9.0;

const TYPED: Style = Style::ui(19.0, 400);
const NAMED: Style = Style::ui(14.5, 500);
const SAID: Style = Style::ui(12.5, 400);

/// From the hunt for files, once it knows more.
const HUNTED: u32 = WM_APP + 60;

struct Icon {
    app: usize,
    sprite: Option<Rc<Sprite>>,
    x: Spring,
    y: Spring,
    grow: Spring,
    chosen: Spring,
    wait: f32,
}

struct Drag {
    icon: usize,
    from: (f32, f32),
    moving: bool,
}

/// One line of what was found.
struct Row {
    what: What,
    name: String,
    said: String,
    sprite: Option<Rc<Sprite>>,
}

#[derive(Default)]
pub struct Start {
    library: Library,
    text: Option<Text>,
    line: Input,
    icons: Vec<Icon>,
    /// An icon while nothing is typed.
    chosen: Option<usize>,
    over: Option<usize>,
    rows: Vec<Row>,
    /// The row that Enter opens.
    row: usize,
    /// Where the light behind that row is.
    light: Spring,
    hunt: Option<Hunt>,
    apps: HashMap<usize, Option<Rc<Sprite>>>,
    pictures: HashMap<Art, Option<Rc<Sprite>>>,
    confirming: bool,
    open: Spring,
    closing: bool,
    launched: Option<usize>,
    magnet: Magnet,
    high: Spring,
    /// 0 shows the icons, 1 what was found.
    typing: Spring,
    drag: Option<Drag>,
    pressed: Option<usize>,
    /// Rows of icons that there is room for.
    shelves: usize,
}

impl Start {
    pub fn new() -> Self {
        Self::default()
    }

    fn toggle(&mut self, win: Win) {
        if win.visible() && !self.closing {
            return self.close(win);
        }
        self.reset();
        let (w, h) = self.size();
        let (area, scale) = screen_at(pointer(), true);
        let y = (area.y + area.h * HANGS - SHADE).min(area.bottom() - h).max(area.y);
        win.lay(Rect::new(area.x + (area.w - w) / 2.0, y, w, h), scale);
        win.post(crate::REVEAL, 0, 0);
    }

    /// Loads everything afresh; between uses the menu keeps nothing in memory.
    fn reset(&mut self) {
        let text = self.text.take();
        *self = Self { text: text.or_else(|| Some(Text::new())), library: Library::load(), ..Self::default() };
        self.pin();
        // The icons bloom outwards from under the line.
        for icon in &mut self.icons {
            icon.wait = (icon.x.to - WIDTH / 2.0 - SHADE).abs() / 6000.0;
        }
        self.high.jump(self.wanted());
        self.open.to = 1.0;
    }

    /// Something was installed or removed while the menu is open.
    fn renew(&mut self) {
        (self.library, self.pressed) = (Library::load(), None);
        // They know programs by their place in the library before.
        self.rows.clear();
        self.icons.clear();
        self.apps.clear();
        self.pin();
        self.search(None);
    }

    pub fn size(&self) -> (f32, f32) {
        (WIDTH + SHADE * 2.0, LINE + PAD + (ROWS as f32 * ROW).max(self.shelves as f32 * CELL.1) + SHADE * 2.0)
    }

    /// How high the card should be.
    fn wanted(&self) -> f32 {
        let inside = if self.line.is_empty() { self.icons.len().div_ceil(COLUMNS) as f32 * CELL.1 } else { self.rows.len() as f32 * ROW };
        LINE + inside + if inside > 0.0 { PAD } else { 0.0 }
    }

    fn cell(&self, index: usize, count: usize) -> (f32, f32) {
        let (row, column, in_row) = seat(index, count);
        let left = SHADE + (WIDTH - in_row as f32 * CELL.0) / 2.0;
        (left + (column as f32 + 0.5) * CELL.0, SHADE + LINE + (row as f32 + 0.5) * CELL.1 - 4.0)
    }

    fn place(&self, row: usize) -> Rect {
        Rect::new(SHADE + PAD, SHADE + LINE + row as f32 * ROW, WIDTH - PAD * 2.0, ROW)
    }

    /// The picture of an entry of the library.
    fn portrait(&mut self, app: usize) -> Option<Rc<Sprite>> {
        if let Some(known) = self.apps.get(&app) {
            return known.clone();
        }
        let text = self.text.get_or_insert_with(Text::new);
        let sprite = match (self.library.art(app), self.library.sign(app)) {
            (Some(picture), _) => Some(picture.with_shadow()),
            (_, Some(sign)) => Some(crate::tile::sign(sign, text).with_shadow()),
            _ => self.library.icon(app),
        };
        self.apps.entry(app).or_insert(sprite.map(Rc::new)).clone()
    }

    fn drawn(&mut self, picture: Art) -> Option<Rc<Sprite>> {
        self.pictures.entry(picture).or_insert_with(|| kit::art::load(&kit::art::name(picture, PICTURE)).map(Rc::new)).clone()
    }

    /// Shows what is pinned: kept icons glide to their new place, new ones grow.
    fn pin(&mut self) {
        let pinned = self.library.pinned();
        let mut before = std::mem::take(&mut self.icons);
        for (i, app) in pinned.iter().enumerate() {
            let (x, y) = self.cell(i, pinned.len());
            let mut icon = match before.iter().position(|icon| icon.app == *app) {
                Some(old) => before.remove(old),
                None => Icon { app: *app, sprite: self.portrait(*app), x: Spring::at(x), y: Spring::at(y), grow: Spring::at(0.0), chosen: Spring::at(0.0), wait: 0.0 },
            };
            (icon.x.to, icon.y.to, icon.grow.to) = (x, y, 1.0);
            self.icons.push(icon);
        }
        self.shelves = self.shelves.max(pinned.len().div_ceil(COLUMNS));
    }

    /// Finds what fits the line. The chosen row stays the chosen one if only more files were found.
    fn search(&mut self, win: Option<Win>) {
        let typed = self.line.text().trim().to_string();
        let before = self.rows.get(self.row).filter(|_| win.is_none()).map(|row| row.what.clone());
        if let (Some(win), false) = (win, typed.is_empty()) {
            let window = win.hwnd.0 as isize;
            self.hunt.get_or_insert_with(|| Hunt::start(move || Win { hwnd: HWND(window as *mut _) }.post(HUNTED, 0, 0))).ask(&typed);
        }
        let files = self.hunt.as_ref().map(|hunt| hunt.found(&typed)).unwrap_or_default();
        let found = finder::find(&self.library, files, &typed);
        let place = before.as_ref().and_then(|before| found.iter().position(|what| what.is(before)));
        if before.is_some() && place.is_none() && self.row > 0 && !typed.is_empty() {
            // Whoever is choosing already must not lose the line to one that comes late.
            return;
        }
        self.rows = found.into_iter().map(|what| {
            let (name, said) = what.words(&self.library);
            let sprite = match &what {
                What::App(app) => self.portrait(*app),
                What::File(found) => self.drawn(finder::picture(&found.path, found.is_folder)),
                What::Sum(_) => self.drawn(kit::art::CALCULATOR),
                What::Site(_) | What::Web(_) => self.drawn(finder::GLOBE),
            };
            Row { what, name, said, sprite }
        }).collect();
        (self.row, self.confirming) = (place.unwrap_or(0), self.confirming && place.is_some());
        if self.typing.to == 0.0 {
            self.light.jump(self.row as f32);
        }
        self.typing.to = if self.line.is_empty() { 0.0 } else { 1.0 };
        (self.over, self.chosen) = (None, None);
    }

    fn icon_at(&self, x: f32, y: f32) -> Option<usize> {
        let near = |icon: &Icon| (x - icon.x.to).abs() < CELL.0 / 2.0 && (y - icon.y.to).abs() < CELL.1 / 2.0;
        self.icons.iter().position(near).filter(|_| self.line.is_empty())
    }

    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.rows.len()).find(|row| self.place(*row).has(x, y))
    }

    fn card(&self) -> Rect {
        Rect::new(SHADE, SHADE - 14.0 * (1.0 - self.open.x), WIDTH, self.high.x)
    }

    fn point(&mut self, x: f32, y: f32) {
        self.over = self.icon_at(x, y);
        self.magnet.follow(x, y, self.over.is_some());
        if let Some(row) = self.row_at(x, y).filter(|row| *row != self.row) {
            (self.row, self.confirming) = (row, false);
        }
    }

    fn close(&mut self, win: Win) {
        (self.closing, self.hunt) = (true, None);
        self.open.to = 0.0;
        self.magnet.release();
        win.redraw();
    }

    fn start(&mut self, win: Win, app: usize, verb: &str) {
        let app = &self.library.apps[app];
        if app.path.starts_with("power:") && !self.confirming {
            self.confirming = true;
            return win.redraw();
        }
        spawn(&["--open", &app.path, verb]);
        self.close(win);
    }

    fn launch(&mut self, win: Win, icon: usize, verb: &str) {
        self.launched = Some(icon);
        self.start(win, self.icons[icon].app, verb);
    }

    fn pick(&mut self, win: Win, row: usize, verb: &str) {
        let Some(row) = self.rows.get(row) else { return };
        match &row.what {
            What::App(app) => return self.start(win, *app, verb),
            What::Sum(sum) => kit::input::copy(sum),
            other => _ = other.address().map(|address| spawn(&["--run", &address])),
        }
        self.close(win);
    }

    fn key(&mut self, win: Win, key: u16) {
        let verb = if key_down(VK_CONTROL) && key_down(VK_SHIFT) { "runas" } else { "open" };
        let (is_back, last) = (key_down(VK_SHIFT), self.rows.len().saturating_sub(1));
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.line.is_empty() => return self.close(win),
            VK_ESCAPE => {
                self.line.clear();
                self.search(Some(win));
            }
            VK_RETURN if self.line.is_empty() => return self.chosen.into_iter().for_each(|icon| self.launch(win, icon, verb)),
            VK_RETURN => return self.pick(win, self.row, verb),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_TAB if self.line.is_empty() => self.step(VIRTUAL_KEY(key), is_back),
            VK_TAB => self.row = if is_back { self.row.saturating_sub(1) } else { (self.row + 1).min(last) },
            VK_UP => self.row = self.row.saturating_sub(1),
            VK_DOWN => self.row = (self.row + 1).min(last),
            _ => {
                let before = self.line.text().to_string();
                if !self.line.key(key) {
                    return;
                }
                if before != self.line.text() {
                    self.search(Some(win));
                }
            }
        }
        self.confirming = false;
        win.redraw();
    }

    /// Goes from one icon to the next.
    fn step(&mut self, key: VIRTUAL_KEY, is_back: bool) {
        let count = self.icons.len();
        self.chosen = self.chosen.map_or(Some(0), |at| match key {
            VK_LEFT => Some(at.saturating_sub(1)),
            VK_TAB if is_back => Some(at.saturating_sub(1)),
            VK_UP | VK_DOWN => Some(neighbour(at, count, key == VK_DOWN)),
            _ => Some(at + 1),
        }).map(|at| at.min(count.saturating_sub(1))).filter(|_| count > 0);
    }

    fn app_menu(&mut self, win: Win, app: usize, x: f32, y: f32) {
        let mut pins = self.library.pinned();
        let pinned = pins.iter().position(|pin| *pin == app);
        let pin = if pinned.is_some() { Item::new(3, "Unpin").glyph("\u{E77A}") } else { Item::new(3, "Pin").glyph("\u{E718}") };
        let is_kify = apps::dressed_spotify().is_some_and(|spotify| spotify == self.library.apps[app].path);
        let mut items = vec![
            Item::new(1, "Open").glyph("\u{E8A7}").keys("Enter"),
            Item::new(2, "Run as administrator").glyph("\u{E7EF}").keys("Ctrl+Shift+Enter"),
            Item::line(),
            pin,
        ];
        if is_kify {
            items.insert(1, Item::new(4, "Looks").glyph("\u{E790}"));
        }
        match popup::show(win, win.screen(x, y), items) {
            Some(1) => self.start(win, app, "open"),
            Some(2) => self.start(win, app, "runas"),
            Some(3) => {
                match pinned {
                    Some(at) => _ = pins.remove(at),
                    None => pins.push(app),
                }
                apps::save_pins(pins.iter().map(|i| &self.library.apps[*i]));
                self.pin();
            }
            Some(4) => {
                apps::open_kify("--looks");
                self.close(win);
            }
            _ => {}
        }
        win.redraw();
    }

    fn row_menu(&mut self, win: Win, row: usize, x: f32, y: f32) {
        match &self.rows[row].what {
            What::App(app) => self.app_menu(win, *app, x, y),
            What::File(found) => {
                let path = found.path.clone();
                let items = vec![Item::new(1, "Open").glyph("\u{E8A7}").keys("Enter"), Item::new(2, "Show in its folder").glyph("\u{E8B7}")];
                match popup::show(win, win.screen(x, y), items) {
                    Some(1) => self.pick(win, row, "open"),
                    Some(_) => {
                        kit::show_in_folder(&path);
                        self.close(win);
                    }
                    None => {}
                }
            }
            _ => {}
        }
    }

    /// Follows the cursor with a pinned icon and lets the others make room.
    fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = &mut self.drag else { return };
        drag.moving |= (x - drag.from.0).hypot(y - drag.from.1) > 8.0;
        if !drag.moving {
            return;
        }
        let from = drag.icon;
        if let Some(to) = self.icon_at(x, y).filter(|to| *to != from) {
            let icon = self.icons.remove(from);
            self.icons.insert(to, icon);
            let count = self.icons.len();
            for i in 0..count {
                (self.icons[i].x.to, self.icons[i].y.to) = self.cell(i, count);
            }
            self.drag = Some(Drag { icon: to, from: (x, y), moving: true });
        }
    }

    /// Everything that moves. Returns true while something does.
    fn advance(&mut self, dt: f32) -> bool {
        self.high.to = self.wanted();
        self.light.to = self.row as f32;
        let mut moving = if self.closing { self.open.step(dt, 0.14, 1.0) } else { self.open.step(dt, 0.26, 0.86) };
        moving |= self.high.step(dt, 0.24, 0.90) | self.light.step(dt, 0.16, 0.90) | self.typing.step(dt, 0.14, 1.0) | self.magnet.step(dt, 0.85);
        let dragged = self.drag.as_ref().filter(|d| d.moving).map(|d| d.icon);
        for (i, icon) in self.icons.iter_mut().enumerate() {
            if icon.wait > 0.0 {
                icon.wait -= dt;
                moving = true;
                continue;
            }
            if dragged != Some(i) {
                moving |= icon.x.step(dt, 0.34, 0.80) | icon.y.step(dt, 0.34, 0.80);
            }
            icon.chosen.to = if self.chosen == Some(i) { 1.0 } else { 0.0 };
            moving |= icon.chosen.step(dt, 0.26, 0.75) | icon.grow.step(dt, 0.34, 0.70);
        }
        moving
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let (seen, typing) = (self.open.x.clamp(0.0, 1.0), self.typing.x.clamp(0.0, 1.0));
        let card = self.card();
        c.shadow(Rect { y: card.y + 12.0, ..card }, ROUND, 34.0, theme::shadow(84).fade(seen));
        c.fill(card, ROUND, theme::panel().fade(seen));
        c.stroke(card, ROUND, 1.0, theme::shade(22).fade(seen));
        let mut text = self.text.take().unwrap_or_else(Text::new);
        self.draw_line(c, &mut text, card, seen);
        c.clipped(card, |c| self.draw_rows(c, &mut text, card, seen * typing));
        self.text = Some(text);
        self.draw_icons(c, card, seen * (1.0 - typing));
    }

    /// What is typed, or the name of the icon under the cursor.
    fn draw_line(&mut self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        let y = card.y + LINE / 2.0;
        text.draw(c, "\u{E721}", Style::icon(18.0), (card.x + 34.0, y), Align::Centre, theme::muted().fade(seen));
        let field = field(card);
        if !self.line.is_empty() {
            self.line.draw(c, text, TYPED, field, theme::ink().fade(seen));
            let (typed, rest) = (text.width(self.line.text(), TYPED), self.rest());
            if typed + text.width(&rest, TYPED) < field.w - 8.0 {
                text.draw(c, &rest, TYPED, (field.x + typed + 2.0, y), Align::Left, theme::faint().fade(seen));
            }
            return;
        }
        let named = self.over.or(self.chosen).filter(|_| self.drag.as_ref().is_none_or(|drag| !drag.moving)).and_then(|i| self.icons.get(i));
        match named {
            Some(icon) => _ = text.draw_fit(c, &self.library.apps[icon.app].name, TYPED, (field.x, y), field.w, theme::ink().fade(seen)),
            None => {
                self.line.draw(c, text, TYPED, field, theme::ink().fade(seen));
                text.draw(c, "Search for anything", TYPED, (field.x + 4.0, y), Align::Left, theme::faint().fade(seen));
            }
        }
    }

    /// What is missing of the chosen name, if it starts with what was typed.
    fn rest(&self) -> String {
        let typed = self.line.text();
        let Some(Row { name, what: What::App(_) | What::File(_), .. }) = self.rows.get(self.row) else { return String::new() };
        name.get(..typed.len()).filter(|start| start.eq_ignore_ascii_case(typed)).map_or(String::new(), |_| name[typed.len()..].into())
    }

    fn draw_rows(&self, c: &mut Canvas, text: &mut Text, card: Rect, seen: f32) {
        if seen < 0.01 || self.rows.is_empty() {
            return;
        }
        let slide = card.y - SHADE;
        let light = self.place(0);
        c.fill(Rect { y: light.y + slide + self.light.x * ROW, ..light }.inset(1.0), 13.0, theme::hover().fade(seen));
        for (i, row) in self.rows.iter().enumerate() {
            let at = self.place(i);
            let y = at.centre().1 + slide;
            if let Some(sprite) = &row.sprite {
                c.sprite(sprite, Rect::around(at.x + 24.0, y, PICTURE, PICTURE), seen);
            }
            let (left, right) = (at.x + 50.0, at.right() - 14.0);
            let asks = self.confirming && i == self.row;
            let said = if asks { "Enter again" } else { row.said.as_str() };
            let said = text.fit(said, SAID, 190.0);
            let width = text.draw(c, &said, SAID, (right, y), Align::Right, if asks { theme::accent() } else { theme::muted() }.fade(seen));
            text.draw_fit(c, &row.name, NAMED, (left, y), right - width - 18.0 - left, theme::ink().fade(seen));
        }
    }

    fn draw_icons(&self, c: &mut Canvas, card: Rect, seen: f32) {
        if seen < 0.01 {
            return;
        }
        let slide = card.y - SHADE;
        let mut placed: Vec<(usize, f32, f32, f32)> = Vec::with_capacity(self.icons.len());
        for (i, icon) in self.icons.iter().enumerate() {
            let (mut x, mut y) = (icon.x.x, icon.y.x + slide);
            let dragged = self.drag.as_ref().is_some_and(|d| d.moving && d.icon == i);
            let mut size = SIZE * (0.5 + 0.5 * icon.grow.x) * (1.0 + 0.12 * icon.chosen.x);
            if dragged {
                (x, y) = (self.magnet.x.x, self.magnet.y.x);
                size *= 1.2;
            } else {
                let pull = self.magnet.pull(x, y, REACH, PUSH);
                size *= 1.0 + MAGNIFY * pull.strength;
                x += pull.dx;
            }
            if self.pressed == Some(i) && !dragged {
                size *= 0.90;
            }
            if self.launched == Some(i) {
                size *= 1.0 + 0.45 * (1.0 - self.open.x.clamp(0.0, 1.0));
            }
            placed.push((i, x, y, size));
        }
        placed.sort_by(|a, b| a.3.total_cmp(&b.3));
        for (i, x, y, size) in placed {
            let (icon, at) = (&self.icons[i], Rect::around(x, y, size, size));
            let fade = seen * (icon.grow.x * 1.4).clamp(0.0, 1.0);
            let halo = icon.chosen.x.clamp(0.0, 1.0);
            if halo > 0.01 {
                c.fill(at.inset(-10.0), 18.0, theme::hover().fade(halo * fade));
            }
            if let Some(sprite) = &icon.sprite {
                c.sprite_shadow(sprite, at, at.w * 0.06, rgba(0x000000, 70).fade(fade));
                c.sprite(sprite, at, fade);
            }
        }
    }
}

/// Where the line is typed.
fn field(card: Rect) -> Rect {
    Rect::new(card.x + 58.0, card.y + 12.0, WIDTH - 82.0, LINE - 24.0)
}

impl View for Start {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(crate::keys::TAPPED, ..) => self.toggle(win),
            Event::User(crate::keys::OVERVIEW, turn, _) => crate::overview::key(turn.checked_sub(1).and_then(|turn| crate::keys::Turn::ALL.get(turn).copied())),
            Event::User(crate::newcomers::CHANGED, ..) if win.visible() && !self.closing && self.drag.is_none() => {
                self.renew();
                win.redraw();
            }
            Event::User(HUNTED, ..) if self.hunt.is_some() => {
                self.search(None);
                win.redraw();
            }
            Event::User(crate::REVEAL, ..) => {
                win.show(SW_SHOWNA);
                win.focus();
            }
            Event::User(crate::keys::TASKS, ..) => crate::spawn(&["--open", crate::apps::TASK_MANAGER, "open"]),
            Event::User(crate::keys::SETTINGS, ..) => crate::spawn(&["--open", "ms-settings:", "open"]),
            Event::User(crate::keys::COMMAND, ..) => crate::spawn(&["--command"]),
            Event::User(crate::keys::INSERT, page, _) => crate::spawn(&["--insert", if page == 0 { "emoji" } else { "clips" }]),
            Event::User(crate::keys::SCREENS, ..) => crate::flyout::open_in_the_middle(crate::flyout::Kind::Screens),
            Event::User(crate::keys::NOTICES, ..) => crate::notices::toggle(pointer()),
            Event::User(crate::keys::SNIP, what, _) => crate::apps::snip(what),
            Event::User(crate::keys::DESKTOP, ..) => crate::snap::show_desktop(),
            Event::User(crate::keys::SPACE, step, _) => crate::spaces::Step::ALL.get(step).copied().into_iter().for_each(crate::spaces::step),
            Event::User(crate::keys::MOVE, way, far) => {
                if let Some(way) = crate::snap::Way::ALL.get(way) {
                    crate::snap::go(*way, far != 0);
                }
            }
            Event::User(crate::keys::WITH, key, _) => match VIRTUAL_KEY(key as u16) {
                VK_S | VK_Q => self.toggle(win),
                VK_X => crate::spawn(&["--links"]),
                VK_U => crate::spawn(&["--open", "ms-settings:easeofaccess", "open"]),
                VK_PAUSE => crate::spawn(&["--open", "ms-settings:about", "open"]),
                VK_B => crate::flyout::open_in_the_middle(crate::flyout::Kind::Tray),
                VK_F4 => crate::flyout::open_in_the_middle(crate::flyout::Kind::Power),
                VK_H => crate::spawn(&["--dictate"]),
                VK_G => crate::spawn(&["--game"]),
                VK_HELP => _ = kit::sibling(crate::apps::HELP).map(|help| crate::apps::execute(&help, "open")),
                VK_HOME => crate::snap::only_the_front(),
                VK_Z => crate::flyout::open_in_the_middle(crate::flyout::Kind::Layouts),
                VK_SPACE => crate::quick::next_language(),
                number => crate::quick::program((number.0 - VK_1.0) as usize),
            },
            Event::User(crate::keys::FILES, ..) => crate::spawn(&["--open", "Microsoft.Windows.Explorer", "open"]),
            Event::User(message, what, window) if message == crate::window_news() => {
                let window = HWND(window as *mut _);
                if what == HSHELL_WINDOWCREATED as usize && crate::adopt::is_explorer(window) {
                    crate::adopt::appeared(window);
                }
                if what == HSHELL_WINDOWCREATED as usize {
                    crate::spaces::appeared(window);
                }
                if what == HSHELL_APPCOMMAND as usize && crate::host::is_on() {
                    crate::media_key(window.0 as usize >> 16 & 0xFFF);
                }
            }
            Event::User(message, _, place) if message == crate::desk::message() => crate::desk::open(place),
            Event::User(crate::QUIT, ..) => {
                crate::taskbar::show();
                crate::spaces::free();
                kit::window::quit();
            }
            Event::Active(false) if win.visible() && !self.closing => self.close(win),
            Event::Shown(false) => {
                *self = Self::new();
                trim_memory();
            }
            _ if self.closing => {}
            Event::Move(x, y) => {
                self.point(x, y);
                self.drag_to(x, y);
                win.redraw();
            }
            Event::Leave => {
                self.over = None;
                self.magnet.release();
                win.redraw();
            }
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.pressed = self.icon_at(x, y).or(self.row_at(x, y));
                if let Some(icon) = self.icon_at(x, y) {
                    self.drag = Some(Drag { icon, from: (x, y), moving: false });
                    win.capture(true);
                } else if let (true, Some(text)) = (field(self.card()).has(x, y), &mut self.text) {
                    self.line.click(text, TYPED, SHADE + 58.0, x);
                }
                win.redraw();
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                let pressed = self.pressed.take();
                match self.drag.take() {
                    Some(drag) if drag.moving => {
                        (self.icons[drag.icon].x.x, self.icons[drag.icon].y.x) = (x, y);
                        apps::save_pins(self.icons.iter().map(|icon| &self.library.apps[icon.app]));
                    }
                    _ => match (self.icon_at(x, y), self.row_at(x, y)) {
                        (Some(icon), _) if pressed == Some(icon) => self.launch(win, icon, "open"),
                        (_, Some(row)) if pressed == Some(row) => self.pick(win, row, "open"),
                        _ if pressed.is_none() && !self.card().has(x, y) => self.close(win),
                        _ => {}
                    },
                }
                win.redraw();
            }
            Event::Up(Button::Right, x, y) => match (self.icon_at(x, y), self.row_at(x, y)) {
                (Some(icon), _) => self.app_menu(win, self.icons[icon].app, x, y),
                (_, Some(row)) => self.row_menu(win, row, x, y),
                _ => {}
            },
            Event::Key(key) => self.key(win, key),
            Event::Char(letter) if !letter.is_control() && self.line.text().chars().count() < 200 => {
                if !(letter == ' ' && self.line.is_empty()) {
                    self.line.char(letter);
                    self.search(Some(win));
                    win.redraw();
                }
            }
            Event::Close => self.close(win),
            _ => {}
        }
    }

    fn frame(&mut self, win: Win, canvas: &mut Canvas, dt: f32) -> bool {
        let moving = self.advance(dt);
        self.draw(canvas);
        if self.closing && self.open.x < 0.02 {
            win.hide();
            return false;
        }
        moving
    }
}

/// Row, column and how many share the row: all rows are filled alike, the upper ones with one more if need be.
fn seat(index: usize, count: usize) -> (usize, usize, usize) {
    let rows = count.div_ceil(COLUMNS).max(1);
    let (least, longer) = (count / rows, count % rows);
    let in_longer = longer * (least + 1);
    if index < in_longer {
        return (index / (least + 1), index % (least + 1), least + 1);
    }
    let after = index - in_longer;
    (longer + after / least.max(1), after % least.max(1), least)
}

/// The icon below or above another one, or the same where there is none.
fn neighbour(index: usize, count: usize, is_down: bool) -> usize {
    let (row, column, in_row) = seat(index, count);
    let first = index - column;
    match is_down {
        true if first + in_row < count => (index + in_row).min(count - 1),
        false if row > 0 => first - seat(first - 1, count).2 + column,
        _ => index,
    }
}

/// `--shot`: draws a scene without opening a window.
pub fn shot(scene: &str, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut start = Start::new();
    start.reset();
    let (width, height) = start.size();
    let mut canvas = Canvas::new(width as i32, height as i32);
    let mut run = |start: &mut Start, seconds: f32| {
        for _ in 0..(seconds * 180.0) as u32 {
            start.advance(1.0 / 180.0);
        }
        start.draw(&mut canvas);
        canvas.save(path)
    };
    match scene.split_once('=') {
        Some(("open", ms)) => run(&mut start, ms.parse::<f32>().unwrap_or(0.0) / 1000.0),
        Some(("type", query)) => {
            start.line.insert(query);
            let hunt = Hunt::start(|| ());
            hunt.ask(query);
            std::thread::sleep(std::time::Duration::from_secs(4));
            start.hunt = Some(hunt);
            start.search(None);
            run(&mut start, 1.5)
        }
        Some(("hover", index)) => {
            let icon = &start.icons[index.parse::<usize>().unwrap_or(0)];
            let (x, y) = (icon.x.to + 8.0, icon.y.to + 4.0);
            start.point(x, y);
            run(&mut start, 1.5)
        }
        _ => run(&mut start, 1.5),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_filled_alike() {
        let rows = |count: usize| {
            let last = seat(count - 1, count).0;
            (0..=last).map(|row| (0..count).filter(|i| seat(*i, count).0 == row).count()).collect::<Vec<_>>()
        };
        assert_eq!([rows(1), rows(6), rows(7), rows(11), rows(13)], [vec![1], vec![6], vec![4, 3], vec![6, 5], vec![5, 4, 4]]);
        assert_eq!([(1, true), (5, true), (8, false), (2, false), (9, true)].map(|(i, down)| neighbour(i, 11, down)), [7, 10, 2, 2, 9]);
    }

    #[test]
    fn typing_shows_rows_and_clearing_brings_the_icons_back() {
        let mut start = Start::new();
        start.reset();
        let idle = start.wanted();
        start.line.insert("night light");
        start.search(None);
        assert!(start.rows.len() > 1 && start.rows[0].name == "Night light" && start.typing.to == 1.0);
        assert_eq!(start.wanted(), LINE + PAD + start.rows.len() as f32 * ROW);
        (start.row, start.confirming) = (start.rows.len() - 1, true);
        start.search(None);
        assert!(start.row == start.rows.len() - 1 && start.confirming, "more files do not move the choice");
        start.rows.push(Row { what: What::Sum("7".into()), name: String::new(), said: String::new(), sprite: None });
        start.row = start.rows.len() - 1;
        start.search(None);
        assert_eq!(start.row, start.rows.len() - 1, "nor do they take it away");
        start.line.clear();
        start.search(None);
        assert!(start.rows.is_empty() && start.typing.to == 0.0 && start.wanted() == idle);
        assert!(start.size().1 >= LINE + PAD + ROWS as f32 * ROW + SHADE * 2.0);
    }

    /// `cargo test --release -p kshell cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn start_cost() {
        for _ in 0..3 {
            let mut start = Start::new();
            let begin = std::time::Instant::now();
            start.reset();
            let ready = begin.elapsed();
            let (w, h) = start.size();
            let mut canvas = Canvas::new(w as i32, h as i32);
            start.draw(&mut canvas);
            println!("ready after {ready:.1?}, first frame after {:.1?}", begin.elapsed());
            (0..60).for_each(|_| _ = start.advance(0.02));
            let begin = std::time::Instant::now();
            (0..100).for_each(|_| start.draw(&mut canvas));
            println!("a frame of {w}x{h}: {:.1?}", begin.elapsed() / 100);
        }
    }
}
