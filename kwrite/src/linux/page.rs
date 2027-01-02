//! The paper in the window, as Windows' editor is elsewhere: it shows a document, and has it written on.

use super::ink::Ink;
use super::lay::{self, Whole};
use super::text::{indent, list, Paper, Spot};
use crate::model::{Document, Gap, Look, Mark, Sheet, Side};
use crate::rtf;
use crate::page::{Change, Now, Set, CHANGED, KEY, LINK, MENU, OVER_LINK, SELECTED};
use kit::window::{key_down, Pointer};
use kit::{Button, Canvas, Event, Win};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use windows::core::Result;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::{WM_COPY, WM_CUT, WM_PASTE};

/// How rich text is called among programs.
pub const RICH: [&str; 3] = ["text/rtf", "application/rtf", "text/richtext"];
const PLAIN: &str = "text/plain;charset=utf-8";
/// A pixel at 100 %.
const TWIPS: f32 = 15.0;
/// How far down the next screen of text is.
const SCREEN: f32 = 0.9;
/// Keys that mean something to the window: with Ctrl, and alone.
const WITH_CTRL: [VIRTUAL_KEY; 18] = [VK_S, VK_O, VK_N, VK_P, VK_F, VK_H, VK_W, VK_B, VK_I, VK_U, VK_K, VK_V, VK_0, VK_NUMPAD0, VK_OEM_PLUS, VK_OEM_MINUS, VK_ADD, VK_SUBTRACT];
const ALONE: [VIRTUAL_KEY; 2] = [VK_F3, VK_ESCAPE];
/// Those that move the paper where nothing is written.
const MOVES: [VIRTUAL_KEY; 8] = [VK_UP, VK_DOWN, VK_PRIOR, VK_NEXT, VK_HOME, VK_END, VK_SPACE, VK_BACK];

/// What one press of the mouse chooses by.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Letters,
    Words,
    Lines,
}

struct Press {
    by: By,
    /// What was chosen with the press itself, and stays so.
    first: (Spot, Spot),
    at: (f32, f32),
}

struct Shown {
    win: Win,
    paper: Paper,
    sheet: Sheet,
    whole: Option<Whole>,
    ink: Ink,
    is_read: bool,
    has_keys: bool,
    is_active: bool,
    /// Real pixels for each pixel at 100 %.
    zoom: f32,
    /// The paper in the window and the text on it, in real pixels.
    lies: [i32; 4],
    text: [i32; 4],
    scroll: i32,
    press: Option<Press>,
    /// When and where the mouse was pressed twice: once more chooses the line.
    twice: Option<(Instant, (f32, f32))>,
    over: Option<Pointer>,
}

thread_local!(static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) });

/// The one page of this program.
#[derive(Clone, Copy)]
pub struct Page(());

fn with<T>(job: impl FnOnce(&mut Shown) -> T) -> T {
    SHOWN.with_borrow_mut(|shown| job(shown.as_mut().expect("a page is only handed out once it is there")))
}

impl Page {
    pub fn new(owner: HWND) -> Result<Self> {
        SHOWN.set(Some(Shown {
            win: Win { hwnd: owner },
            paper: Paper::new(&Document::default()),
            sheet: Sheet::default(),
            whole: None,
            ink: Ink::default(),
            is_read: false,
            has_keys: false,
            is_active: true,
            zoom: 1.0,
            lies: [0; 4],
            text: [0; 4],
            scroll: 0,
            press: None,
            twice: None,
            over: None,
        }));
        Ok(Self(()))
    }

    /// Whether it is only for reading.
    pub fn is_for_reading(self, on: bool) {
        with(|shown| shown.is_read = on);
    }

    pub fn show(self) {}

    pub fn focus(self) {
        with(|shown| shown.has_keys = true);
    }

    /// The keys go to the window again.
    pub fn leave(self, _: Win) {
        with(|shown| shown.has_keys = false);
    }

