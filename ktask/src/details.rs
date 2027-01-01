//! The page with every process on its own. A click opens one up: what it is, and what can be done about it.

use crate::process::{self, About, Change, PRIORITIES};
use crate::sample::Process;
use crate::view::{megabytes, LIST_HEAD, PLAIN, SMALL};
use crate::actions;
use kit::{theme, Align, Canvas, Icon, Rect, Shelf, Shuffle, Spot, Spring, Stretch, Style, Text};

pub const ROW: f32 = 36.0;
const PANEL: f32 = 164.0;
const LABEL: Style = Style::ui(12.0, 600);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Column {
    Id,
    State,
    User,
    Threads,
    Cpu,
    Memory,
}

/// Titles, and how far from the right end of a row each column ends or, if it reads from the left, begins.
const COLUMNS: [(Column, &str, f32, Align); 6] = [
    (Column::Id, "Number", 462.0, Align::Right),
    (Column::State, "State", 432.0, Align::Left),
    (Column::User, "Run by", 356.0, Align::Left),
    (Column::Threads, "Threads", 184.0, Align::Right),
    (Column::Cpu, "Processor", 100.0, Align::Right),
    (Column::Memory, "Memory", 14.0, Align::Right),
];

/// What can be clicked here. Rows are known by their place in the list.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Sort(Column),
    Row(usize),
    Priority(usize),
    Cores(usize),
    End,
    EndAll,
    Pause,
    Show,
    Copy,
}

type Key = (u32, u64);

fn key(process: &Process) -> Key {
    (process.id, process.started)
}

/// A row that is opened up, or one that is folding.
struct Open {
    key: Key,
    about: About,
    room: Spring,
    /// The highlights behind the chosen priority and cores.
    marks: [Stretch; 2],
    drawn: bool,
}

#[derive(Default)]
pub struct Details {
    rows: Vec<Process>,
    all: Vec<Process>,
    sort: Option<Column>,
    backwards: bool,
    open: Option<Open>,
    folding: Option<Open>,
    /// Which End button was pressed once.
    asking: Option<Part>,
    shuffle: Shuffle,
}

/// What the page needs to draw.
pub struct Place<'a> {
    pub text: &'a mut Text,
    pub icons: &'a mut Shelf,
    pub over: Option<Part>,
    pub hot: Vec<(Rect, Part)>,
    /// How far down the list is.
    pub scroll: f32,
}

impl Details {
    pub fn show(&mut self, all: &[Process], find: &str, calm: bool) {
        self.all = all.to_vec();
        let find = find.to_lowercase();
        let fits = |p: &&Process| find.is_empty() || p.file.to_lowercase().contains(&find) || p.id.to_string().starts_with(&find) || p.user.to_lowercase().contains(&find);
        self.rows = self.all.iter().filter(fits).cloned().collect();
        self.arrange(calm);
        if let Some(open) = &mut self.open {
            match self.rows.iter().find(|process| key(process) == open.key) {
                Some(process) => open.about.refresh(process),
                None => (self.open, self.asking) = (None, None),
            }
        }
        let still_there = |open: &mut Open| !self.rows.iter().any(|process| key(process) == open.key);
        self.folding.take_if(still_there);
    }

    fn arrange(&mut self, calm: bool) {
        self.rows.sort_by_cached_key(|p| (p.file.to_lowercase(), p.started));
        match self.sort {
            Some(Column::Id) => self.rows.sort_by_key(|p| p.id),
            Some(Column::State) => self.rows.sort_by_key(|p| !p.is_paused),
            Some(Column::User) => self.rows.sort_by_cached_key(|p| (p.user.is_empty(), p.user.to_lowercase())),
            Some(Column::Threads) => self.rows.sort_by_key(|p| std::cmp::Reverse(p.threads)),
            Some(Column::Cpu) => self.rows.sort_by_key(|p| std::cmp::Reverse(((p.cpu * 1000.0).round() as u32, p.memory))),
            Some(Column::Memory) => self.rows.sort_by_key(|p| std::cmp::Reverse(p.memory)),
            None => {}
        }
        if self.backwards {
            self.rows.reverse();
        }
        if calm { self.shuffle.forget() } else { self.shuffle.begin(0.0) }
    }

