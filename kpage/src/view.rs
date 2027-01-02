//! The window: the glass or a page on the left with all pages below, and everything there is to choose on the right.

use crate::frame::{self, Grip};
use crate::picture::{Kind, Page, Seen};
use crate::scanner::{Abilities, Choices, Colour, Known, Source};
use crate::worker::{Ask, Helpers, Spot, Told};
use kit::dialog::Dialog;
use kit::popup::{self, Item, Mark};
use kit::window::{key_down, Pointer};
use kit::{rgb, rgba, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Style, Text, View, Win};
use kpick::files::Wish;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const START: u32 = WM_APP + 71;
const TOLD: u32 = WM_APP + 72;

const SIDE: f32 = 320.0;
const HEADER: f32 = 48.0;
const ROW: f32 = 46.0;
const PLAIN: Style = Style::ui(13.0, 400);
/// The row of small pages at the bottom.
const STRIP: f32 = 104.0;
const SMALL: (f32, f32) = (54.0, 72.0);
const SMALL_STEP: f32 = 68.0;

/// Papers and their sizes in inches.
const PAPERS: [(&str, f32, f32); 7] = [
    ("A4", 8.268, 11.693),
    ("Letter", 8.5, 11.0),
    ("Legal", 8.5, 14.0),
    ("A5", 5.827, 8.268),
    ("A6, postcard", 4.134, 5.827),
    ("Photo, 10 \u{D7} 15 cm", 3.937, 5.906),
    ("Business card", 3.346, 2.165),
];

/// How long a button that takes the place of another one does nothing.
const MOMENT: Duration = Duration::from_millis(700);
/// What helps if there is no scanner.
const HELP: &str = if cfg!(windows) { "Add one in Settings" } else { "Look again" };
const OWN_SIZE: &str = "Your own";

const COLOURS: [(Colour, &str); 3] = [(Colour::Colour, "Colour"), (Colour::Grey, "Grey"), (Colour::Black, "Black and white")];

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Hot {
    Close,
    Scanner,
    FromGlass,
    FromFeeder,
    BothSides,
    Colour,
    Dots,
    Size,
    Kind,
    Look,
    Scan,
    Save,
    Stop,
    AddOne,
    ShowSaved,
    Glass,
    Page(usize),
    TurnLeft,
    TurnRight,
    Earlier,
    Later,
    Away,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    /// Waits to hear which scanners there are, or for one to say what it can.
    Asking,
    Ready,
    Looking(f32),
    /// Which page since the start, and how much of it.
    Scanning(usize, f32),
    Saving,
}

struct Leaf {
    page: Page,
    small: Option<Seen>,
    is_saved: bool,
}

/// What was asked for last, so that nothing is asked twice.
type Wanted = (usize, u32, (i32, i32));

pub struct Desk {
    helpers: Option<Helpers>,
    scanners: Option<Vec<Known>>,
    scanner: Option<Known>,
    can: Abilities,
    choices: Choices,
    kind: Kind,
    state: State,
    problem: String,
    /// A scanner that hangs may take a minute to notice.
    is_stopping: bool,
    /// When the last scan ended.
    ended: Option<Instant>,
    saved: Option<PathBuf>,
    /// The whole glass, from the last look.
    look: Option<PathBuf>,
    leaves: Vec<Leaf>,
    /// The page that is shown. The glass without one.
    shown: Option<usize>,
    glass: Option<(Seen, (i32, i32))>,
    seen: Option<(Seen, Wanted)>,
    wanted: Option<Wanted>,
    wanted_glass: Option<(i32, i32)>,
    comes: Spring,
    slide: Spring,
    /// Where the glass was drawn.
    bed: Rect,
    grip: Option<(Grip, (f32, f32), Rect)>,
    over: Option<Hot>,
    held: Option<Hot>,
    mouse: (f32, f32),
    hot: Vec<(Rect, Hot)>,
    glow: HashMap<Hot, Spring>,
    knobs: HashMap<Hot, Spring>,
    text: Text,
}

impl Desk {
    pub fn new() -> Self {
        Self {
            helpers: None,
            scanners: None,
            scanner: None,
            can: Abilities::default(),
            choices: Choices { source: Source::Glass, both_sides: false, colour: Colour::Colour, dots: 300, area: None },
            kind: Kind::Pdf,
            state: State::Asking,
            problem: String::new(),
            is_stopping: false,
            ended: None,
            saved: None,
            look: None,
            leaves: Vec::new(),
            shown: None,
            glass: None,
            seen: None,
            wanted: None,
            wanted_glass: None,
            comes: Spring::at(1.0),
            slide: Spring::default(),
            bed: Rect::default(),
            grip: None,
            over: None,
            held: None,
            mouse: (0.0, 0.0),
            hot: Vec::new(),
            glow: HashMap::new(),
            knobs: HashMap::new(),
            text: Text::new(),
        }
    }

    fn ask(&self, ask: Ask) {
        if let Some(helpers) = &self.helpers {
            helpers.ask(ask);
        }
    }

    fn open(&mut self, scanner: Known) {
        self.state = State::Asking;
        self.problem.clear();
        self.ask(Ask::Open(scanner.id.clone()));
        self.scanner = Some(scanner);
        (self.look, self.glass, self.wanted_glass) = (None, None, None);
        self.can = Abilities::default();
    }