    /// Puts the paper into the window around, and the text on the paper, each as x, y, width and height in real pixels.
    pub fn place(self, paper: [i32; 4], text: [i32; 4]) {
        with(|shown| (shown.lies, shown.text) = (paper, text));
    }

    pub fn zoom(self, by: f32) {
        with(|shown| shown.zoom = by);
    }

    pub fn own_scale(self) -> f32 {
        1.0
    }

    /// Breaks the lines where they break on paper, whatever the zoom.
    pub fn wrap(self, sheet: &Sheet) {
        with(|shown| (shown.sheet, shown.whole) = (*sheet, None));
    }

    /// How high all of it is, in real pixels.
    pub fn tall(self) -> i32 {
        with(|shown| (shown.whole().high * shown.per_twip()).ceil() as i32)
    }

    // What is in it.

    pub fn load(self, document: &Document) {
        with(|shown| {
            (shown.paper, shown.whole, shown.scroll, shown.press) = (Paper::new(document), None, 0, None);
            shown.ink.forget();
        });
    }

    pub fn load_rtf(self, bytes: &[u8]) {
        self.load(&rtf::read(bytes));
    }

    /// Everything as rich text that also says how large the paper is.
    pub fn rich(self, sheet: &Sheet) -> Vec<u8> {
        rtf::write(&self.document(*sheet))
    }

    pub fn document(self, sheet: Sheet) -> Document {
        with(|shown| shown.paper.document(sheet))
    }

    /// How many letters there are.
    pub fn length(self) -> i32 {
        with(|shown| shown.paper.length() as i32)
    }

    pub fn text(self) -> String {
        with(|shown| shown.paper.text_between(Spot::default(), shown.paper.end()))
    }

    pub fn is_changed(self) -> bool {
        with(|shown| shown.paper.is_changed)
    }

    pub fn saved(self) {
        with(|shown| shown.paper.is_changed = false);
    }

    /// Puts something where the caret is, in place of what is chosen.
    pub fn insert(self, document: &Document) {
        with(|shown| shown.edit(|paper| paper.insert(document)));
    }

    pub fn write(self, text: &str) {
        with(|shown| shown.edit(|paper| paper.write(&text.replace("\r\n", "\n").replace('\r', "\n"), false)));
    }

    /// Goes into the first cell of a table that was just put in.
    pub fn enter_table(self, _: i32) {
        with(|shown| {
            if let Some(cell) = shown.paper.first_cell() {
                shown.paper.go(cell, false);
                shown.moved();
            }
        });
    }

    // What is chosen.

    pub fn selection(self) -> (i32, i32) {
        with(|shown| {
            let (from, to) = shown.paper.chosen();
            (shown.paper.number_of(from), shown.paper.number_of(to))
        })
    }

    /// To the end with -1.
    pub fn select(self, from: i32, to: i32) {
        with(|shown| {
            let to = if to < 0 { shown.paper.end() } else { shown.paper.spot_of(to) };
            let from = shown.paper.spot_of(from);
            shown.paper.choose(from, to);
            shown.moved();
        });
    }

    pub fn chosen(self) -> String {
        with(|shown| shown.chosen())
    }

    /// Goes to the next place with this text, or the one before, and begins anew at the end.
    pub fn find(self, text: &str, is_back: bool, is_exact: bool) -> bool {
        with(|shown| {
            let places = shown.paper.places_of(text, is_exact);
            let (from, to) = shown.paper.chosen();
            let next = if is_back { places.iter().rev().find(|place| place.1 <= from).or(places.last()) } else { places.iter().find(|place| place.0 >= to).or(places.first()) };
            let Some((from, to)) = next.copied() else { return false };
            shown.paper.choose(from, to);
            shown.moved();
            true
        })
    }

    /// Replaces every place with this text. Returns how many there were.
    pub fn replace_all(self, text: &str, with_this: &str, is_exact: bool) -> usize {
        with(|shown| {
            let mut count = 0;
            shown.edit(|paper| count = paper.replace_all(text, with_this, is_exact));
            count
        })
    }