    pub fn leave(&mut self) {
        (self.open, self.folding, self.asking) = (None, None, None);
        self.shuffle.forget();
    }

    /// How tall the whole list is, with what is opened up.
    pub fn height(&self) -> f32 {
        let room = |open: &Option<Open>| open.as_ref().map_or(0.0, |open| open.room.to * PANEL);
        self.rows.len() as f32 * ROW + room(&self.open) + room(&self.folding)
    }

    fn chosen(&self) -> Option<&Process> {
        let open = self.open.as_ref()?;
        self.rows.iter().find(|process| key(process) == open.key)
    }

    /// Folds what is open. Returns whether anything was.
    pub fn close(&mut self) -> bool {
        self.asking = None;
        let Some(open) = self.open.take() else { return false };
        self.folding = Some(Open { room: Spring { to: 0.0, ..open.room }, ..open });
        true
    }

    pub fn forget_question(&mut self) {
        self.asking = None;
    }

    /// The top and bottom of what is open, from the start of the list.
    pub fn opened(&self) -> Option<(f32, f32)> {
        let open = self.open.as_ref()?;
        let top = self.rows.iter().position(|process| key(process) == open.key)? as f32 * ROW;
        Some((top, top + ROW + PANEL))
    }

    /// Returns true if something was changed that the next reading will show.
    pub fn click(&mut self, part: Part) -> bool {
        let asked = self.asking.take();
        if let Part::Row(i) = part {
            let same = self.open.as_ref().is_some_and(|open| self.rows.get(i).is_some_and(|process| key(process) == open.key));
            self.close();
            if let Some(process) = self.rows.get(i).filter(|_| !same) {
                let about = About::read(process, &self.all);
                let back = self.folding.take_if(|open| open.key == key(process)).map_or(0.0, |open| open.room.x);
                self.open = Some(Open { key: key(process), about, room: Spring { x: back, v: 0.0, to: 1.0 }, marks: Default::default(), drawn: false });
            }
            return false;
        }
        if let Part::Sort(column) = part {
            // Once for this column, twice for the other way round, three times for the usual order.
            (self.sort, self.backwards) = match (self.sort == Some(column), self.backwards) {
                (false, _) => (Some(column), false),
                (true, false) => (Some(column), true),
                (true, true) => (None, false),
            };
            self.arrange(false);
            return false;
        }
        let Some(process) = self.chosen().cloned() else { return false };
        let change = match part {
            Part::Priority(i) => Change::Priority(i),
            Part::Cores(i) => Change::Cores(i),
            Part::Pause => Change::Pause(!process.is_paused),
            Part::End | Part::EndAll if asked == Some(part) => {
                process::end(&process, &self.all, part == Part::EndAll);
                return true;
            }
            Part::End | Part::EndAll => {
                self.asking = Some(part);
                return false;
            }
            Part::Show => {
                match kit::sibling("kfiles.exe") {
                    Some(files) => actions::open(&files, &format!("--select \"{}\"", process.path), false),
                    None => actions::open("explorer.exe", &format!("/select,\"{}\"", process.path), false),
                }
                return false;
            }
            Part::Copy => {
                let about = self.open.as_ref().map(|open| (open.about.command.as_str(), open.about.facts.as_str())).unwrap_or_default();
                kit::input::copy(&format!("{} ({})\r\n{}\r\n{}\r\n{}", process.file, process.id, process.path, about.0, about.1));
                return false;
            }
            Part::Row(_) | Part::Sort(_) => return false,
        };
        process::change(&process, change);
        if let Some(open) = &mut self.open {
            open.about.refresh(&process);
        }
        true
    }

    /// Asks to end what is open, and does so when asked again.
    pub fn delete(&mut self) -> bool {
        self.chosen().is_some_and(can_change) && self.click(Part::End)
    }