    fn hear(&mut self, win: Win) {
        while let Some(word) = self.helpers.as_ref().and_then(|helpers| helpers.told.try_recv().ok()) {
            match word {
                Told::Scanners(Ok(all)) => {
                    let first = all.iter().find(|one| self.scanner.as_ref().is_some_and(|now| now.id == one.id)).or(all.first()).cloned();
                    self.scanners = Some(all);
                    match first {
                        Some(first) => self.open(first),
                        None => (self.scanner, self.state) = (None, State::Ready),
                    }
                }
                Told::Scanners(Err(problem)) => {
                    self.scanners = Some(Vec::new());
                    (self.problem, self.state) = (problem, State::Ready);
                }
                Told::Ready(Ok(can)) => {
                    self.can = can;
                    self.state = State::Ready;
                    self.fit_choices();
                }
                Told::Ready(Err(problem)) => (self.problem, self.state) = (problem, State::Ready),
                Told::Part(page, part) => match self.state {
                    State::Looking(_) => self.state = State::Looking(part),
                    State::Scanning(..) => self.state = State::Scanning(page, part),
                    _ => {}
                },
                Told::Looked(file) => {
                    self.look = Some(file);
                    self.wanted_glass = None;
                }
                Told::Page(page) => {
                    let place = self.leaves.len();
                    self.leaves.push(Leaf { page, small: None, is_saved: false });
                    self.saved = None;
                    self.show(Some(place));
                    self.want_small(win, place);
                }
                Told::Over(problem) => {
                    (self.is_stopping, self.ended) = (false, Some(Instant::now()));
                    if let Some(problem) = problem {
                        self.problem = problem;
                    }
                    self.state = State::Ready;
                }
                Told::Seen { spot: Spot::Glass, room, seen, .. } => {
                    self.glass = Some((seen, room));
                    self.comes.jump(0.0);
                    self.comes.to = 1.0;
                }
                Told::Seen { spot: Spot::Page(number), turns, room, seen } => {
                    let is_other = self.seen.as_ref().is_none_or(|(_, before)| (before.0, before.1) != (number, turns));
                    self.seen = Some((seen, (number, turns, room)));
                    if is_other {
                        self.comes.jump(0.0);
                    }
                    self.comes.to = 1.0;
                }
                Told::Seen { spot: Spot::Small(number), turns, seen, .. } => {
                    if let Some(leaf) = self.leaves.iter_mut().find(|leaf| number_of(&leaf.page) == number && leaf.page.turns == turns) {
                        leaf.small = Some(seen);
                    }
                }
                Told::Saved(Ok(file)) => {
                    self.leaves.iter_mut().for_each(|leaf| leaf.is_saved = true);
                    (self.saved, self.state) = (Some(file), State::Ready);
                }
                Told::Saved(Err(problem)) => (self.problem, self.state) = (format!("Not saved. {problem}"), State::Ready),
                Told::Failed(problem) => self.problem = problem,
            }
        }
    }

    /// Another scanner may not have what was chosen.
    fn fit_choices(&mut self) {
        if self.can.bed(self.choices.source).is_none() {
            self.choices.source = if self.can.glass.is_some() { Source::Glass } else { Source::Feeder };
        }
        let Some(bed) = self.can.bed(self.choices.source) else { return };
        if !bed.dots.contains(&self.choices.dots) {
            self.choices.dots = bed.dots.iter().copied().min_by_key(|dots| (dots - 300).abs()).unwrap_or(300);
        }
        if !bed.colours.contains(&self.choices.colour) {
            self.choices.colour = bed.colours.first().copied().unwrap_or_default();
        }
        if let Some([x, y, w, h]) = self.choices.area {
            let (w, h) = (w.min(bed.size.0), h.min(bed.size.1));
            self.choices.area = Some([x.min(bed.size.0 - w), y.min(bed.size.1 - h), w, h]);
        }
    }

    fn want_small(&self, win: Win, place: usize) {
        if let (Some(helpers), Some(leaf)) = (&self.helpers, self.leaves.get(place)) {
            let scale = win.scale();
            helpers.see(Spot::Small(number_of(&leaf.page)), &leaf.page.file, leaf.page.turns, ((SMALL.0 * scale) as i32, (SMALL.1 * scale) as i32));
        }
    }

    fn show(&mut self, place: Option<usize>) {
        self.shown = place.filter(|place| *place < self.leaves.len());
        self.wanted = None;
        let end = self.shown.map_or(0.0, |place| place as f32);
        self.slide.to = end;
    }

    fn is_idle(&self) -> bool {
        self.state == State::Ready
    }

    fn is_ready(&self) -> bool {
        self.is_idle() && self.can.bed(self.choices.source).is_some()
    }

    fn look(&mut self) {
        if self.is_ready() && self.choices.source == Source::Glass {
            self.problem.clear();
            self.show(None);
            self.state = State::Looking(0.0);
            self.ask(Ask::Look(Source::Glass));
        }
    }

    fn scan(&mut self) {
        if self.is_ready() {
            self.problem.clear();
            self.state = State::Scanning(0, 0.0);
            self.ask(Ask::Scan(self.choices.clone()));
        }
    }

    /// Returns whether there is nothing left to save.
    fn save(&mut self, win: Win) -> bool {
        if self.leaves.is_empty() || !self.is_idle() {
            return false;
        }
        let now = kit::clock::local(kit::clock::now());
        let name = format!("Scan {}-{:02}-{:02} {:02}{:02}.{}", now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, self.kind.ending());
        let types: Vec<(&str, String)> = Kind::ALL.into_iter().map(|kind| (kind.name(), format!("*.{}", kind.ending()))).collect();
        let types: Vec<(&str, &str)> = types.iter().map(|(name, pattern)| (*name, pattern.as_str())).collect();
        let near = self.saved.clone();
        let wish = Wish { mode: "save", title: "Save the pages", near: near.as_deref(), name: &name, types: &types, kind: self.kind as usize };
        let Some(to) = kit::window::modal(|| wish.ask(win.hwnd)).into_iter().next() else { return false };
        self.problem.clear();
        self.kind = Kind::of(&to).unwrap_or(self.kind);
        self.state = State::Saving;
        let pages = self.leaves.iter().map(|leaf| leaf.page.clone()).collect();
        if let Some(helpers) = &self.helpers {
            helpers.save(pages, to, self.kind);
        }
        true
    }