    pub fn undo(self, is_again: bool) {
        with(|shown| shown.edit(|paper| paper.undo(is_again)));
    }

    pub fn can_undo(self) -> (bool, bool) {
        with(|shown| shown.paper.can_undo())
    }

    /// Copies, cuts out or pastes.
    pub fn send(self, message: u32) {
        match message {
            WM_COPY | WM_CUT => {
                let Some(what) = with(|shown| shown.paper.has_chosen().then(|| (rtf::write(&shown.paper.chosen_part()), shown.chosen()))) else { return };
                let (rich, plain) = what;
                kit::window::copy_as([&RICH[..2], &[PLAIN, "UTF8_STRING", "text/plain"]].concat().into_iter().map(|kind| (kind, if RICH.contains(&kind) { rich.clone() } else { plain.clone().into_bytes() })).collect());
                if message == WM_CUT {
                    with(|shown| shown.edit(|paper| _ = paper.erase_chosen()));
                }
            }
            WM_PASTE => match kit::window::paste_first(&RICH) {
                Some(rich) => self.insert(&rtf::read(&rich)),
                None => self.write(&kit::window::paste().unwrap_or_default()),
            },
            _ => {}
        }
    }

    /// Where a link leads whose words stand between these two.
    pub fn link(self, from: i32, to: i32) -> Option<String> {
        with(|shown| {
            let spot = shown.paper.spot_of(from);
            let link = shown.paper.all[spot.para].run_from(spot.at).and_then(|(_, run)| run.look.link.clone());
            link.or_else(|| Some(shown.paper.text_between(spot, shown.paper.spot_of(to)).trim().to_string())).filter(|link| !link.is_empty())
        })
    }

    /// How far down a letter is, in real pixels.
    pub fn height_of(self, letter: i32) -> i32 {
        with(|shown| {
            let spot = shown.paper.spot_of(letter);
            let top = shown.whole().caret(spot, false).1;
            (top * shown.per_twip()) as i32
        })
    }

    /// Where the caret is on the screen.
    pub fn caret(self) -> POINT {
        with(|shown| {
            let (spot, leans) = (shown.paper.caret, shown.paper.leans_back);
            let (x, y, high) = shown.whole().caret(spot, leans);
            let (left, top) = shown.corner();
            let (scale, by) = (shown.win.scale(), shown.per_twip());
            shown.win.screen((left + x * by) / scale, (top + (y + high) * by) / scale)
        })
    }

    /// Chooses the word at a place on the screen, unless that is in what is chosen already. Returns the word.
    pub fn point_at(self, x: i32, y: i32) -> Option<String> {
        with(|shown| {
            let (x, y) = shown.win.inside(POINT { x, y });
            let (spot, _) = shown.spot_at(x, y);
            let (from, to) = shown.paper.chosen();
            if from == to || spot < from || spot > to {
                shown.paper.go(spot, false);
                shown.moved();
            }
            let (from, to) = shown.paper.word_at(spot);
            let word = shown.paper.text_between(from, to);
            if !word.chars().any(char::is_alphabetic) {
                return None;
            }
            if !shown.paper.has_chosen() {
                shown.paper.choose(from, to);
                shown.moved();
            }
            Some(word)
        })
    }

    // How it looks.