    pub fn head(&mut self, c: &mut Canvas, place: &mut Place, body: Rect) {
        let y = body.y + LIST_HEAD / 2.0;
        for (column, title, from_right, align) in COLUMNS {
            let on = self.sort == Some(column);
            let (style, ink) = if on { (LABEL, theme::ink()) } else { (SMALL, theme::muted()) };
            let x = body.right() - 8.0 - from_right;
            let wide = place.text.draw(c, title, style, (x, y - 0.5), align, ink);
            let left = if align == Align::Right { x - wide } else { x };
            if on {
                let glyph = if self.backwards { "\u{E70E}" } else { "\u{E70D}" };
                let beside = if align == Align::Right { left - 10.0 } else { left + wide + 10.0 };
                place.text.draw(c, glyph, Style::icon(8.0), (beside, y), Align::Centre, theme::accent());
            }
            place.hot.push((Rect::new(left - 14.0, body.y, wide + 24.0, LIST_HEAD), Part::Sort(column)));
        }
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for open in self.open.iter_mut().chain(&mut self.folding) {
            moving |= open.room.step(dt, 0.34, 0.9);
            open.marks.iter_mut().for_each(|mark| moving |= mark.step(dt));
        }
        self.folding.take_if(|open| open.room.x <= 0.001);
        self.shuffle.step(dt);
        moving
    }

    /// Ends the frame. True while rows are on their way.
    pub fn moving(&mut self) -> bool {
        self.shuffle.moving()
    }

    pub fn draw(&mut self, c: &mut Canvas, place: &mut Place, area: Rect) {
        let mut top = area.y + 6.0 - place.scroll;
        let rows = std::mem::take(&mut self.rows);
        for (i, process) in rows.iter().enumerate() {
            let own = key(process);
            let is_open = self.open.as_ref().is_some_and(|open| open.key == own);
            let mut panel = if is_open { self.open.take() } else { self.folding.take_if(|open| open.key == own) };
            let room = panel.as_ref().map_or(0.0, |open| (open.room.x * PANEL).max(0.0));
            let home = Rect::new(area.x + 8.0, top, area.w - 16.0, ROW);
            top += ROW + room;
            if home.y < area.bottom() && home.bottom() + room > area.y {
                let list_y = home.y + place.scroll;
                let (spot, there) = self.shuffle.place(&own, Spot { y: list_y, ..Spot::default() });
                let r = Rect { y: (home.y + spot.y - list_y).round(), ..home };
                if let Some(open) = &mut panel {
                    let around = Rect { h: ROW + room, ..r };
                    c.fill(around.inset(1.0), 12.0, theme::hover());
                    let inside = Rect::new(r.x, r.y + ROW, r.w, (room - 4.0).max(0.0));
                    if inside.h > 1.0 {
                        let hot = place.hot.len();
                        c.clipped(inside, |c| self.panel(c, place, open, process, inside));
                        if is_open { cut(&mut place.hot[hot..], inside) } else { place.hot.truncate(hot) }
                    }
                } else if place.over == Some(Part::Row(i)) {
                    c.fill(r.inset(1.0), 10.0, theme::hover());
                }
                row(c, place, process, r, there);
                place.hot.push((home, Part::Row(i)));
            }
            match is_open {
                true => self.open = panel,
                false => self.folding = panel.or(self.folding.take()),
            }
        }
        self.rows = rows;
        cut(&mut place.hot, area);
    }