    fn turn(&mut self, win: Win, by: u32) {
        if let Some(place) = self.shown {
            let leaf = &mut self.leaves[place];
            leaf.page.turns = (leaf.page.turns + by) % 4;
            leaf.is_saved = false;
            self.wanted = None;
            self.want_small(win, place);
        }
    }

    fn move_page(&mut self, by: isize) {
        let Some(place) = self.shown else { return };
        let Some(to) = place.checked_add_signed(by).filter(|to| *to < self.leaves.len()) else { return };
        self.leaves.swap(place, to);
        self.leaves.iter_mut().for_each(|leaf| leaf.is_saved = false);
        self.shown = Some(to);
        self.slide.to = to as f32;
    }

    fn throw_away(&mut self) {
        let Some(place) = self.shown.filter(|_| self.is_idle()) else { return };
        let leaf = self.leaves.remove(place);
        let _ = std::fs::remove_file(leaf.page.file);
        self.show(if self.leaves.is_empty() { None } else { Some(place.min(self.leaves.len() - 1)) });
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    /// Lets the user pick from a list that opens under a row.
    fn pick(&self, win: Win, hot: Hot, items: Vec<Item>) -> Option<u32> {
        let row = self.hot.iter().find(|(_, own)| *own == hot)?.0;
        kit::window::modal(|| popup::show(win, win.screen(row.x + 100.0, row.bottom() - 4.0), items))
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => win.ask_to_close(),
            Hot::FromGlass => self.come_from(Source::Glass),
            Hot::FromFeeder => self.come_from(Source::Feeder),
            Hot::BothSides => self.choices.both_sides ^= true,
            Hot::Look => self.look(),
            Hot::Scan => self.scan(),
            // "Stop" was here a moment ago, and that is what was meant then.
            Hot::Save if self.ended.is_some_and(|ended| ended.elapsed() < MOMENT) => {}
            Hot::Save => _ = self.save(win),
            Hot::Glass => self.show(None),
            Hot::Page(place) => self.show(Some(place)),
            Hot::TurnLeft => self.turn(win, 3),
            Hot::TurnRight => self.turn(win, 1),
            Hot::Earlier => self.move_page(-1),
            Hot::Later => self.move_page(1),
            Hot::Away => self.throw_away(),
            Hot::Stop => {
                if let Some(helpers) = &self.helpers {
                    helpers.stop();
                    self.is_stopping = true;
                }
            }
            Hot::ShowSaved => {
                if let Some(file) = &self.saved {
                    kit::show_in_folder(file);
                }
            }
            Hot::AddOne if cfg!(not(windows)) => {
                self.state = State::Asking;
                self.ask(Ask::Scanners);
            }
            Hot::AddOne => {
                if let Some(settings) = kit::sibling("ksettings.exe") {
                    let _ = std::process::Command::new(settings).arg("devices").spawn();
                }
            }
            Hot::Scanner => {
                let all = self.scanners.clone().unwrap_or_default();
                let mut items: Vec<Item> = all.iter().zip(1..).map(|(one, id)| Item::new(id, &one.name).mark(Mark::Dot, Some(one) == self.scanner.as_ref())).collect();
                items.extend([Item::line(), Item::new(1000, "Look for scanners again")]);
                match self.pick(win, hot, items) {
                    Some(1000) => {
                        self.state = State::Asking;
                        self.ask(Ask::Scanners);
                    }
                    Some(id) => self.open(all[id as usize - 1].clone()),
                    None => {}
                }
            }
            Hot::Colour => {
                let all = self.can.bed(self.choices.source).map(|bed| bed.colours.clone()).unwrap_or_default();
                let items = COLOURS.iter().zip(1..).filter(|((colour, _), _)| all.contains(colour)).map(|((colour, name), id)| Item::new(id, *name).mark(Mark::Dot, *colour == self.choices.colour)).collect();
                if let Some(id) = self.pick(win, hot, items) {
                    self.choices.colour = COLOURS[id as usize - 1].0;
                }
            }
            Hot::Dots => {
                let all = self.can.bed(self.choices.source).map(|bed| bed.dots.clone()).unwrap_or_default();
                let items = all.iter().map(|dots| Item::new(*dots as u32, describe(*dots)).mark(Mark::Dot, *dots == self.choices.dots)).collect();
                if let Some(dots) = self.pick(win, hot, items) {
                    self.choices.dots = dots as i32;
                }
            }
            Hot::Kind => {
                let items = Kind::ALL.iter().zip(1..).map(|(kind, id)| Item::new(id, kind.name()).mark(Mark::Dot, *kind == self.kind)).collect();
                if let Some(id) = self.pick(win, hot, items) {
                    self.kind = Kind::ALL[id as usize - 1];
                }
            }
            Hot::Size => {
                let Some(bed) = self.can.bed(self.choices.source).cloned() else { return };
                let now = self.size_name();
                let whole = Item::new(1, self.whole_name()).mark(Mark::Dot, self.choices.area.is_none());
                let fits = PAPERS.iter().zip(2..).filter(|((_, w, h), _)| *w <= bed.size.0 + 0.06 && *h <= bed.size.1 + 0.06);
                let items = std::iter::once(whole).chain(fits.map(|((name, ..), id)| Item::new(id, *name).mark(Mark::Dot, now == *name))).collect();
                match self.pick(win, hot, items) {
                    Some(1) => self.choices.area = None,
                    Some(id) => {
                        let (_, w, h) = PAPERS[id as usize - 2];
                        self.choices.area = Some([0.0, 0.0, w.min(bed.size.0), h.min(bed.size.1)]);
                        self.show(self.shown.filter(|_| self.choices.source == Source::Feeder));
                    }
                    None => {}
                }
            }
        }
    }

    fn come_from(&mut self, source: Source) {
        // What was marked on the glass says nothing about the sheets in the feeder.
        if self.size_name() == OWN_SIZE {
            self.choices.area = None;
        }
        self.choices.source = source;
        self.fit_choices();
        if source == Source::Glass {
            self.show(None);
        }
    }