    pub fn now(self) -> Now {
        with(|shown| {
            let (looks, forms) = (shown.paper.looks(), shown.paper.forms());
            let (look, form) = (&looks[0], &forms[0].form);
            fn same<T: PartialEq>(all: &[Rc<Look>], of: impl Fn(&Look) -> T) -> Option<T> {
                let first = of(&all[0]);
                all.iter().all(|look| of(look) == first).then_some(first)
            }
            let is_on = |of: fn(&Look) -> bool| same(&looks, of) == Some(true);
            let is_form = |is: &dyn Fn(&Mark) -> bool| forms.iter().all(|para| is(&para.form.mark));
            let gap = |gap: Option<Gap>| match gap {
                None => Some(1.0),
                Some(Gap::Times(part)) => Some(part as f32 / 240.0),
                _ => None,
            };
            Now {
                font: same(&looks, |look| look.font.clone()),
                size: same(&looks, |look| look.size).map(|half| half as f32 / 2.0),
                bold: is_on(|look| look.bold),
                italic: is_on(|look| look.italic),
                under: is_on(|look| look.under),
                through: is_on(|look| look.through),
                ink: same(&looks, |look| look.ink).and(look.ink),
                back: same(&looks, |look| look.back).and(look.back),
                side: forms.iter().all(|para| para.form.side == form.side).then_some(form.side),
                is_dotted: is_form(&|mark| *mark == Mark::Dot),
                is_numbered: is_form(&|mark| matches!(mark, Mark::Number(..))),
                gap: forms.iter().all(|para| para.form.gap == form.gap).then(|| gap(form.gap)).flatten(),
            }
        })
    }

    pub fn change(self, change: Change) {
        let change = |look: &mut Look| match change {
            Change::Font(name) => look.font = name.into(),
            Change::Size(points) => look.size = (points.clamp(1.0, 1638.0) * 2.0).round() as i32,
            Change::Bold(on) => look.bold = on,
            Change::Italic(on) => look.italic = on,
            Change::Under(on) => look.under = on,
            Change::Through(on) => look.through = on,
            Change::Ink(ink) => look.ink = ink,
            Change::Back(back) => look.back = back,
        };
        with(|shown| {
            let had_chosen = shown.paper.has_chosen();
            shown.paper.change(change);
            shown.whole = None;
            if had_chosen {
                shown.changed();
            }
        });
    }

    pub fn set(self, set: Set) {
        with(|shown| {
            shown.edit(|paper| match set {
                Set::Side(side) => paper.set(|form, _| form.side = side),
                Set::Dots(on) => paper.set(|form, _| list(form, if on { Mark::Dot } else { Mark::None })),
                Set::Numbers(on) => paper.set(|form, i| list(form, if on { Mark::Number(crate::model::Count::Digits, i as i32 + 1, '.') } else { Mark::None })),
                Set::Indent(is_more) => paper.set(|form, _| indent(form, is_more)),
                Set::Gap(by) => paper.set(|form, _| form.gap = Some(Gap::Times((by * 240.0).round() as i32))),
            });
        });
    }

    // Where it is.

    pub fn scrolled(self) -> i32 {
        with(|shown| shown.scroll)
    }

    pub fn scroll(self, y: i32) {
        with(|shown| shown.scroll = y.max(0));
    }

    // On paper.

    /// The letters with which its pages begin.
    pub fn pages(self, sheet: &Sheet) -> Vec<i32> {
        with(|shown| {
            shown.sheet = *sheet;
            shown.whole();
            let Some(whole) = &shown.whole else { return vec![0] };
            lay::pages(&shown.paper, whole, sheet).iter().map(|page| shown.paper.number_of(page.from)).collect()
        })
    }

    /// Every page with all that stands on it. Pictures are written into the folder.
    pub fn sheets(self, sheet: &Sheet, folder: &std::path::Path) -> std::io::Result<Vec<kit::sheets::Sheet>> {
        with(|shown| {
            shown.sheet = *sheet;
            shown.whole();
            match &shown.whole {
                Some(whole) => super::print::sheets(&shown.paper, whole, sheet, folder),
                None => Ok(Vec::new()),
            }
        })
    }

    // In the window.

    /// Draws what is seen of it onto the paper.
    pub fn draw(self, c: &mut Canvas) {
        with(|shown| shown.draw(c));
    }

    /// What the mouse looks like, if it is over the paper.
    pub fn pointer(self) -> Option<Pointer> {
        with(|shown| shown.over)
    }