    fn panel(&self, c: &mut Canvas, place: &mut Place, open: &mut Open, process: &Process, r: Rect) {
        let (x, right) = (r.x + 42.0, r.right() - 14.0);
        let about = &open.about;
        let y = r.y + 10.0;
        let title = if about.title.is_empty() { &process.file } else { &about.title };
        let wide = place.text.draw(c, title, Style::ui(13.0, 600), (x, y), Align::Left, theme::ink());
        let path = if process.path.is_empty() { "Windows doesn't say where it is" } else { &process.path };
        place.text.draw_fit(c, path, SMALL, (x + wide + 12.0, y), right - x - wide - 12.0, theme::muted());
        let command = if about.command.is_empty() { "Started without a command line that can be read" } else { &about.command };
        place.text.draw_fit(c, command, SMALL, (x, y + 22.0), right - x, theme::muted());
        place.text.draw_fit(c, &about.facts, SMALL, (x, y + 43.0), right - x, theme::muted());
        if !can_change(process) {
            place.text.draw(c, "Windows needs this one, so it stays as it is", SMALL, (x, y + 76.0), Align::Left, theme::faint());
            return;
        }

        let y = y + 76.0;
        let names: Vec<&str> = PRIORITIES.iter().map(|(name, _)| *name).collect();
        let after = choice(c, place, "Priority", (x, y), &names, about.priority, &mut open.marks[0], open.drawn, Part::Priority);
        let kinds: Vec<&str> = process::cores().iter().map(|(name, _)| *name).collect();
        if kinds.len() > 1 {
            choice(c, place, "Cores", (after + 26.0, y), &kinds, about.cores, &mut open.marks[1], open.drawn, Part::Cores);
        }
        open.drawn = true;

        let y = y + 40.0;
        let mut left = x;
        let has_children = process::children(process, &self.all).next().is_some();
        let pause = if process.is_paused { "Continue" } else { "Pause" };
        let buttons = [
            (Part::End, "End", true),
            (Part::EndAll, "End with all it started", has_children),
            (Part::Pause, pause, process.id != std::process::id()),
            (Part::Show, "Show the file", !process.path.is_empty()),
            (Part::Copy, "Copy", true),
        ];
        for (part, label, _) in buttons.into_iter().filter(|(.., there)| *there) {
            let asks = self.asking == Some(part);
            let own = place.text.width(label, LABEL);
            let label = if asks { "Sure?" } else { label };
            // No button may slide under the mouse that is about to say yes.
            let pill = Rect::new(left, y - 13.0, place.text.width(label, LABEL).max(own) + 28.0, 26.0);
            let (fill, ink) = match asks {
                true => (theme::danger(), theme::WHITE),
                false => (if place.over == Some(part) { theme::press() } else { theme::raised() }, theme::ink()),
            };
            c.fill(pill, 13.0, fill);
            if !asks {
                c.stroke(pill, 13.0, 1.0, theme::line());
            }
            place.text.draw(c, label, LABEL, (pill.centre().0, y - 0.5), Align::Centre, ink);
            place.hot.push((pill, part));
            left = pill.right() + 8.0;
        }
    }
}

fn can_change(process: &Process) -> bool {
    !actions::is_needed(&process.file)
}

/// Whatever is scrolled half out of `area` only reacts where it is visible.
fn cut(hot: &mut [(Rect, Part)], area: Rect) {
    for (r, _) in hot.iter_mut().filter(|(_, part)| !matches!(part, Part::Sort(_))) {
        let (top, bottom) = (r.y.max(area.y), r.bottom().min(area.bottom()));
        (r.y, r.h) = (top, (bottom - top).max(0.0));
    }
}

fn row(c: &mut Canvas, place: &mut Place, process: &Process, r: Rect, there: f32) {
    let y = r.centre().1;
    let spot = Rect::around(r.x + 20.0, y, 20.0, 20.0);
    match place.icons.get(&process.path) {
        Icon::Ready(icon) => c.sprite(icon, spot, there),
        Icon::Coming => {}
        Icon::Missing => _ = place.text.draw(c, "\u{E74C}", Style::icon(15.0), spot.centre(), Align::Centre, theme::faint().fade(there)),
    }
    let (ink, muted) = (theme::ink().fade(there), theme::muted().fade(there));
    let edge = |from_right: f32| r.right() - from_right;
    let [id, state, user, threads, cpu, memory] = COLUMNS.map(|(.., from_right, _)| edge(from_right));
    place.text.draw_fit(c, &process.file, PLAIN, (r.x + 42.0, y - 0.5), id - 66.0 - r.x - 42.0, ink);
    place.text.draw(c, &process.id.to_string(), PLAIN, (id, y - 0.5), Align::Right, muted);
    let (what, colour) = if process.is_paused { ("Paused", theme::accent().fade(there)) } else { ("Running", muted) };
    place.text.draw(c, what, PLAIN, (state, y - 0.5), Align::Left, colour);
    let owner = if process.user.is_empty() { "Windows" } else { &process.user };
    place.text.draw_fit(c, owner, PLAIN, (user, y - 0.5), threads - user - 52.0, muted);
    place.text.draw(c, &process.threads.to_string(), PLAIN, (threads, y - 0.5), Align::Right, muted);
    let busy = if process.cpu >= 0.05 { theme::accent().fade(there) } else { muted };
    place.text.draw(c, &format!("{:.1}%", process.cpu * 100.0), PLAIN, (cpu, y - 0.5), Align::Right, busy);
    place.text.draw(c, &megabytes(process.memory), PLAIN, (memory, y - 0.5), Align::Right, ink);
}

