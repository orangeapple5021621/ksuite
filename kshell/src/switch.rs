//! Alt+Tab: the open windows as icons in one panel, and a highlight that glides between them. A right-click on one
//! offers to end it, which is also there after Alt was let go.

use crate::keys::{self, Turn};
use crate::running::{self, Task};
use kit::window::{pointer, screen_at, switch_to};
use kit::{rgba, theme, Align, Button, Canvas, Event, Rect, Spring, Stretch, Sprite, Style, Text, View, Win};
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

const ICONS: u32 = WM_APP + 11;
const REVEAL: usize = 1;
const WATCH: usize = 2;

/// Letting go of Alt within this many milliseconds switches without showing anything.
const PATIENCE: u32 = 60;

const COLUMNS: usize = 10;
const CELL: f32 = 94.0;
const SIZE: f32 = 60.0;
const PAD: f32 = 20.0;
const FOOTER: f32 = 44.0;
const NARROWEST: f32 = 340.0;
/// Room around the panel for its shadow and for growing.
const MARGIN: f32 = 64.0;

const TITLE: Style = Style::ui(14.0, 600);

/// The button that ends a program, and how far it sits below the middle of the icon.
const END: (f32, f32) = (84.0, 30.0);
const END_DOWN: f32 = 24.0;
const END_WORDS: Style = Style::ui(12.5, 600);

struct Item {
    task: Task,
    icon: Option<Arc<Sprite>>,
    x: Spring,
    y: Spring,
    arrive: Spring,
    chosen: Spring,
    wait: f32,
}

/// The highlight behind the chosen window.
#[derive(Clone, Copy, Default)]
struct Glow {
    x: Stretch,
    y: Spring,
}

impl Glow {
    const HALF: f32 = CELL / 2.0 - 3.0;

    fn jump(&mut self, (x, y): (f32, f32)) {
        self.x.jump(x - Self::HALF, x + Self::HALF);
        self.y.jump(y);
    }

    fn go(&mut self, (x, y): (f32, f32)) {
        self.x.go(x - Self::HALF, x + Self::HALF);
        self.y.to = y;
    }

    fn step(&mut self, dt: f32) -> bool {
        self.x.step(dt) | self.y.step(dt, 0.24, 0.86)
    }

    fn area(&self) -> Rect {
        let (left, right) = (self.x.low.x, self.x.high.x);
        Rect::new(left, self.y.x - Self::HALF, (right - left).max(1.0), Self::HALF * 2.0)
    }
}

#[derive(Default)]
pub struct Switcher {
    text: Option<Text>,
    items: Vec<Item>,
    chosen: usize,
    glow: Glow,
    /// The title that is shown, the one it replaces, and how far along that is.
    title: String,
    before: String,
    change: Spring,
    backwards: bool,
    width: Spring,
    height: Spring,
    open: Spring,
    closing: bool,
    /// The window that the button to end it is shown for, how far it has come up, and whether the pointer is on it.
    ending: Option<HWND>,
    end: Spring,
    on_end: bool,
    /// It closes because a window was chosen, not because the user changed their mind.
    switched: bool,
    cursor: POINT,
}

/// Creates the hidden window and starts to follow which windows are used.
pub fn create() -> windows::core::Result<Win> {
    let win = Win::overlay("kshell switcher", WS_EX_TOPMOST | WS_EX_NOACTIVATE, Box::new(Switcher::default()))?;
    running::watch(win, ICONS);
    Ok(win)
}

/// How many icons share a row, and the size of the panel around them.
fn panel(count: usize) -> (usize, f32, f32) {
    let columns = if count > COLUMNS { count.div_ceil(count.div_ceil(COLUMNS)) } else { count.max(1) };
    let rows = count.div_ceil(columns).max(1);
    (columns, (columns as f32 * CELL + PAD * 2.0).max(NARROWEST), rows as f32 * CELL + PAD + FOOTER)
}

/// Where icon `index` sits, measured from the middle of the panel.
fn place(index: usize, count: usize) -> (f32, f32) {
    let (columns, _, height) = panel(count);
    let (row, column) = (index / columns, index % columns);
    let in_row = if row == (count - 1) / columns { (count - 1) % columns + 1 } else { columns };
    ((column as f32 - (in_row - 1) as f32 / 2.0) * CELL, PAD - height / 2.0 + (row as f32 + 0.5) * CELL)
}