    /// Hears what happens in the window first. Returns what is left for the window to hear.
    pub fn hear(self, win: Win, event: Event) -> Option<Event> {
        let clip = |message: u32| {
            self.send(message);
            None
        };
        if let Event::Key(key) = event {
            let (shift, ctrl) = (key_down(VK_SHIFT), key_down(VK_CONTROL) && !key_down(VK_MENU));
            let (may, writes) = with(|shown| (shown.has_keys, !shown.is_read));
            match VIRTUAL_KEY(key) {
                _ if !may => return Some(event),
                VK_C if ctrl => return clip(WM_COPY),
                VK_INSERT if ctrl => return clip(WM_COPY),
                VK_X if ctrl && writes => return clip(WM_CUT),
                VK_DELETE if shift && writes => return clip(WM_CUT),
                VK_INSERT if shift && writes => return clip(WM_PASTE),
                _ => {}
            }
        }
        with(|shown| shown.hear(win, event))
    }
}

impl Shown {
    fn per_twip(&self) -> f32 {
        self.zoom / TWIPS
    }

    fn wide(&self) -> f32 {
        (self.sheet.w - self.sheet.left - self.sheet.right).max(crate::model::INCH) as f32
    }

    fn whole(&mut self) -> &Whole {
        let wide = self.wide();
        self.whole.get_or_insert_with(|| lay::whole(&self.paper, wide))
    }

    /// Where the text begins in the window, in real pixels, wherever it is scrolled to.
    fn corner(&self) -> (f32, f32) {
        let margin = (self.text[2] as f32 - self.wide() * self.per_twip()) / 2.0;
        ((self.lies[0] + self.text[0]) as f32 + margin, (self.lies[1] + self.text[1] - self.scroll) as f32)
    }

    fn spot_at(&mut self, x: f32, y: f32) -> (Spot, bool) {
        let ((left, top), by, scale) = (self.corner(), self.per_twip(), self.win.scale());
        self.whole();
        let Some(whole) = &self.whole else { return Default::default() };
        whole.spot_at(&self.paper, (x * scale - left) / by, ((y * scale - top) / by).max(0.0))
    }

    fn chosen(&self) -> String {
        let (from, to) = self.paper.chosen();
        self.paper.text_between(from, to).replace(super::text::PICTURE, "")
    }

    fn is_on_paper(&self, x: f32, y: f32) -> bool {
        let (scale, [left, top, w, h]) = (self.win.scale(), self.lies);
        let (x, y) = ((x * scale) as i32, (y * scale) as i32);
        (left..left + w).contains(&x) && (top..top + h).contains(&y)
    }

    // What changes.

    fn edit(&mut self, job: impl FnOnce(&mut Paper)) {
        job(&mut self.paper);
        self.whole = None;
        self.changed();
    }

    fn changed(&mut self) {
        self.win.post(CHANGED, 0, 0);
        self.moved();
    }

    /// The caret stands elsewhere, and has to be seen.
    fn moved(&mut self) {
        let (spot, leans, by, room) = (self.paper.caret, self.paper.leans_back, self.per_twip(), self.text[3]);
        let (_, y, high) = self.whole().caret(spot, leans);
        let (top, bottom) = ((y * by) as i32, ((y + high) * by).ceil() as i32);
        if top < self.scroll {
            self.scroll = top;
        } else if room > 0 && bottom > self.scroll + room {
            self.scroll = bottom - room;
        }
        self.win.post(SELECTED, 0, 0);
        self.win.redraw();
    }

    fn go(&mut self, to: Spot, chooses: bool) {
        self.paper.go(to, chooses);
        self.moved();
    }