/// A label and a few choices side by side. Returns where it ends.
#[allow(clippy::too_many_arguments)]
fn choice(c: &mut Canvas, place: &mut Place, label: &str, (x, y): (f32, f32), names: &[&str], chosen: Option<usize>, mark: &mut Stretch, glide: bool, part: fn(usize) -> Part) -> f32 {
    let start = x + place.text.draw(c, label, SMALL, (x, y - 0.5), Align::Left, theme::muted()) + 12.0;
    let widths: Vec<f32> = names.iter().map(|name| place.text.width(name, SMALL) + 22.0).collect();
    let frame = Rect::new(start, y - 14.0, widths.iter().sum::<f32>() + 4.0, 28.0);
    c.fill(frame, 9.0, theme::shade(16));
    let begin = |i: usize| widths[..i].iter().sum::<f32>();
    if let Some(i) = chosen {
        let (low, high) = (begin(i), begin(i) + widths[i]);
        if glide { mark.go(low, high) } else { mark.jump(low, high) }
        c.fill(Rect::new(start + 2.0 + mark.low.x, frame.y + 2.0, mark.high.x - mark.low.x, 24.0), 7.0, theme::raised());
    }
    for (i, name) in names.iter().enumerate() {
        let r = Rect::new(start + 2.0 + begin(i), frame.y, widths[i], frame.h);
        let ink = if chosen == Some(i) || place.over == Some(part(i)) { theme::ink() } else { theme::muted() };
        place.text.draw(c, name, SMALL, (r.centre().0, y - 0.5), Align::Centre, ink);
        place.hot.push((r, part(i)));
    }
    frame.right()
}

/// The glyph for the dock.
pub const GLYPH: &str = "\u{E9D5}";

/// For pictures: opens the row of a program.
pub fn open_for_picture(details: &mut Details, file: &str) {
    if let Some(i) = details.rows.iter().position(|process| process.file.eq_ignore_ascii_case(file)) {
        details.click(Part::Row(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some(id: u32, file: &str, memory: u64) -> Process {
        Process { id, file: file.into(), memory, started: id as u64, ..Default::default() }
    }

    #[test]
    fn columns_sort_both_ways_and_back() {
        let mut details = Details::default();
        details.show(&[some(1, "b.exe", 5), some(2, "A.exe", 1), some(3, "c.exe", 9)], "", true);
        let order = |details: &Details| details.rows.iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(order(&details), [2, 1, 3]);
        for wanted in [[3, 1, 2], [2, 1, 3], [2, 1, 3]] {
            details.click(Part::Sort(Column::Memory));
            assert_eq!(order(&details), wanted);
        }
        details.show(&[some(1, "b.exe", 5), some(12, "x.exe", 1)], "12", true);
        assert_eq!(order(&details), [12], "a number finds its process");
    }

    #[test]
    fn what_is_open_stays_open_until_it_ends() {
        let mut details = Details::default();
        let all = [some(1, "b.exe", 5), some(2, "a.exe", 1)];
        details.show(&all, "", true);
        details.click(Part::Row(1));
        assert_eq!(details.height(), ROW * 2.0 + PANEL);
        details.click(Part::Sort(Column::Memory));
        assert_eq!((details.chosen().unwrap().id, details.opened().unwrap().0), (1, 0.0));
        assert!(!details.click(Part::End) && details.asking == Some(Part::End), "it asks first");
        details.show(&all[1..], "", true);
        assert!(details.open.is_none() && details.asking.is_none());
        details.show(&all, "", true);
        details.click(Part::Row(0));
        details.click(Part::Row(0));
        assert!(details.open.is_none() && details.folding.is_some(), "a second click folds it");
    }
}