    fn whole_name(&self) -> &'static str {
        if self.choices.source == Source::Glass { "The whole glass" } else { "As large as possible" }
    }

    fn size_name(&self) -> &'static str {
        let (Some([_, _, w, h]), Some(bed)) = (self.choices.area, self.can.bed(self.choices.source)) else { return self.whole_name() };
        let is_that = |(_, wide, tall): &&(&str, f32, f32)| (wide.min(bed.size.0) - w).abs() < 0.01 && (tall.min(bed.size.1) - h).abs() < 0.01;
        PAPERS.iter().find(is_that).map_or(OWN_SIZE, |(name, ..)| *name)
    }

    /// Where the part that is scanned lies in the window.
    fn part(&self) -> Option<Rect> {
        let bed = self.can.glass.as_ref()?;
        let [x, y, w, h] = self.choices.area?;
        let by = self.bed.w / bed.size.0;
        Some(Rect::new(self.bed.x + x * by, self.bed.y + y * by, w * by, h * by))
    }

    fn can_mark(&self) -> bool {
        self.shown.is_none() && self.choices.source == Source::Glass && self.can.glass.is_some() && self.is_idle() && self.bed.w > 0.0
    }

    fn grip_at(&self, x: f32, y: f32) -> Option<Grip> {
        if !self.can_mark() || self.at(x, y).is_some() {
            return None;
        }
        frame::grip(self.part(), self.bed, (x, y))
    }

    fn drag(&mut self, x: f32, y: f32) {
        let (Some((grip, from, before)), Some(bed)) = (self.grip, self.can.glass.as_ref()) else { return };
        let part = frame::dragged(grip, before, self.bed, from, (x, y));
        let by = bed.size.0 / self.bed.w;
        self.choices.area = Some([(part.x - self.bed.x) * by, (part.y - self.bed.y) * by, part.w * by, part.h * by]);
    }

    fn key(&mut self, win: Win, key: VIRTUAL_KEY) {
        let control = key_down(VK_CONTROL);
        let step = |by: isize| match (self.shown, self.leaves.len()) {
            (_, 0) => None,
            (None, _) => if by > 0 { Some(0) } else { None },
            (Some(0), _) if by < 0 && self.can.glass.is_some() => None,
            (Some(now), all) => Some(now.saturating_add_signed(by).min(all - 1)),
        };
        match key {
            VK_ESCAPE if matches!(self.state, State::Looking(_) | State::Scanning(..)) => self.press(win, Hot::Stop),
            VK_ESCAPE => win.ask_to_close(),
            VK_S if control => _ = self.save(win),
            // Whichever button is the main one.
            VK_RETURN if self.leaves.is_empty() => self.scan(),
            VK_RETURN => _ = self.save(win),
            VK_SPACE => self.look(),
            VK_LEFT | VK_UP => self.show(step(-1)),
            VK_RIGHT | VK_DOWN => self.show(step(1)),
            VK_DELETE => self.throw_away(),
            VK_R if control => self.turn(win, if key_down(VK_SHIFT) { 3 } else { 1 }),
            _ => {}
        }
    }

    fn close(&mut self, win: Win) {
        if self.leaves.iter().any(|leaf| !leaf.is_saved) {
            let ask = Dialog::new(if self.leaves.len() == 1 { "Save this page?" } else { "Save these pages?" }, "They are gone for good otherwise.");
            match ask.buttons(&["Save", "Don't save", "Cancel"]).ask(Some(win)).button {
                0 => {
                    self.save(win);
                    return;
                }
                1 => {}
                _ => return,
            }
        }
        // The pages go with it.
        self.helpers = None;
        kit::window::quit();
    }
}

/// Every page has a file of its own, so that tells them apart.
fn number_of(page: &Page) -> usize {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    page.file.hash(&mut hasher);
    hasher.finish() as usize
}

fn describe(dots: i32) -> String {
    let about = match dots {
        ..=150 => ", small files",
        300 => ", for letters",
        600 => ", for photos",
        _ => "",
    };
    format!("{dots} dots per inch{about}")
}

impl View for Desk {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(START, ..) => {
                let window = win.hwnd.0 as isize;
                self.helpers = Some(Helpers::start(move || Win { hwnd: HWND(window as *mut _) }.post(TOLD, 0, 0)));
                self.ask(Ask::Scanners);
            }
            Event::User(TOLD, ..) => self.hear(win),
            // Somebody may have switched it on meanwhile.
            Event::Active(true) if self.is_idle() && self.scanners.as_ref().is_some_and(Vec::is_empty) => {
                self.state = State::Asking;
                self.ask(Ask::Scanners);
            }
            Event::Move(x, y) => {
                self.mouse = (x, y);
                self.drag(x, y);
                self.over = self.at(x, y).filter(|_| self.grip.is_none());
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if let Some(grip) = self.grip_at(x, y) {
                    self.grip = Some((grip, (x, y), self.part().unwrap_or(self.bed)));
                    win.capture(true);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some((grip, from, _)) = self.grip.take() {
                    win.capture(false);
                    // A click beside it takes the mark away.
                    if grip == Grip::New && (x - from.0).abs().max((y - from.1).abs()) < 4.0 {
                        self.choices.area = None;
                    }
                } else if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                }
            }
            Event::Wheel(by) if !self.leaves.is_empty() => self.key(win, if by > 0.0 { VK_LEFT } else { VK_RIGHT }),
            Event::Key(key) => self.key(win, VIRTUAL_KEY(key)),
            Event::Close => self.close(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.at(x, y).is_none() && self.grip_at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        let (x, y) = self.mouse;
        self.grip.map(|(grip, ..)| grip).or_else(|| self.grip_at(x, y)).map_or(Pointer::Arrow, Grip::pointer)
    }

    fn least(&self) -> (i32, i32) {
        (720, 620)
    }
}

