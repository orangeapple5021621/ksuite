//! The Start menu: a circle to type in and a grid of icons, floating on nothing. It holds what somebody pinned. Typing finds the rest.

use crate::apps::{self, Library};
use crate::finder::{self, What, MOST};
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
const CELL: (f32, f32) = (112.0, 104.0);
const SIZE: f32 = 60.0;
const MARGIN: f32 = 90.0;
const CIRCLE: f32 = 46.0;
const GAP: f32 = 44.0;
const WIDTH: f32 = COLUMNS as f32 * CELL.0 + MARGIN * 2.0;

/// How far the Dock-style magnification reaches, and how strong it is at the cursor.
const REACH: f32 = 190.0;
const MAGNIFY: f32 = 0.40;
const PUSH: f32 = 15.0;

const TYPED: Style = Style::ui(17.0, 500);
const NAMED: Style = Style::ui(15.0, 500);
const LABEL: Style = Style::ui(12.0, 500);

/// From the hunt for files, once it knows more.
const HUNTED: u32 = WM_APP + 60;

struct Icon {
    what: What,
    name: String,
    /// What is said about it besides its name.
    said: String,
    /// The name under it, for what shares its picture with others.
    label: String,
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

pub struct Start {
    library: Library,
    text: Option<Text>,
    line: Input,
    icons: Vec<Icon>,
    /// The icon that Enter opens.
    chosen: Option<usize>,
    /// The icon under the cursor.
    over: Option<usize>,
    hunt: Option<Hunt>,
    pictures: HashMap<Art, Option<Rc<Sprite>>>,
    /// The name in the circle while nothing is typed, and how much of it can be seen.
    name: String,
    named: Spring,
    confirming: bool,
    open: Spring,
    closing: bool,
    launched: Option<usize>,
    magnet: Magnet,
    pill: Spring,
    drag: Option<Drag>,
    pressed: Option<usize>,
    panel_behind: bool,
    /// Rows that there is room for, and how many of them are filled.
    rows: usize,
    filled: Spring,
}

impl Start {
    pub fn new() -> Self {
        Self {
            library: Library::default(),
            text: None,
            line: Input::default(),
            icons: Vec::new(),
            chosen: None,
            over: None,
            hunt: None,
            pictures: HashMap::new(),
            name: String::new(),
            named: Spring::at(0.0),
            confirming: false,
            open: Spring::at(0.0),
            closing: false,
            launched: None,
            magnet: Magnet::default(),
            pill: Spring::at(CIRCLE),
            drag: None,
            pressed: None,
            panel_behind: false,
            rows: 2,
            filled: Spring::at(1.0),
        }
    }

    fn toggle(&mut self, win: Win) {
        if win.visible() && !self.closing {
            return self.close(win);
        }
        self.reset();
        let size = self.size();
        let (area, scale) = screen_at(pointer(), true);
        let spare = (self.rows as f32 - self.filled.to) * CELL.1;
        let place = Rect::new(area.x + (area.w - size.0) / 2.0, area.y + (area.h - size.1 + spare) / 2.0, size.0, size.1);
        self.panel_behind = covers_a_window(place.inset(MARGIN), scale);
        win.lay(place, scale);
        win.post(crate::REVEAL, 0, 0);
    }

    /// Loads everything afresh; between uses the menu keeps nothing in memory.
    fn reset(&mut self) {
        let text = self.text.take();
        *self = Self::new();
        self.text = text.or_else(|| Some(Text::new()));
        self.library = Library::load();
        self.search(None);
        self.rows = self.icons.len().max(MOST).div_ceil(COLUMNS);
        self.filled.jump(self.filled.to);
        // The menu blooms outwards from the circle.
        for icon in &mut self.icons {
            let (dx, dy) = (icon.x.to - WIDTH / 2.0, icon.y.to - MARGIN);
            icon.wait = dx.hypot(dy) / 9000.0;
        }
        self.open.to = 1.0;
    }

    /// Something was installed or removed while the menu is open.
    fn renew(&mut self) {
        (self.library, self.pressed) = (Library::load(), None);
        // They know programs by their place in the library before.
        self.icons.clear();
        self.search(None);
    }

    pub fn size(&self) -> (f32, f32) {
        (WIDTH, MARGIN * 2.0 + CIRCLE + GAP + self.rows as f32 * CELL.1)
    }