    /// Up and down, and as far right as it was before.
    fn go_by(&mut self, rows: f32, chooses: bool) {
        let (spot, leans) = (self.paper.caret, self.paper.leans_back);
        let wish = self.paper.wish;
        let (x, y, high) = self.whole().caret(spot, leans);
        let wish = wish.unwrap_or(x);
        let Some(whole) = &self.whole else { return };
        let next = if rows.abs() <= 1.0 {
            whole.beside(&self.paper, spot, leans, wish, rows < 0.0)
        } else {
            let down = (y + high / 2.0 + rows).clamp(0.0, (whole.high - 1.0).max(0.0));
            Some(whole.spot_at(&self.paper, wish, down))
        };
        // Beyond the first and the last row is the end of it.
        let (to, leans) = next.unwrap_or_else(|| (if rows < 0.0 { Spot::new(spot.para, 0) } else { self.paper.end() }, false));
        self.paper.go(to, chooses);
        (self.paper.wish, self.paper.leans_back) = (Some(wish), leans);
        self.moved();
    }

    /// To the beginning or the end of the row.
    fn go_in_row(&mut self, is_end: bool, chooses: bool) {
        let (spot, leans) = (self.paper.caret, self.paper.leans_back);
        self.whole();
        let Some(whole) = &self.whole else { return };
        let laid = &whole.puts[spot.para].laid;
        let line = &laid.lines[laid.line_at(spot.at, leans)];
        let text = &self.paper.all[spot.para].text[..line.to];
        let ends_itself = text.ends_with(['\n', '\u{C}']) && line.to > line.from;
        let at = if !is_end { line.from } else if ends_itself { line.to - 1 } else { line.to };
        let goes_on = is_end && !ends_itself && at < self.paper.all[spot.para].text.len();
        self.paper.go(Spot::new(spot.para, at), chooses);
        self.paper.leans_back = goes_on;
        self.moved();
    }

    // What happens.

    fn hear(&mut self, win: Win, event: Event) -> Option<Event> {
        match event {
            Event::Active(on) => {
                self.is_active = on;
                return Some(event);
            }
            Event::Key(key) if self.has_keys => return self.key(VIRTUAL_KEY(key)),
            Event::Char(letter) if self.has_keys => {
                // With Alt Gr there is a letter as well.
                let is_order = key_down(VK_CONTROL) && !key_down(VK_MENU);
                if !letter.is_control() && !self.is_read && !is_order {
                    self.letter(letter);
                }
            }
            Event::Down(Button::Left, x, y) if self.is_on_paper(x, y) => self.press(x, y, By::Letters),
            Event::Double(x, y) if self.is_on_paper(x, y) => {
                self.twice = Some((Instant::now(), (x, y)));
                self.press(x, y, By::Words);
            }
            Event::Down(Button::Right, x, y) if self.is_on_paper(x, y) => self.has_keys = true,
            Event::Move(x, y) if self.press.is_some() => self.stretch(x, y),
            Event::Move(x, y) => {
                self.look_at(x, y);
                return Some(event);
            }
            Event::Leave => {
                self.over = None;
                return Some(event);
            }
            Event::Up(Button::Left, x, y) if self.press.is_some() => {
                let is_still = self.press.take().is_some_and(|press| (press.at.0 - x).abs() + (press.at.1 - y).abs() < 4.0);
                let is_meant = self.is_read || key_down(VK_CONTROL);
                if let Some((from, to)) = self.link_at(x, y).filter(|_| is_still && is_meant && !self.paper.has_chosen()) {
                    win.post(LINK, from as usize, to as isize);
                }
            }
            Event::Up(Button::Right, x, y) if self.is_on_paper(x, y) => {
                let at = win.screen(x, y);
                win.post(MENU, 0, (at.x & 0xFFFF | at.y << 16) as isize);
            }
            _ => return Some(event),
        }
        None
    }