impl Desk {
    fn glow(&self, hot: Hot) -> f32 {
        self.glow.get(&hot).map_or(0.0, |glow| glow.x)
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        for hot in [self.over, self.held].into_iter().flatten() {
            self.glow.entry(hot).or_default();
        }
        let over = self.over;
        let mut moving = self.comes.step(dt, 0.22, 1.0) | self.slide.step(dt, 0.3, 0.95);
        self.glow.iter_mut().for_each(|(hot, glow)| {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        });
        for (hot, on) in [(Hot::BothSides, self.choices.both_sides), (Hot::FromFeeder, self.choices.source == Source::Feeder)] {
            let to = on as u8 as f32;
            let knob = self.knobs.entry(hot).or_insert_with(|| Spring::at(to));
            knob.to = to;
            moving |= knob.step(dt, 0.25, 0.8);
        }
        c.clear(theme::pick(rgb(0xECEDF0), theme::page()));
        self.hot.clear();
        let strip = if self.leaves.is_empty() { 0.0 } else { STRIP };
        self.draw_stage(c, Rect::new(0.0, 0.0, w - SIDE, h - strip));
        if strip > 0.0 {
            self.draw_strip(c, Rect::new(0.0, h - strip, w - SIDE, strip));
        }
        c.fill(Rect::new(w - SIDE, 0.0, SIDE, h), 0.0, theme::card());
        c.fill(Rect::new(w - SIDE, 0.0, 1.0, h), 0.0, theme::line());
        self.draw_side(c, Rect::new(w - SIDE + 22.0, 0.0, SIDE - 44.0, h));
        moving
    }

    fn draw_stage(&mut self, c: &mut Canvas, stage: Rect) {
        let space = Rect::new(stage.x + 34.0, stage.y + 34.0, stage.w - 68.0, stage.h - 96.0);
        self.bed = Rect::default();
        match (self.shown, self.can.glass.as_ref().map(|bed| bed.size)) {
            (Some(place), _) => self.draw_page(c, place, space, stage.bottom() - 31.0),
            (None, Some(size)) if self.choices.source == Source::Glass => self.draw_glass(c, size, space, stage.bottom() - 31.0),
            _ => {
                let words = match () {
                    _ if self.state == State::Asking => "One moment",
                    _ if self.scanner.is_none() => "No scanner on this PC",
                    _ if self.can.feeder.is_some() => "Put the pages into the feeder",
                    _ => "",
                };
                let (x, y) = space.centre();
                self.text.draw(c, words, Style::ui(15.0, 500), (x, y), Align::Centre, theme::muted());
                if self.scanner.is_none() && self.is_idle() {
                    self.pill(c, (x, y + 40.0), HELP, Hot::AddOne);
                }
            }
        }
    }

    fn pill(&mut self, c: &mut Canvas, (x, y): (f32, f32), words: &str, hot: Hot) {
        let style = Style::ui(13.0, 600);
        let area = Rect::around(x, y, self.text.width(words, style) + 34.0, 34.0);
        c.fill(area, 17.0, theme::card().towards(theme::accent(), self.glow(hot) * 0.12));
        c.stroke(area, 17.0, 1.0, theme::line());
        self.text.draw(c, words, style, (x, y - 0.5), Align::Centre, theme::ink());
        self.hot.push((area, hot));
    }

    fn draw_glass(&mut self, c: &mut Canvas, size: (f32, f32), space: Rect, low: f32) {
        let by = (space.w / size.0).min(space.h / size.1);
        let (cx, cy) = space.centre();
        let bed = Rect::around(cx, cy, size.0 * by, size.1 * by);
        // On whole pixels, so that the picture is as sharp as it can be.
        let bed = Rect::new((bed.x * c.scale).round() / c.scale, (bed.y * c.scale).round() / c.scale, bed.w, bed.h);
        self.bed = bed;
        let room = ((bed.w * c.scale).round() as i32, (bed.h * c.scale).round() as i32);
        c.shadow(Rect { y: bed.y + 5.0, ..bed }, 3.0, 18.0, theme::shadow(60));
        c.fill(bed, 3.0, theme::pick(rgb(0xFAFBFC), rgb(0x2E2E31)));
        if let Some(file) = self.look.clone().filter(|_| self.wanted_glass != Some(room)) {
            self.wanted_glass = Some(room);
            if let Some(helpers) = &self.helpers {
                helpers.see(Spot::Glass, &file, 0, room);
            }
        }
        match &self.glass {
            Some((seen, of)) if *of == room => c.pixels_over(&seen.px, seen.w, (bed.x * c.scale) as i32, (bed.y * c.scale) as i32, self.comes.x.clamp(0.0, 1.0)),
            Some((seen, _)) => c.pixels_over(&seen.px, seen.w, (bed.x * c.scale) as i32, (bed.y * c.scale) as i32, 0.0),
            None if !matches!(self.state, State::Looking(_)) => {
                self.text.draw(c, "Lay the page face down on the glass", Style::ui(14.0, 500), (bed.centre().0, bed.centre().1 - 11.0), Align::Centre, theme::muted());
                self.text.draw(c, "Look shows where it lies. Drag to mark a part of it.", Style::ui(12.0, 400), (bed.centre().0, bed.centre().1 + 11.0), Align::Centre, theme::faint());
            }
            None => {}
        }
        if let Some(part) = self.part() {
            let shade = rgba(0x000000, if self.glass.is_some() { 90 } else { 24 });
            for (x, y, right, bottom) in [(bed.x, bed.y, bed.right(), part.y), (bed.x, part.bottom(), bed.right(), bed.bottom()), (bed.x, part.y, part.x, part.bottom()), (part.right(), part.y, bed.right(), part.bottom())] {
                if right - x > 0.2 && bottom - y > 0.2 {
                    c.fill(Rect::new(x, y, right - x, bottom - y), 0.0, shade);
                }
            }
            c.stroke(part, 0.0, 1.5, theme::accent());
            for (x, y) in frame::corners(part) {
                let knob = Rect::around(x, y, 10.0, 10.0);
                c.fill(knob, 5.0, theme::WHITE);
                c.stroke(knob, 5.0, 1.5, theme::accent());
            }
        }
        if let State::Looking(part) = self.state {
            let y = bed.y + bed.h * part;
            c.fill(Rect::new(bed.x, y - 1.0, bed.w, 2.0), 0.0, theme::accent());
        }
        if self.is_ready() {
            self.pill(c, (cx, low), if self.look.is_some() { "Look again" } else { "Look" }, Hot::Look);
        }
    }