fn cursor() -> POINT {
    let mut at = POINT::default();
    let _ = unsafe { GetCursorPos(&mut at) };
    at
}

impl Switcher {
    fn with(tasks: Vec<Task>, chosen: usize) -> Self {
        let count = tasks.len();
        let (_, width, height) = panel(count);
        let item = |(i, task): (usize, Task)| {
            let (x, y) = place(i, count);
            let far = (x - place(chosen, count).0).abs() / CELL;
            Item {
                icon: task.icon(),
                task,
                x: Spring::at(x),
                y: Spring::at(y),
                arrive: Spring { to: 1.0, ..Default::default() },
                chosen: Spring::at(0.0),
                wait: far.min(6.0) * 0.010,
            }
        };
        let mut switcher = Self {
            text: Some(Text::new()),
            items: tasks.into_iter().enumerate().map(item).collect(),
            chosen,
            change: Spring::at(1.0),
            width: Spring::at(width),
            height: Spring::at(height),
            ..Default::default()
        };
        switcher.glow.jump(place(chosen, count));
        switcher.title = switcher.fitted(chosen);
        switcher
    }

    fn fitted(&mut self, index: usize) -> String {
        let room = self.width.to - PAD * 2.0 - 8.0;
        let title = &self.items[index].task.title;
        self.text.get_or_insert_with(Text::new).fit(title, TITLE, room)
    }

    fn begin(&mut self, win: Win, turn: Turn) {
        let tasks = running::list();
        let Some(first) = tasks.first() else { return keys::stop_switching() };
        let chosen = match turn {
            Turn::Back => tasks.len() - 1,
            _ if running::is_in_front(first) => 1 % tasks.len(),
            _ => 0,
        };
        if win.visible() {
            win.hide();
        }
        *self = Self::with(tasks, chosen);
        win.timer(REVEAL, PATIENCE, 0);
    }