    fn press(&mut self, x: f32, y: f32, by: By) {
        const TWICE: std::time::Duration = std::time::Duration::from_millis(450);
        self.has_keys = true;
        let (spot, leans) = self.spot_at(x, y);
        let is_third = by == By::Letters && self.twice.take().is_some_and(|(moment, at)| moment.elapsed() < TWICE && (at.0 - x).abs() + (at.1 - y).abs() < 6.0);
        let by = if is_third { By::Lines } else { by };
        let first = self.unit(spot, by);
        if by == By::Letters && key_down(VK_SHIFT) {
            self.press = Some(Press { by, first: (self.paper.anchor, self.paper.anchor), at: (x, y) });
            self.paper.go(spot, true);
        } else {
            self.press = Some(Press { by, first, at: (x, y) });
            self.paper.choose(first.0, first.1);
        }
        self.paper.leans_back = leans && by == By::Letters;
        self.moved();
    }

    fn unit(&self, spot: Spot, by: By) -> (Spot, Spot) {
        match by {
            By::Letters => (spot, spot),
            By::Words => self.paper.word_at(spot),
            By::Lines => (Spot::new(spot.para, 0), Spot::new(spot.para, self.paper.all[spot.para].text.len())),
        }
    }

    fn stretch(&mut self, x: f32, y: f32) {
        let (spot, leans) = self.spot_at(x, y);
        let Some(press) = &self.press else { return };
        let (by, first) = (press.by, press.first);
        let now = self.unit(spot, by);
        let (from, to) = if now.0 < first.0 { (first.1, now.0) } else { (first.0, now.1.max(first.1)) };
        if (from, to) != (self.paper.anchor, self.paper.caret) {
            self.paper.choose(from, to);
            self.paper.leans_back = leans && by == By::Letters;
            self.moved();
        }
    }

    /// The letters of the link at a place, from the first to the last.
    fn link_at(&mut self, x: f32, y: f32) -> Option<(i32, i32)> {
        let (spot, _) = self.spot_at(x, y);
        let (left, _, _) = self.whole().caret(spot, false);
        let is_left = (x * self.win.scale() - self.corner().0) / self.per_twip() < left;
        let para = &self.paper.all[spot.para];
        // The place nearest to the mouse may be behind the letter under it.
        let at = if is_left { self.paper.beside(spot, true) } else { spot };
        if at.para != spot.para {
            return None;
        }
        let (number, run) = para.run_from(at.at).map(|(start, run)| (para.runs.iter().position(|own| own.end == run.end).unwrap_or(0), (start, run)))?;
        let link = run.1.look.link.as_ref()?;
        let is_same = |run: &super::text::Run| run.look.link.as_ref() == Some(link);
        let first = number - para.runs[..number].iter().rev().take_while(|run| is_same(run)).count();
        let last = number + para.runs[number + 1..].iter().take_while(|run| is_same(run)).count();
        let start = if first == 0 { 0 } else { para.runs[first - 1].end };
        // Right of the last word is nothing.
        let end = Spot::new(spot.para, para.runs[last].end);
        let numbers = (self.paper.number_of(Spot::new(spot.para, start)), self.paper.number_of(end));
        let (right, top, high) = self.whole().caret(end, true);
        let beyond = spot == end && (x * self.win.scale() - self.corner().0) / self.per_twip() > right;
        let below = (y * self.win.scale() - self.corner().1) / self.per_twip() > top + high;
        (!beyond && !below).then_some(numbers)
    }

    fn look_at(&mut self, x: f32, y: f32) {
        self.over = None;
        if !self.is_on_paper(x, y) {
            return;
        }
        let link = self.link_at(x, y);
        if let Some((from, to)) = link.filter(|_| self.is_read) {
            self.win.post(OVER_LINK, from as usize, to as isize);
        }
        let leads = link.is_some() && (self.is_read || key_down(VK_CONTROL));
        self.over = Some(if leads { Pointer::Hand } else { Pointer::Text });
    }

    fn letter(&mut self, letter: char) {
        self.edit(|paper| {
            if letter.is_whitespace() {
                paper.notice_address();
            }
            paper.write(letter.encode_utf8(&mut [0; 4]), true);
        });
    }