    fn draw_page(&mut self, c: &mut Canvas, place: usize, space: Rect, low: f32) {
        let room = ((space.w * c.scale) as i32, (space.h * c.scale) as i32);
        let page = &self.leaves[place].page;
        let wanted = (number_of(page), page.turns, room);
        if self.wanted != Some(wanted) {
            self.wanted = Some(wanted);
            if let Some(helpers) = &self.helpers {
                helpers.see(Spot::Page(wanted.0), &page.file, page.turns, room);
            }
        }
        let (cx, cy) = space.centre();
        if let Some((seen, of)) = self.seen.as_ref().filter(|(_, of)| (of.0, of.1) == (wanted.0, wanted.1)) {
            let shown = if of.2 == room { self.comes.x.clamp(0.0, 1.0) } else { 1.0 };
            let (x, y) = ((cx * c.scale - seen.w as f32 / 2.0).round(), (cy * c.scale - seen.h as f32 / 2.0).round());
            let area = Rect::new(x / c.scale, y / c.scale, seen.w as f32 / c.scale, seen.h as f32 / c.scale);
            c.shadow(Rect { y: area.y + 5.0, ..area }, 2.0, 18.0, theme::shadow(60).fade(shown));
            c.pixels_over(&seen.px, seen.w, x as i32, y as i32, shown);
        }
        let last = self.leaves.len() - 1;
        let tools = [("\u{E7AD}", Hot::TurnLeft, true), ("\u{E7AD}", Hot::TurnRight, true), ("", Hot::Close, false), ("\u{E76B}", Hot::Earlier, place > 0), ("\u{E76C}", Hot::Later, place < last), ("\u{E74D}", Hot::Away, self.is_idle())];
        let mut x = cx - 145.0;
        for (glyph, hot, can) in tools {
            if glyph.is_empty() {
                self.text.draw(c, &format!("Page {} of {}", place + 1, last + 1), PLAIN, (x + 47.0, low - 0.5), Align::Centre, theme::muted());
                x += 110.0;
                continue;
            }
            let area = Rect::around(x, low, 32.0, 32.0);
            c.fill(area, 9.0, theme::hover().fade(if can { self.glow(hot) } else { 0.0 }));
            let ink = if can { theme::ink() } else { theme::faint() };
            match hot {
                Hot::TurnLeft | Hot::TurnRight => frame::draw_turn(c, area, hot == Hot::TurnRight, ink),
                _ => _ = self.text.draw(c, glyph, Style::icon(13.0), area.centre(), Align::Centre, ink),
            }
            if can {
                self.hot.push((area, hot));
            }
            x += 36.0;
        }
    }

    fn draw_strip(&mut self, c: &mut Canvas, strip: Rect) {
        c.fill(strip, 0.0, theme::card());
        c.fill(Rect { h: 1.0, ..strip }, 0.0, theme::line());
        let glass = self.can.glass.is_some() && self.choices.source == Source::Glass;
        let lead = if glass { SMALL_STEP + 8.0 } else { 0.0 };
        let fits = ((strip.w - 32.0 - lead) / SMALL_STEP).floor().max(1.0);
        let most = (self.leaves.len() as f32 - fits).max(0.0);
        // The one that is shown stays about in the middle.
        let shift = (self.slide.x - fits / 2.0 + 0.5).clamp(0.0, most) * SMALL_STEP;
        let y = strip.y + 12.0;
        if glass {
            let area = Rect::new(strip.x + 16.0, y, SMALL.0, SMALL.1);
            c.fill(area, 6.0, theme::hover().towards(theme::press(), self.glow(Hot::Glass)));
            if self.shown.is_none() {
                c.stroke(area.inset(-3.0), 8.0, 2.0, theme::accent());
            }
            self.text.draw(c, "Glass", Style::ui(11.5, 600), area.centre(), Align::Centre, theme::ink());
            self.hot.push((area, Hot::Glass));
        }
        let window = Rect::new(strip.x + 10.0 + lead, strip.y, strip.w - 20.0 - lead, strip.h);
        let mut found = Vec::new();
        c.clipped(window, |c| {
            for (place, leaf) in self.leaves.iter().enumerate() {
                let area = Rect::new(strip.x + 16.0 + lead + place as f32 * SMALL_STEP - shift, y, SMALL.0, SMALL.1);
                if area.right() < window.x || area.x > window.right() {
                    continue;
                }
                let hot = Hot::Page(place);
                let picture = leaf.small.as_ref().map_or(area, |small| Rect::around(area.centre().0, area.centre().1, small.w as f32 / c.scale, small.h as f32 / c.scale));
                c.shadow(Rect { y: picture.y + 1.0, ..picture }, 2.0, 4.0, theme::shadow(50));
                c.fill(picture, 1.0, theme::WHITE);
                if let Some(small) = &leaf.small {
                    c.pixels_over(&small.px, small.w, (picture.x * c.scale).round() as i32, (picture.y * c.scale).round() as i32, 1.0);
                }
                let glow = self.glow.get(&hot).map_or(0.0, |glow| glow.x);
                match self.shown == Some(place) {
                    true => c.stroke(picture.inset(-3.0), 4.0, 2.0, theme::accent()),
                    false => c.stroke(picture.inset(-3.0), 4.0, 2.0, theme::accent().fade(glow * 0.35)),
                }
                self.text.draw(c, &(place + 1).to_string(), Style::ui(10.5, 500), (area.centre().0, area.bottom() + 11.0), Align::Centre, theme::muted());
                found.push((area, hot));
            }
        });
        self.hot.extend(found);
    }