    fn reveal(&mut self, win: Win) {
        let (area, scale) = screen_at(pointer(), true);
        let (w, h) = (self.width.to + MARGIN * 2.0, self.height.to + MARGIN * 2.0);
        win.lay(Rect::new(area.x + (area.w - w) / 2.0, area.y + (area.h - h) / 2.0, w, h), scale);
        let _ = unsafe { SetWindowPos(win.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        self.open.to = 1.0;
        self.cursor = cursor();
        win.timer(WATCH, 150, 50);
        win.post(crate::REVEAL, 0, 0);
    }

    fn turn(&mut self, win: Win, turn: Turn) {
        let count = self.items.len();
        if count == 0 || self.closing {
            return match turn {
                Turn::Next | Turn::Back => self.begin(win, turn),
                _ => {}
            };
        }
        let columns = panel(count).0;
        match turn {
            // The button waits for the hand to get there.
            Turn::Go if self.ending.is_some() => return,
            _ => self.ending = None,
        }
        match turn {
            Turn::Next | Turn::Right => self.choose(win, (self.chosen + 1) % count, false),
            Turn::Back | Turn::Left => self.choose(win, (self.chosen + count - 1) % count, true),
            Turn::Up if self.chosen >= columns => self.choose(win, self.chosen - columns, true),
            Turn::Down if self.chosen + columns < count => self.choose(win, self.chosen + columns, false),
            Turn::Up | Turn::Down => {}
            Turn::Go => self.finish(win, true),
            Turn::Cancel => self.finish(win, false),
            Turn::Close => self.close_window(self.chosen),
        }
    }

    fn choose(&mut self, win: Win, index: usize, backwards: bool) {
        if index != self.chosen {
            self.chosen = index;
            self.point_out(backwards);
            win.redraw();
        }
    }

    /// Sends the highlight and the title to the chosen window.
    fn point_out(&mut self, backwards: bool) {
        self.glow.go(place(self.chosen, self.items.len()));
        let title = self.fitted(self.chosen);
        self.before = std::mem::replace(&mut self.title, title);
        self.change = Spring { to: 1.0, ..Default::default() };
        self.backwards = backwards;
    }

    fn close_window(&self, index: usize) {
        if let Some(item) = self.items.get(index) {
            let _ = unsafe { PostMessageW(Some(item.task.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }

    fn offer_end(&mut self, win: Win, index: usize) {
        let window = self.items[index].task.window;
        self.ending = Some(window).filter(|window| self.ending != Some(*window));
        (self.end, self.on_end) = (Spring::default(), false);
        self.choose(win, index, index < self.chosen);
        // What was pressed before does not count.
        self.is_dismissed(win);
        win.redraw();
    }

    fn end_button(&self) -> Option<Rect> {
        let item = self.items.iter().find(|item| Some(item.task.window) == self.ending)?;
        Some(Rect::around(item.x.to, item.y.to + END_DOWN, END.0, END.1))
    }

    /// Whether something beside the panel was clicked, or Esc was pressed. Without Alt, nobody else says so.
    fn is_dismissed(&self, win: Win) -> bool {
        let (x, y) = win.inside(pointer());
        let (w, h) = win.size();
        let is_inside = Rect::around(w / 2.0, h / 2.0, self.width.to, self.height.to).has(x, y);
        let (is_clicked, is_left) = (keys::was_pressed(&[VK_LBUTTON, VK_RBUTTON]), keys::was_pressed(&[VK_ESCAPE]));
        is_left || is_clicked && !is_inside
    }

    fn finish(&mut self, win: Win, switch: bool) {
        win.stop_timer(REVEAL);
        win.stop_timer(WATCH);
        keys::stop_switching();
        if let (true, Some(item)) = (switch, self.items.get(self.chosen)) {
            switch_to(item.task.window);
        }
        if win.visible() {
            (self.closing, self.switched, self.open.to) = (true, switch, 0.0);
            win.redraw();
        } else {
            *self = Self::default();
        }
    }

    /// Drops windows that have closed; the others move together.
    fn tidy(&mut self, win: Win) {
        let count = self.items.len();
        let gone = |item: &Item| !item.task.is_open();
        let before = self.items[..self.chosen].iter().filter(|item| gone(item)).count();
        self.items.retain(|item| !gone(item));
        if self.items.len() == count {
            return;
        }
        if self.end_button().is_none() {
            self.ending = None;
        }
        let count = self.items.len();
        if count == 0 {
            return self.finish(win, false);
        }
        self.chosen = (self.chosen - before).min(count - 1);
        (_, self.width.to, self.height.to) = panel(count);
        for (i, item) in self.items.iter_mut().enumerate() {
            (item.x.to, item.y.to) = place(i, count);
        }
        self.point_out(false);
        win.redraw();
    }

    fn at(&self, win: Win, x: f32, y: f32) -> Option<usize> {
        let (w, h) = win.size();
        let (x, y) = (x - w / 2.0, y - h / 2.0);
        self.items.iter().position(|item| Rect::around(item.x.to, item.y.to, CELL, CELL).has(x, y))
    }

    fn is_on_end(&self, win: Win, x: f32, y: f32) -> bool {
        let (w, h) = win.size();
        self.end_button().is_some_and(|button| button.has(x - w / 2.0, y - h / 2.0))
    }

    /// Returns true while something moves.
    fn advance(&mut self, dt: f32) -> bool {
        let mut moving = if self.closing { self.open.step(dt, 0.15, 1.0) } else { self.open.step(dt, 0.26, 0.78) };
        moving |= self.glow.step(dt) | self.change.step(dt, 0.22, 1.0);
        self.end.to = self.ending.is_some() as u8 as f32;
        moving |= self.end.step(dt, 0.22, 0.72);
        moving |= self.width.step(dt, 0.30, 0.9) | self.height.step(dt, 0.30, 0.9);
        for (i, item) in self.items.iter_mut().enumerate() {
            item.chosen.to = (self.chosen == i) as u8 as f32;
            moving |= item.chosen.step(dt, 0.30, 0.58) | item.x.step(dt, 0.30, 0.85) | item.y.step(dt, 0.30, 0.85);
            if item.wait > 0.0 {
                item.wait -= dt;
                moving = true;
            } else {
                moving |= item.arrive.step(dt, 0.30, 0.68);
            }
        }
        moving
    }

    fn draw(&mut self, c: &mut Canvas) {
        c.clear(rgba(0, 0));
        let seen = self.open.x.clamp(0.0, 1.0);
        // It arrives from slightly smaller, and leaves towards the window that was chosen.
        let zoom = if self.switched { 1.05 - 0.05 * seen } else { 0.90 + 0.10 * self.open.x };
        let (cx, cy) = (c.w as f32 / 2.0, c.h as f32 / 2.0);
        let zoomed = |r: Rect| Rect::new(cx + r.x * zoom, cy + r.y * zoom, r.w * zoom, r.h * zoom);

        let back = zoomed(Rect::around(0.0, 0.0, self.width.x, self.height.x));
        c.shadow(Rect { y: back.y + 12.0, ..back }, 30.0, 34.0, rgba(0x000000, 76).fade(seen));
        c.fill(back, 30.0, theme::panel().fade(seen));
        c.stroke(back, 30.0, 1.0, theme::shade(22).fade(seen));

        let glow = zoomed(self.glow.area());
        c.shadow(Rect { y: glow.y + 2.0, ..glow }, 20.0, 8.0, rgba(0x000000, 34).fade(seen));
        c.fill(glow, 20.0, theme::raised().fade(seen));

        for item in &self.items {
            let picked = item.chosen.x;
            let mut size = SIZE * (0.6 + 0.4 * item.arrive.x) * (1.0 + 0.14 * picked);
            if self.switched {
                size *= 1.0 + 0.45 * (1.0 - seen) * picked.clamp(0.0, 1.0);
            }
            let at = zoomed(Rect::around(item.x.x, item.y.x - 1.5 * picked, size, size));
            let is_ending = self.ending == Some(item.task.window);
            let fade = seen * item.arrive.x.clamp(0.0, 1.0) * if is_ending { 1.0 - 0.55 * self.end.x.clamp(0.0, 1.0) } else { 1.0 };
            match &item.icon {
                Some(icon) => {
                    c.sprite_shadow(icon, at, at.w * 0.07, rgba(0x000000, 84).fade(fade));
                    c.sprite(icon, at, fade);
                }
                None => {
                    let disc = at.inset(at.w * 0.04);
                    c.fill(disc, disc.w * 0.24, theme::press().fade(fade));
                    let text = self.text.get_or_insert_with(Text::new);
                    text.draw(c, "\u{E737}", Style::icon(24.0), disc.centre(), Align::Centre, theme::muted().fade(fade));
                }
            }
        }

        if let Some(button) = self.end_button() {
            let (up, grown) = (self.end.x.clamp(0.0, 1.0), 0.8 + 0.2 * self.end.x);
            let at = zoomed(Rect::around(button.centre().0, button.centre().1, button.w * grown, button.h * grown));
            let red = if self.on_end { theme::danger().towards(theme::WHITE, 0.14) } else { theme::danger() };
            c.shadow(Rect { y: at.y + 3.0, ..at }, at.h / 2.0, 10.0, rgba(0x000000, 90).fade(seen * up));
            c.fill(at, at.h / 2.0, red.fade(seen * up));
            let text = self.text.get_or_insert_with(Text::new);
            text.draw(c, "End task", END_WORDS, at.centre(), Align::Centre, theme::WHITE.fade(seen * up));
        }

        let y = back.bottom() - FOOTER * zoom / 2.0 - 3.0;
        let way = if self.backwards { -14.0 } else { 14.0 };
        // The old title is gone before the new one can be read.
        let (new, old) = ((self.change.x * 1.5 - 0.5).clamp(0.0, 1.0), (1.0 - self.change.x * 2.6).clamp(0.0, 1.0));
        let text = self.text.get_or_insert_with(Text::new);
        text.draw(c, &self.title, TITLE, (cx + way * (1.0 - new), y), Align::Centre, theme::ink().fade(seen * new));
        if old > 0.0 {
            text.draw(c, &self.before, TITLE, (cx - way * (1.0 - old), y), Align::Centre, theme::ink().fade(seen * old));
        }
    }
}

impl View for Switcher {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(keys::SWITCH, turn, _) => {
                if let Some(turn) = Turn::ALL.get(turn) {
                    self.turn(win, *turn);
                }
            }
            Event::User(ICONS, ..) => {
                self.items.iter_mut().filter(|item| item.icon.is_none()).for_each(|item| item.icon = item.task.icon());
                win.redraw();
            }
            Event::User(crate::REVEAL, ..) if !self.items.is_empty() && !self.closing => win.show(SW_SHOWNA),
            Event::Timer(REVEAL) => {
                win.stop_timer(REVEAL);
                if !self.items.is_empty() {
                    self.reveal(win);
                }
            }
            Event::Timer(WATCH) => {
                // Locking the PC and the like can swallow the moment Alt is let go.
                match self.ending {
                    _ if keys::alt_is_held() => self.tidy(win),
                    None => self.finish(win, true),
                    Some(_) if self.is_dismissed(win) => self.finish(win, false),
                    Some(_) => self.tidy(win),
                }
            }
            Event::Shown(false) if self.closing => *self = Self::default(),
            _ if self.closing => {}
            Event::Move(x, y) if self.ending.is_some() => {
                let is_on = self.is_on_end(win, x, y);
                if std::mem::replace(&mut self.on_end, is_on) != is_on {
                    win.redraw();
                }
            }
            Event::Move(x, y) => {
                // The panel can open right under a cursor that nobody is moving.
                let now = cursor();
                if (now.x - self.cursor.x).abs() + (now.y - self.cursor.y).abs() > 4 {
                    if let Some(index) = self.at(win, x, y) {
                        self.choose(win, index, index < self.chosen);
                    }
                }
            }
            Event::Up(Button::Left, x, y) if self.is_on_end(win, x, y) => {
                self.ending.take().into_iter().for_each(running::end);
                if !keys::alt_is_held() {
                    self.finish(win, false);
                }
                win.redraw();
            }
            Event::Up(Button::Right, x, y) => {
                if let Some(index) = self.at(win, x, y) {
                    self.offer_end(win, index);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(index) = self.at(win, x, y) {
                    self.choose(win, index, index < self.chosen);
                    self.finish(win, true);
                }
            }
            Event::Up(Button::Middle, x, y) => {
                if let Some(index) = self.at(win, x, y) {
                    self.close_window(index);
                }
            }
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

/// Made-up windows with the icons of installed apps.
fn sample(count: usize) -> Vec<Task> {
    let library = crate::apps::Library::load();
    let names = library.pinned().into_iter().map(|app| library.apps[app].clone()).chain(library.apps.iter().cloned());
    names.take(count).map(|app| Task::sample(app.name, app.path)).collect()
}

/// `--shot-switch COUNT[,open=MS|glide=MS|leave=MS|end=MS]`: draws the panel without opening a window.
pub fn shot(scene: &str, path: &str) -> std::io::Result<()> {
    kit::settings::Settings::load();
    let (count, moment) = scene.split_once(',').unwrap_or((scene, ""));
    let tasks = sample(count.parse().unwrap_or(6).max(1));
    let library = crate::apps::Library::load();
    let icons: Vec<_> = tasks.iter().map(|task| library.apps.iter().position(|app| app.name == task.title)).collect();
    let mut switcher = Switcher::with(tasks, 1 % icons.len());
    for (item, app) in switcher.items.iter_mut().zip(icons) {
        item.icon = app.and_then(|app| library.icon(app)).map(Arc::new);
    }
    switcher.open.to = 1.0;
    let mut canvas = Canvas::new((switcher.width.x + MARGIN * 2.0) as i32, (switcher.height.x + MARGIN * 2.0) as i32);
    let run = |switcher: &mut Switcher, ms: f32| (0..(ms * 0.18) as u32).for_each(|_| _ = switcher.advance(1.0 / 180.0));
    let (moment, ms) = moment.split_once('=').map_or((moment, 0.0), |(name, ms)| (name, ms.parse().unwrap_or(0.0)));
    match moment {
        "open" => run(&mut switcher, ms),
        "glide" => {
            run(&mut switcher, 1500.0);
            switcher.chosen = (switcher.chosen + 1) % switcher.items.len();
            switcher.point_out(false);
            run(&mut switcher, ms);
        }
        "end" => {
            // Made-up windows are all the same one, so only the chosen one may stay so.
            let chosen = switcher.chosen;
            switcher.items[chosen].task.window = HWND(1 as *mut _);
            run(&mut switcher, 1500.0);
            switcher.ending = Some(switcher.items[chosen].task.window);
            run(&mut switcher, ms);
        }
        "leave" => {
            run(&mut switcher, 1500.0);
            (switcher.closing, switcher.switched, switcher.open.to) = (true, true, 0.0);
            run(&mut switcher, ms);
        }
        _ => run(&mut switcher, 1500.0),
    }
    switcher.draw(&mut canvas);
    canvas.save(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(switcher: &mut Switcher) -> usize {
        (1..2000).find(|_| !switcher.advance(1.0 / 180.0)).expect("never comes to rest")
    }

    #[test]
    fn every_icon_has_a_place_inside_the_panel() {
        for count in 1..=60 {
            let (columns, width, height) = panel(count);
            let places: Vec<_> = (0..count).map(|i| place(i, count)).collect();
            assert!(columns <= COLUMNS);
            for (i, (x, y)) in places.iter().enumerate() {
                assert!(x.abs() + CELL / 2.0 <= width / 2.0, "{i} of {count} sticks out sideways");
                assert!(y - CELL / 2.0 >= -height / 2.0 && y + CELL / 2.0 <= height / 2.0 - FOOTER + 0.01, "{i} of {count} sticks out");
                assert!(places[..i].iter().all(|(a, b)| (a - x).abs() + (b - y).abs() > CELL - 0.01), "{i} of {count} overlaps");
            }
        }
    }

    #[test]
    fn the_highlight_stretches_and_settles_on_the_chosen_icon() {
        let mut switcher = Switcher::with(sample(6), 1);
        switcher.open.to = 1.0;
        settle(&mut switcher);
        switcher.chosen = 2;
        switcher.point_out(false);
        let mut widest = 0f32;
        while switcher.advance(1.0 / 180.0) {
            widest = widest.max(switcher.glow.area().w);
        }
        assert!(widest > Glow::HALF * 2.0 + 8.0 && widest < CELL * 2.0, "{widest}");
        let (x, y) = place(2, 6);
        assert_eq!(switcher.glow.area().centre(), (x, y));
    }

    /// Any number of windows, tapped through faster than the animation can follow.
    #[test]
    fn drawing_survives_fast_tapping() {
        for count in [1, 2, 5, 11, 33] {
            let mut switcher = Switcher::with(sample(count), 1 % count);
            switcher.open.to = 1.0;
            let mut canvas = Canvas::new((switcher.width.x + MARGIN * 2.0) as i32, (switcher.height.x + MARGIN * 2.0) as i32);
            for step in 0..count * 2 {
                switcher.chosen = (switcher.chosen + 1) % count;
                switcher.point_out(step % 3 == 0);
                (0..4).for_each(|_| _ = switcher.advance(1.0 / 144.0));
                switcher.draw(&mut canvas);
            }
            assert!(settle(&mut switcher) < 400);
        }
    }

    #[test]
    fn the_end_button_stays_inside_the_panel_and_on_its_own_icon() {
        for wanted in [1, 2, 5, 11, 12, 33] {
            let mut switcher = Switcher::with(sample(wanted), 0);
            let count = switcher.items.len();
            let (_, width, height) = panel(count);
            for i in 0..count {
                switcher.items[i].task.window = HWND((i + 1) as *mut _);
            }
            for i in 0..count {
                switcher.ending = Some(switcher.items[i].task.window);
                let button = switcher.end_button().expect("no button");
                let (x, y) = button.centre();
                assert!(x.abs() + button.w / 2.0 <= width / 2.0 && y.abs() + button.h / 2.0 <= height / 2.0, "{i} of {count} sticks out");
                let covered = switcher.items.iter().filter(|item| Rect::around(item.x.to, item.y.to, CELL, CELL).has(x, y)).count();
                assert_eq!(covered, 1, "{i} of {count} lies on a neighbour");
            }
        }
        let mut switcher = Switcher::with(sample(3), 0);
        switcher.ending = Some(HWND(0x7FFF_FFF0 as *mut _));
        assert!(switcher.end_button().is_none(), "a window that is gone has no button");
    }

    /// The whole way with real windows, on a hidden desktop so nothing shows on the user's screen.
    #[test]
    fn switches_between_real_windows() {
        use std::time::Duration;
        use windows::core::{w, PCWSTR};
        use windows::Win32::Foundation::{GENERIC_ALL, HWND};
        use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop, DESKTOP_CONTROL_FLAGS};

        let screen = std::thread::spawn(|| unsafe {
            let desktop = CreateDesktopW(w!("ksuite switch test"), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(desktop).unwrap();
            kit::window::init();
            let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MINIMIZE;
            let window = |name: PCWSTR| CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), name, style, 0, 0, 300, 200, None, None, None, None).unwrap();
            let windows = [w!("one"), w!("two"), w!("three")].map(|name| {
                let window = window(name);
                // The first one otherwise stays hidden if the test itself was started that way.
                let _ = ShowWindow(window, SW_SHOWMINNOACTIVE);
                window.0 as isize
            });
            let switcher = create().unwrap().hwnd.0 as isize;
            let tasks = running::list();
            let names: Vec<String> = tasks.iter().map(|task| task.title.clone()).collect();
            let order: Vec<_> = tasks.iter().map(|task| task.window.0 as isize).collect();

            let hand = std::thread::spawn(move || {
                let handle = |window: isize| HWND(window as *mut _);
                let press = |turn: Turn| PostMessageW(Some(handle(switcher)), keys::SWITCH, WPARAM(turn as usize), LPARAM(0)).unwrap();
                let shown = || IsWindowVisible(handle(switcher)).as_bool();
                let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
                let open = || order.iter().map(|window| !IsIconic(handle(*window)).as_bool()).collect::<Vec<_>>();

                press(Turn::Next);
                press(Turn::Go);
                let flashed = (0..20).any(|_| {
                    wait(10);
                    shown()
                });
                let after_tap = open();

                press(Turn::Next);
                let appeared = (0..30).any(|_| {
                    wait(10);
                    shown()
                });
                press(Turn::Next);
                press(Turn::Go);
                wait(600);
                let (left, after_hold) = (!shown(), open());
                PostThreadMessageW(GetWindowThreadProcessId(handle(switcher), None), WM_QUIT, WPARAM(0), LPARAM(0)).unwrap();
                (names, flashed, after_tap, appeared, left, after_hold)
            });
            kit::window::run();
            let _ = windows;
            hand.join().unwrap()
        });
        let (mut names, flashed, after_tap, appeared, left, after_hold) = screen.join().unwrap();
        names.sort_unstable();
        assert_eq!(names, ["one", "three", "two"]);
        assert!(!flashed, "a quick tap must not show the panel");
        assert_eq!(after_tap, [true, false, false], "a quick tap goes to the last used window");
        assert!(appeared && left, "the panel appeared: {appeared}, and left again: {left}");
        assert_eq!(after_hold.iter().filter(|open| **open).count(), 2, "{after_hold:?}");
    }

    /// `cargo test --release -p kshell switch_cost -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn switch_cost() {
        let start = std::time::Instant::now();
        let mut switcher = Switcher::with(sample(10), 1);
        println!("ready after {:?}", start.elapsed());
        switcher.open.to = 1.0;
        let mut canvas = Canvas::new((switcher.width.x + MARGIN * 2.0) as i32, (switcher.height.x + MARGIN * 2.0) as i32);
        let mut times: Vec<_> = (0..300).map(|i| {
            if i % 30 == 0 {
                switcher.chosen = (switcher.chosen + 1) % 10;
                switcher.point_out(false);
            }
            let start = std::time::Instant::now();
            switcher.advance(1.0 / 180.0);
            switcher.draw(&mut canvas);
            start.elapsed()
        }).collect();
        times.sort();
        println!("a frame of {}x{}: {:?}, slowest {:?}", canvas.w, canvas.h, times[150], times[299]);
    }
}