    fn cell(&self, index: usize, count: usize) -> (f32, f32) {
        let (row, column, in_row) = seat(index, count);
        let left = (WIDTH - in_row as f32 * CELL.0) / 2.0;
        (left + (column as f32 + 0.5) * CELL.0, MARGIN + CIRCLE + GAP + (row as f32 + 0.5) * CELL.1)
    }

    fn picture(&mut self, what: &What) -> Option<Rc<Sprite>> {
        let art = match what {
            What::App(app) => {
                let text = self.text.get_or_insert_with(Text::new);
                let sprite = match (self.library.art(*app), self.library.sign(*app)) {
                    (Some(picture), _) => Some(picture.with_shadow()),
                    (_, Some(sign)) => Some(crate::tile::sign(sign, text).with_shadow()),
                    _ => self.library.icon(*app),
                };
                return sprite.map(Rc::new);
            }
            What::File(found) => finder::picture(&found.path, found.is_folder),
            What::Sum(_) => kit::art::CALCULATOR,
            What::Site(_) | What::Web(_) => finder::GLOBE,
        };
        let load = || kit::art::load(&kit::art::name(art, apps::ICON as f32 / kit::scale::largest())).map(|picture| Rc::new(picture.with_shadow()));
        self.pictures.entry(art).or_insert_with(load).clone()
    }

    /// Moves to a new set of icons: kept ones glide, new ones grow, others shrink away.
    fn arrange(&mut self, found: Vec<What>) {
        let (count, is_typed) = (found.len(), !self.line.is_empty());
        self.filled.to = count.div_ceil(COLUMNS).max(1) as f32;
        let mut before = std::mem::take(&mut self.icons);
        for (i, what) in found.into_iter().enumerate() {
            let (x, y) = self.cell(i, count);
            let (name, said) = what.words(&self.library);
            let shares = is_typed && !(matches!(what, What::App(_)) && said.is_empty());
            let label = match &what {
                What::Web(_) => said.clone(),
                _ if shares => name.clone(),
                _ => String::new(),
            };
            let old = before.iter().position(|icon| icon.what.is(&what)).map(|old| before.remove(old));
            let mut icon = match old {
                Some(old) => Icon { what, name, said, label, ..old },
                None => {
                    let sprite = self.picture(&what);
                    Icon { what, name, said, label, sprite, x: Spring::at(x), y: Spring::at(y), grow: Spring::at(0.0), chosen: Spring::at(0.0), wait: 0.0 }
                }
            };
            (icon.x.to, icon.y.to, icon.grow.to) = (x, y, 1.0);
            self.icons.push(icon);
        }
        for icon in &mut before {
            (icon.grow.to, icon.wait) = (0.0, 0.0);
        }
        self.icons.append(&mut before);
    }

    fn shown(&self) -> usize {
        self.icons.iter().take_while(|icon| icon.grow.to > 0.0).count()
    }

    /// Finds what fits the line. The chosen icon stays the chosen one if only more files were found.
    fn search(&mut self, win: Option<Win>) {
        let typed = self.line.text().trim().to_string();
        if let (Some(win), false) = (win, typed.is_empty()) {
            let window = win.hwnd.0 as isize;
            self.hunt.get_or_insert_with(|| Hunt::start(move || Win { hwnd: HWND(window as *mut _) }.post(HUNTED, 0, 0))).ask(&typed);
        }
        if typed.is_empty() {
            (self.confirming, self.over, self.chosen) = (false, None, None);
            let pinned = self.library.pinned().into_iter().map(What::App).collect();
            return self.arrange(pinned);
        }
        let files = self.hunt.as_ref().map(|hunt| hunt.found(&typed)).unwrap_or_default();
        let found = finder::find(&self.library, files, &typed);
        let before = self.chosen.and_then(|i| self.icons.get(i)).filter(|_| win.is_none());
        let place = before.and_then(|before| found.iter().position(|what| what.is(&before.what)));
        if before.is_some() && place.is_none() && self.chosen > Some(0) {
            // Whoever is choosing already must not lose the icon to one that comes late.
            return;
        }
        (self.confirming, self.over, self.chosen) = (self.confirming && place.is_some(), None, place.or(Some(0)));
        self.arrange(found);
    }

    fn at(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.shown()).find(|i| {
            let icon = &self.icons[*i];
            (x - icon.x.to).abs() < CELL.0 / 2.0 && (y - icon.y.to).abs() < CELL.1 / 2.0
        })
    }

    fn point(&mut self, x: f32, y: f32) {
        self.over = self.at(x, y);
        self.magnet.follow(x, y, self.over.is_some());
        if self.over.is_some() && self.over != self.chosen && !self.line.is_empty() {
            (self.chosen, self.confirming) = (self.over, false);
        }
    }