    fn draw_side(&mut self, c: &mut Canvas, side: Rect) {
        self.text.draw(c, "Scan", Style::ui(20.0, 600), (side.x, 38.0), Align::Left, theme::ink());
        let close = Rect::around(side.right() - 6.0, 26.0, 32.0, 32.0);
        c.fill(close, 9.0, theme::hover().fade(self.glow(Hot::Close)));
        self.text.draw(c, "\u{E8BB}", Style::icon(10.5), close.centre(), Align::Centre, theme::ink());
        self.hot.push((close, Hot::Close));

        let bed = self.can.bed(self.choices.source).cloned();
        let name = self.scanner.as_ref().map_or_else(|| if self.scanners.is_none() { "One moment" } else { "None" }.to_string(), |scanner| scanner.name.clone());
        let colour = COLOURS.iter().find(|(colour, _)| *colour == self.choices.colour).map_or("", |(_, name)| *name);
        let rows = [
            (Hot::Scanner, "Scanner", true),
            (Hot::FromFeeder, "From", self.can.glass.is_some() && self.can.feeder.is_some()),
            (Hot::BothSides, "Both sides", bed.as_ref().is_some_and(|bed| bed.both_sides)),
            (Hot::Colour, "Colours", bed.is_some()),
            (Hot::Dots, "Sharpness", bed.is_some()),
            (Hot::Size, "Size", bed.is_some()),
            (Hot::Kind, "Save as", true),
        ];
        let mut y = 70.0;
        for (hot, label, _) in rows.into_iter().filter(|(.., is_there)| *is_there) {
            let row = Rect::new(side.x, y, side.w, ROW);
            self.text.draw(c, label, PLAIN, (row.x, row.centre().1 - 0.5), Align::Left, theme::ink());
            match hot {
                Hot::Scanner => self.draw_pick(c, row, hot, &name),
                Hot::Colour => self.draw_pick(c, row, hot, colour),
                Hot::Dots => self.draw_pick(c, row, hot, &describe(self.choices.dots)),
                Hot::Size => self.draw_pick(c, row, hot, self.size_name()),
                Hot::Kind => self.draw_pick(c, row, hot, self.kind.name()),
                Hot::BothSides => self.draw_switch(c, row, hot),
                _ => self.draw_source(c, row),
            }
            y += ROW;
            c.fill(Rect::new(side.x, y, side.w, 1.0), 0.0, theme::line());
        }
        self.draw_end(c, side);
    }

    fn draw_pick(&mut self, c: &mut Canvas, row: Rect, hot: Hot, value: &str) {
        let (right, y) = (row.right(), row.centre().1);
        let can = self.is_idle();
        if can {
            self.hot.push((row, hot));
        }
        let ink = theme::ink().towards(theme::accent(), self.glow(hot));
        self.text.draw(c, "\u{E70D}", Style::icon(10.0), (right - 6.0, y + 0.5), Align::Centre, theme::muted());
        let value = self.text.fit(value, PLAIN, row.w - 98.0);
        self.text.draw(c, &value, PLAIN, (right - 20.0, y - 0.5), Align::Right, if can { ink } else { theme::muted() });
    }

    fn draw_switch(&mut self, c: &mut Canvas, row: Rect, hot: Hot) {
        let (knob, speed) = self.knobs.get(&hot).map_or((0.0, 0.0), |knob| (knob.x, knob.v.abs() * 0.3));
        let track = Rect::new(row.right() - 38.0, row.centre().1 - 11.0, 38.0, 22.0);
        c.fill(track, 11.0, theme::shade(34));
        c.fill(track, 11.0, theme::accent().fade(knob.clamp(0.0, 1.0)));
        let wide = 18.0 + (if self.held == Some(hot) { 4.0 } else { 0.0 } + speed).min(5.0);
        let place = track.x + 2.0 + (34.0 - wide) * knob.clamp(-0.03, 1.03);
        c.fill(Rect::new(place, track.y + 2.0, wide, 18.0), 9.0, theme::WHITE);
        if self.is_idle() {
            self.hot.push((row, hot));
        }
    }