    fn key(&mut self, key: VIRTUAL_KEY) -> Option<Event> {
        let (shift, ctrl, alt) = (key_down(VK_SHIFT), key_down(VK_CONTROL), key_down(VK_MENU));
        let ctrl = ctrl && !alt;
        let is_for_window = (ctrl && WITH_CTRL.contains(&key)) || ALONE.contains(&key) || self.is_read && (MOVES.contains(&key) && !shift || alt && [VK_LEFT, VK_RIGHT].contains(&key));
        if is_for_window {
            return Some(Event::User(KEY, key.0 as usize, 0));
        }
        let (here, writes) = (self.paper.caret, !self.is_read);
        let screen = self.text[3] as f32 * SCREEN / self.per_twip();
        let sides = [(VK_L, Side::Left), (VK_E, Side::Centre), (VK_R, Side::Right), (VK_J, Side::Both)];
        match key {
            VK_LEFT | VK_RIGHT => {
                let is_back = key == VK_LEFT;
                let (from, to) = self.paper.chosen();
                let next = if ctrl { self.paper.next_word(here, is_back) } else if from != to && !shift { if is_back { from } else { to } } else { self.paper.beside(here, is_back) };
                self.go(next, shift);
            }
            VK_UP => self.go_by(-1.0, shift),
            VK_DOWN => self.go_by(1.0, shift),
            VK_PRIOR => self.go_by(-screen, shift),
            VK_NEXT => self.go_by(screen, shift),
            VK_HOME if ctrl => self.go(Spot::default(), shift),
            VK_END if ctrl => self.go(self.paper.end(), shift),
            VK_HOME | VK_END => self.go_in_row(key == VK_END, shift),
            VK_A if ctrl => {
                self.paper.choose(Spot::default(), self.paper.end());
                self.win.post(SELECTED, 0, 0);
                self.win.redraw();
            }
            VK_APPS => self.win.post(MENU, 0, -1),
            VK_F10 if shift => self.win.post(MENU, 0, -1),
            VK_BACK | VK_DELETE if writes => self.edit(|paper| paper.take_away(key == VK_BACK, ctrl)),
            VK_RETURN if writes && ctrl => self.edit(|paper| paper.write("\u{C}", false)),
            VK_RETURN if writes && shift => self.edit(|paper| paper.begin_row()),
            VK_RETURN if writes => self.edit(|paper| {
                paper.notice_address();
                paper.begin_line();
            }),
            VK_TAB if writes && !ctrl => self.tab(shift),
            VK_Z if writes && ctrl => self.edit(|paper| paper.undo(shift)),
            VK_Y if writes && ctrl => self.edit(|paper| paper.undo(true)),
            _ if writes && ctrl => {
                if let Some((_, side)) = sides.into_iter().find(|(own, _)| *own == key) {
                    self.edit(|paper| paper.set(|form, _| form.side = side));
                }
            }
            _ => {}
        }
        None
    }

    /// The next cell in a table, further in at the beginning of a list, and a tab anywhere else.
    fn tab(&mut self, is_back: bool) {
        let here = self.paper.caret;
        if self.paper.all[here.para].cell.is_some() {
            if let Some(cell) = self.paper.next_cell(is_back) {
                self.go(cell, false);
            }
            return;
        }
        let is_in_list = self.paper.all[here.para].form.mark != Mark::None && here.at == 0;
        let (from, to) = self.paper.chosen();
        if is_in_list || from.para != to.para || is_back {
            return self.edit(|paper| paper.set(|form, _| indent(form, !is_back)));
        }
        self.edit(|paper| paper.write("\t", false));
    }

    fn draw(&mut self, c: &mut Canvas) {
        let (corner, by) = (self.corner(), self.per_twip());
        self.whole();
        let Some(whole) = &self.whole else { return };
        let [left, top, w, h] = self.lies;
        let (from, upper) = (self.text[1].max(0), top + self.text[1].max(0));
        let area = [left, upper, w, h - from];
        let has_caret = self.has_keys && self.is_active && !self.is_read;
        self.ink.draw(c, &self.paper, whole, area, corner, by, has_caret);
    }
}