    fn close(&mut self, win: Win) {
        (self.closing, self.hunt) = (true, None);
        self.open.to = 0.0;
        self.magnet.release();
        win.redraw();
    }

    fn launch(&mut self, win: Win, index: usize, verb: &str) {
        match &self.icons[index].what {
            What::App(app) => {
                let path = &self.library.apps[*app].path;
                if path.starts_with("power:") && !self.confirming {
                    self.confirming = true;
                    return win.redraw();
                }
                spawn(&["--open", path, verb]);
            }
            What::Sum(sum) => kit::input::copy(sum),
            other => _ = other.address().map(|address| spawn(&["--run", &address])),
        }
        self.launched = Some(index);
        self.close(win);
    }

    fn key(&mut self, win: Win, key: u16) {
        let count = self.shown();
        let step = |from: Option<usize>, by: isize| {
            let to = from.map_or(0, |i| i as isize + by);
            (count > 0).then(|| to.clamp(0, count as isize - 1) as usize)
        };
        let (shift, ctrl) = (key_down(VK_SHIFT), key_down(VK_CONTROL));
        let edits = !self.line.is_empty() && (shift || ctrl);
        match VIRTUAL_KEY(key) {
            VK_ESCAPE if self.line.is_empty() => return self.close(win),
            VK_ESCAPE => {
                self.line.clear();
                self.search(Some(win));
            }
            VK_RETURN => return self.chosen.into_iter().for_each(|index| self.launch(win, index, if ctrl && shift { "runas" } else { "open" })),
            VK_TAB => self.chosen = step(self.chosen, if shift { -1 } else { 1 }),
            VK_LEFT if !edits => self.chosen = step(self.chosen, -1),
            VK_RIGHT if !edits => self.chosen = step(self.chosen, 1),
            VK_UP | VK_DOWN => self.chosen = self.chosen.map_or(step(None, 0), |i| Some(neighbour(i, count, key == VK_DOWN.0))),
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

    fn menu(&mut self, win: Win, index: usize, x: f32, y: f32) {
        match &self.icons[index].what {
            What::App(app) => self.app_menu(win, index, *app, x, y),
            What::File(found) => {
                let path = found.path.clone();
                let items = vec![Item::new(1, "Open").glyph("\u{E8A7}").keys("Enter"), Item::new(2, "Show in its folder").glyph("\u{E8B7}")];
                match popup::show(win, win.screen(x, y), items) {
                    Some(1) => self.launch(win, index, "open"),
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

    fn app_menu(&mut self, win: Win, index: usize, app: usize, x: f32, y: f32) {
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
            Some(1) => self.launch(win, index, "open"),
            Some(2) => self.launch(win, index, "runas"),
            Some(3) => {
                match pinned {
                    Some(at) => _ = pins.remove(at),
                    None => pins.push(app),
                }
                apps::save_pins(pins.iter().map(|i| &self.library.apps[*i]));
                if self.line.is_empty() {
                    self.search(None);
                }
            }
            Some(4) => {
                apps::open_kify("--looks");
                self.close(win);
            }
            _ => {}
        }
        win.redraw();
    }

    /// Follows the cursor with a pinned icon and lets the others make room.
    fn drag_to(&mut self, x: f32, y: f32) {
        let Some(drag) = &mut self.drag else { return };
        drag.moving |= (x - drag.from.0).hypot(y - drag.from.1) > 8.0;
        if !drag.moving {
            return;
        }
        let from = drag.icon;
        if let Some(to) = self.at(x, y).filter(|to| *to != from) {
            let icon = self.icons.remove(from);
            self.icons.insert(to, icon);
            let count = self.shown();
            for i in 0..count {
                let (x, y) = self.cell(i, count);
                (self.icons[i].x.to, self.icons[i].y.to) = (x, y);
            }
            self.drag = Some(Drag { icon: to, from: (x, y), moving: true });
        }
    }

    fn drop_icon(&mut self) {
        let pins = self.icons[..self.shown()].iter().filter_map(|icon| match icon.what {
            What::App(app) => Some(&self.library.apps[app]),
            _ => None,
        });
        apps::save_pins(pins);
    }

    /// Everything the icons need this frame. Returns true while something moves.
    fn advance(&mut self, dt: f32) -> bool {
        let mut moving = if self.closing { self.open.step(dt, 0.17, 1.0) } else { self.open.step(dt, 0.36, 0.72) };
        moving |= self.magnet.step(dt, 0.85) | self.pill.step(dt, 0.30, 0.78) | self.named.step(dt, 0.16, 1.0) | self.filled.step(dt, 0.28, 0.90);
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
            moving |= icon.chosen.step(dt, 0.26, 0.75);
            moving |= icon.grow.step(dt, if icon.grow.to > 0.0 { 0.34 } else { 0.16 }, if icon.grow.to > 0.0 { 0.70 } else { 1.0 });
        }
        self.icons.retain(|icon| icon.grow.to > 0.0 || icon.grow.x > 0.02);
        moving
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let (width, height) = self.size();
        let seen = self.open.x.clamp(0.0, 1.0);
        let zoom = 0.84 + 0.16 * self.open.x;
        let middle = (width / 2.0, height / 2.0);
        let zoomed = |x: f32, y: f32| (middle.0 + (x - middle.0) * zoom, middle.1 + (y - middle.1) * zoom);
        if self.panel_behind {
            let corner = zoomed(44.0, 44.0);
            let empty = (self.rows as f32 - self.filled.x) * CELL.1;
            let panel = Rect::new(corner.0, corner.1, (width - 88.0) * zoom, (height - 88.0 - empty) * zoom);
            c.shadow(Rect { y: panel.y + 10.0, ..panel }, 40.0, 30.0, rgba(0x000000, 70).fade(seen));
            c.fill(panel, 40.0, theme::panel().fade(seen));
            c.stroke(panel, 40.0, 1.0, theme::shade(22).fade(seen));
        }
        self.draw_circle(c, zoomed(middle.0, MARGIN + CIRCLE / 2.0), zoom, seen);

        let mut placed: Vec<(usize, f32, f32, f32)> = Vec::with_capacity(self.icons.len());
        for (i, icon) in self.icons.iter().enumerate() {
            let (mut x, mut y) = zoomed(icon.x.x, icon.y.x);
            let dragged = self.drag.as_ref().is_some_and(|d| d.moving && d.icon == i);
            let mut size = SIZE * zoom * (0.5 + 0.5 * icon.grow.x) * (1.0 + 0.16 * icon.chosen.x);
            if dragged {
                (x, y) = (self.magnet.x.x, self.magnet.y.x);
                size *= 1.2;
            } else {
                let pull = self.magnet.pull(x, y, REACH, PUSH);
                size *= 1.0 + MAGNIFY * pull.strength;
                (x, y) = (x + pull.dx, y + pull.dy);
            }
            if self.pressed == Some(i) && !dragged {
                size *= 0.90;
            }
            if self.launched == Some(i) {
                size *= 1.0 + 0.55 * (1.0 - seen);
            }
            placed.push((i, x, y, size));
        }
        self.draw_labels(c, &placed, seen);
        placed.sort_by(|a, b| a.3.total_cmp(&b.3));
        for (i, x, y, size) in placed {
            let fade = seen * (self.icons[i].grow.x * 1.4).clamp(0.0, 1.0);
            self.draw_icon(c, i, Rect::around(x, y, size, size), fade);
        }
    }

    fn draw_icon(&self, c: &mut Canvas, i: usize, at: Rect, fade: f32) {
        let icon = &self.icons[i];
        let halo = icon.chosen.x.clamp(0.0, 1.0);
        if halo > 0.01 {
            let around = at.inset(-12.0);
            c.shadow(around, 22.0, 9.0, rgba(0x000000, 30).fade(halo * fade));
            c.fill(around, 22.0, theme::pick(rgba(0xFFFFFF, 190), theme::raised()).fade(halo * fade));
        }
        if let Some(sprite) = &icon.sprite {
            c.sprite_shadow(sprite, at, at.w * 0.07, rgba(0x000000, 92).fade(fade));
            c.sprite(sprite, at, fade);
        }
    }

    fn draw_labels(&mut self, c: &mut Canvas, placed: &[(usize, f32, f32, f32)], seen: f32) {
        let Some(text) = &mut self.text else { return };
        for (i, x, y, size) in placed {
            let icon = &self.icons[*i];
            // The circle says the name of the chosen one.
            let fade = seen * (icon.grow.x - icon.chosen.x).clamp(0.0, 1.0);
            if icon.label.is_empty() || fade < 0.01 {
                continue;
            }
            let (name, at) = (text.fit(&icon.label, LABEL, CELL.0 - 10.0), (*x, y + size / 2.0 + 13.0));
            if !self.panel_behind {
                text.draw_halo(c, &name, LABEL, at, Align::Centre, rgba(0x000000, 120).fade(fade));
            }
            let ink = if self.panel_behind { theme::ink() } else { theme::WHITE };
            text.draw(c, &name, LABEL, at, Align::Centre, ink.fade(fade));
        }
    }

    fn draw_circle(&mut self, c: &mut Canvas, (x, y): (f32, f32), zoom: f32, seen: f32) {
        let height = CIRCLE * zoom;
        let pill = Rect::around(x, y, self.pill.x.max(CIRCLE) * zoom, height);
        c.shadow(Rect { y: pill.y + 4.0, ..pill }, height / 2.0, 12.0, rgba(0x000000, 44).fade(seen));
        c.fill(pill, height / 2.0, theme::pick(rgba(0xFFFFFF, 226), rgba(0x1C1C1E, 240)).fade(seen));
        c.stroke(pill, height / 2.0, 1.0, theme::shade(26).fade(seen));
        let ghost = self.ghost();
        let Some(text) = &mut self.text else { return };
        if self.line.is_empty() {
            let ink = theme::ink().fade(seen * self.named.x.clamp(0.0, 1.0));
            return c.clipped(pill.inset(6.0), |c| _ = text.draw(c, &self.name, NAMED, (x, y), Align::Centre, ink));
        }
        let field = Rect { x: pill.x + INSIDE, ..field(self.pill.to) };
        c.clipped(pill.inset(8.0), |c| {
            self.line.draw(c, text, TYPED, Rect { y: y - field.h / 2.0, ..field }, theme::ink().fade(seen));
            let typed = text.width(self.line.text(), TYPED) + 4.0;
            if typed + 24.0 < field.w {
                text.draw_fit(c, &ghost, TYPED, (field.x + typed, y - 0.5), field.w - typed, theme::faint().fade(seen));
            }
        });
    }

    /// What follows the typed words: the rest of the chosen name, and what is said about it.
    fn ghost(&self) -> String {
        let Some(icon) = self.chosen.and_then(|i| self.icons.get(i)) else { return String::new() };
        if self.confirming {
            return "  press Enter again".into();
        }
        let typed = self.line.text();
        let rest = match icon.name.get(..typed.len()) {
            Some(start) if start.eq_ignore_ascii_case(typed) => icon.name[typed.len()..].into(),
            _ => format!("   {}", icon.name),
        };
        if icon.said.is_empty() { rest } else { format!("{rest}   {}", icon.said) }
    }

    fn fit_pill(&mut self) {
        (self.pill.to, self.named.to) = (CIRCLE, 0.0);
        if self.line.is_empty() {
            let is_moved = self.drag.as_ref().is_some_and(|drag| drag.moving);
            let named = self.over.or(self.chosen).filter(|_| !is_moved).and_then(|i| self.icons.get(i));
            if let Some(icon) = named {
                self.name.clone_from(&icon.name);
                let text = self.text.get_or_insert_with(Text::new);
                (self.pill.to, self.named.to) = ((text.width(&self.name, NAMED) + 44.0).clamp(CIRCLE, WIDTH - MARGIN), 1.0);
            }
            return;
        }
        let ghost = self.ghost();
        let text = self.text.get_or_insert_with(Text::new);
        let wide = text.width(self.line.text(), TYPED) + text.width(&ghost, TYPED) + INSIDE * 2.0 + 8.0;
        self.pill.to = wide.clamp(150.0, WIDTH - MARGIN);
    }
}

/// From the end of the circle to what is typed in it.
const INSIDE: f32 = 22.0;

/// Where the line is typed once the circle is as `wide` as it should be.
fn field(wide: f32) -> Rect {
    Rect::new((WIDTH - wide) / 2.0 + INSIDE, MARGIN + CIRCLE / 2.0 - 12.0, wide - INSIDE * 2.0, 24.0)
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
            // While a button is down, nothing may move away under it.
            Event::User(HUNTED, ..) if self.hunt.is_some() && self.pressed.is_none() => {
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
                self.pressed = self.at(x, y);
                match (self.pressed, &mut self.text) {
                    (Some(icon), _) if self.line.is_empty() => {
                        self.drag = Some(Drag { icon, from: (x, y), moving: false });
                        win.capture(true);
                    }
                    (None, Some(text)) if field(self.pill.to).has(x, y) => self.line.click(text, TYPED, field(self.pill.to).x, x),
                    _ => {}
                }
                win.redraw();
            }
            Event::Up(Button::Left, x, y) => {
                win.capture(false);
                let pressed = self.pressed.take();
                match self.drag.take() {
                    Some(drag) if drag.moving => {
                        (self.icons[drag.icon].x.x, self.icons[drag.icon].y.x) = (x, y);
                        self.drop_icon();
                    }
                    _ => match self.at(x, y) {
                        Some(index) if pressed == Some(index) => self.launch(win, index, "open"),
                        None if pressed.is_none() && (self.line.is_empty() || !field(self.pill.to).has(x, y)) => self.close(win),
                        _ => {}
                    },
                }
                if !self.closing && !self.line.is_empty() {
                    self.search(None);
                }
                win.redraw();
            }
            Event::Up(Button::Right, x, y) => {
                if let Some(index) = self.at(x, y) {
                    self.menu(win, index, x, y);
                }
            }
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
        self.fit_pill();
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

/// True if any part of `area` lies over an app rather than the bare desktop.
fn covers_a_window(area: Rect, scale: f32) -> bool {
    let (x, y) = area.centre();
    let points = [(x, y), (area.x, area.y), (area.right(), area.y), (area.x, area.bottom()), (area.right(), area.bottom())];
    points.iter().any(|(x, y)| {
        let under = unsafe { GetAncestor(WindowFromPoint(POINT { x: (*x * scale) as i32, y: (*y * scale) as i32 }), GA_ROOT) };
        !kit::sight::is_desktop_part(under)
    })
}

/// `--shot`: draws a scene without opening a window.
pub fn shot(scene: &str, panel_behind: bool, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let mut start = Start::new();
    start.reset();
    start.panel_behind = panel_behind;
    let (width, height) = start.size();
    let mut canvas = Canvas::new(width as i32, height as i32);
    let mut run = |start: &mut Start, seconds: f32| {
        for _ in 0..(seconds * 180.0) as u32 {
            start.fit_pill();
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
    fn typing_finds_icons_and_clearing_brings_the_pinned_ones_back() {
        let mut start = Start::new();
        start.reset();
        let names = |start: &Start| start.icons[..start.shown()].iter().map(|icon| icon.name.clone()).collect::<Vec<_>>();
        let pinned = names(&start);
        assert!(start.chosen.is_none() && start.icons.iter().all(|icon| icon.label.is_empty()));
        start.line.insert("night light");
        start.search(None);
        let last = start.shown() - 1;
        assert!(start.chosen == Some(0) && start.icons[0].name == "Night light" && start.icons[0].label == "Night light");
        assert!(matches!(start.icons[last].what, What::Web(_)) && start.icons[last].label == "Search the web");
        (start.chosen, start.confirming) = (Some(last), true);
        start.search(None);
        assert!(start.chosen == Some(last) && start.confirming, "more files do not move the choice");
        start.icons[last].what = What::Sum("7".into());
        start.search(None);
        assert!(matches!(start.icons[last].what, What::Sum(_)), "nor do they take it away");
        start.line.clear();
        start.search(None);
        assert!(names(&start) == pinned && start.chosen.is_none());
    }

    #[test]
    fn the_circle_says_what_enter_does() {
        let mut start = Start::new();
        start.reset();
        let mut ghost = |words: &str| {
            start.line = Input::default();
            start.line.insert(words);
            start.search(None);
            start.ghost()
        };
        assert_eq!([ghost("night li"), ghost("12*7"), ghost("zzqqzz")], ["ght   Settings", "   = 84   Enter copies it", "   Search the web"]);
    }

    #[test]
    fn windows_behind_the_panel_stay_hidden() {
        let mut start = Start::new();
        (start.panel_behind, start.open, start.filled) = (true, Spring::at(1.0), Spring::at(2.0));
        let (width, height) = start.size();
        let mut canvas = Canvas::new(width as i32, height as i32);
        start.draw(&mut canvas);
        let clear = |x: i32, y: i32| canvas.pixels()[(y * canvas.w + x) as usize] >> 24 < 255;
        let edge = MARGIN as i32;
        assert!(!(edge..canvas.h - edge).any(|y| (edge..canvas.w - edge).any(|x| clear(x, y))));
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
            start.panel_behind = true;
            start.draw(&mut canvas);
            println!("ready after {ready:.1?}, first frame after {:.1?}", begin.elapsed());
            (0..60).for_each(|_| _ = start.advance(0.02));
            let begin = std::time::Instant::now();
            (0..100).for_each(|_| start.draw(&mut canvas));
            println!("a frame of {w}x{h}: {:.1?}", begin.elapsed() / 100);
        }
    }
}