    fn draw_source(&mut self, c: &mut Canvas, row: Rect) {
        let wide = 72.0;
        let frame = Rect::new(row.right() - wide * 2.0 - 4.0, row.centre().1 - 15.0, wide * 2.0 + 4.0, 30.0);
        let knob = self.knobs.get(&Hot::FromFeeder).map_or(0.0, |knob| knob.x);
        c.fill(frame, 10.0, theme::hover());
        let mark = Rect::new(frame.x + 2.0 + knob * wide, frame.y + 2.0, wide, 26.0);
        c.fill(mark, 8.0, theme::raised());
        c.stroke(mark, 8.0, 1.0, theme::line());
        for (i, (hot, name, source)) in [(Hot::FromGlass, "Glass", Source::Glass), (Hot::FromFeeder, "Feeder", Source::Feeder)].into_iter().enumerate() {
            let area = Rect::new(frame.x + 2.0 + i as f32 * wide, frame.y, wide, 30.0);
            let ink = if self.choices.source == source { theme::ink() } else { theme::muted().towards(theme::ink(), self.glow(hot)) };
            self.text.draw(c, name, PLAIN, (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink);
            if self.is_idle() {
                self.hot.push((area, hot));
            }
        }
    }

    fn draw_end(&mut self, c: &mut Canvas, side: Rect) {
        let y = side.bottom() - 58.0;
        if let State::Looking(part) | State::Scanning(_, part) = self.state {
            let stop = Rect::new(side.right() - 92.0, y, 92.0, 38.0);
            let words = match self.state {
                _ if self.is_stopping => "Stopping\u{2026}".into(),
                State::Scanning(page, _) if page > 0 || self.choices.source == Source::Feeder => format!("Page {}", page + 1),
                State::Scanning(..) => "Scanning".into(),
                _ => "Looking".into(),
            };
            self.text.draw(c, &words, Style::ui(12.0, 500), (side.x, y + 8.0), Align::Left, theme::muted());
            let track = Rect::new(side.x, y + 24.0, side.w - 108.0, 6.0);
            c.fill(track, 3.0, theme::shade(26));
            c.fill(Rect { w: (track.w * part).max(6.0), ..track }, 3.0, theme::accent());
            self.button(c, stop, "Stop", Hot::Stop, false, !self.is_stopping);
            return;
        }
        if !self.problem.is_empty() {
            let lines = self.text.in_lines(&self.problem.clone(), Style::ui(12.0, 500), side.w, 3);
            for (i, line) in lines.iter().rev().enumerate() {
                self.text.draw(c, line, Style::ui(12.0, 500), (side.x, y - 20.0 - i as f32 * 17.0), Align::Left, theme::danger());
            }
        } else if let Some(file) = &self.saved {
            let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let area = Rect::new(side.x, y - 34.0, side.w, 26.0);
            let ink = theme::muted().towards(theme::accent(), self.glow(Hot::ShowSaved));
            let wide = self.text.draw(c, "Saved", Style::ui(12.0, 600), (area.x, area.centre().1), Align::Left, theme::ink());
            let name = self.text.fit(&name, Style::ui(12.0, 400), area.w - wide - 8.0);
            self.text.draw(c, &name, Style::ui(12.0, 400), (area.x + wide + 8.0, area.centre().1), Align::Left, ink);
            self.hot.push((area, Hot::ShowSaved));
        }
        if self.leaves.is_empty() {
            return self.button(c, Rect::new(side.x, y, side.w, 38.0), "Scan", Hot::Scan, true, self.is_ready());
        }
        let half = (side.w - 10.0) / 2.0;
        self.button(c, Rect::new(side.x, y, half, 38.0), "Scan more", Hot::Scan, false, self.is_ready());
        let is_saving = self.state == State::Saving;
        self.button(c, Rect::new(side.x + half + 10.0, y, half, 38.0), if is_saving { "Saving" } else { "Save" }, Hot::Save, true, self.is_idle());
    }

    fn button(&mut self, c: &mut Canvas, area: Rect, words: &str, hot: Hot, is_main: bool, can: bool) {
        let glow = if can { self.glow(hot) } else { 0.0 };
        let (fill, ink) = match () {
            _ if is_main && can => (theme::accent().towards(theme::WHITE, glow * 0.12), theme::WHITE),
            _ => (theme::hover().towards(theme::press(), glow), if can { theme::ink() } else { theme::faint() }),
        };
        c.fill(area, 11.0, fill);
        self.text.draw(c, words, Style::ui(13.0, 600), (area.centre().0, area.centre().1 - 0.5), Align::Centre, ink);
        if can {
            self.hot.push((area, hot));
        }
    }
}

/// `--shot KIND W H SCALE OUT.bmp`: the window with a made-up scanner. KIND is none, new, look, pages or busy.
pub fn picture(kind: &str, w: i32, h: i32, scale: f32) -> Canvas {
    use crate::scanner::Bed;
    let mut view = Desk::new();
    let mut canvas = Canvas::with_margin(w, h, 0, scale);
    view.state = State::Ready;
    if kind == "none" {
        view.scanners = Some(Vec::new());
        view.draw(&mut canvas, 1.0);
        return canvas;
    }
    let bed = Bed { size: (8.5, 11.7), dots: vec![150, 300, 600], colours: vec![Colour::Colour, Colour::Grey, Colour::Black], both_sides: false };
    view.can = Abilities { glass: Some(bed.clone()), feeder: Some(Bed { both_sides: true, size: (8.5, 14.0), ..bed }) };
    view.scanner = Some(Known { id: "1".into(), name: "Office scanner".into() });
    let letter = |w: i32, h: i32| {
        let mut page = Canvas::exact(w, h);
        page.clear(theme::WHITE);
        for row in 0..18 {
            let long = [0.7, 0.62, 0.74, 0.4][row % 4];
            page.fill(Rect::new(w as f32 * 0.12, h as f32 * (0.1 + row as f32 * 0.042), w as f32 * long, h as f32 * 0.012), 1.0, rgba(0x202124, 170));
        }
        Seen { w, h, px: page.pixels().to_vec() }
    };
    let page = |number: usize| Page { file: format!("{number}.png").into(), dots: 300.0, turns: 0 };
    if kind == "look" {
        view.choices.area = Some([1.0, 0.8, 6.0, 8.4]);
        view.draw(&mut canvas, 1.0);
        let room = ((view.bed.w * scale).round() as i32, (view.bed.h * scale).round() as i32);
        (view.glass, view.look) = (Some((letter(room.0, room.1), room)), Some(PathBuf::new()));
    }
    if matches!(kind, "pages" | "busy") {
        let small = letter((51.0 * scale) as i32, (72.0 * scale) as i32);
        view.leaves = (0..5).map(|i| Leaf { page: page(i), small: Some(small.clone()), is_saved: false }).collect();
        view.show(Some(1));
        view.draw(&mut canvas, 1.0);
        let wanted = view.wanted.unwrap_or_default();
        view.seen = Some((letter((wanted.2 .1 as f32 / 1.414) as i32, wanted.2 .1), wanted));
        view.saved = Some("Scan 2026-12-31 0712.pdf".into());
    }
    if kind == "busy" {
        view.choices.source = Source::Feeder;
        view.state = State::Scanning(5, 0.6);
    }
    view.draw(&mut canvas, 1.0);
    canvas
}
