//! All sticky notes in one window, to look for one and to put it back on the desktop.

use crate::stick::{self, Stick, COLOURS};
use kit::motion::Scroll;
use kit::window::{key_down, Pointer};
use kit::{theme, Align, Button, Canvas, Dialog, Event, Hit, Input, Rect, Style, Text, Win};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// A note was written, moved or thrown away.
pub const NEWS: u32 = WM_APP + 2;
const HEADER: f32 = 48.0;
const EDGE: f32 = 14.0;
const GAP: f32 = 8.0;
/// How many lines of a note are shown.
const LINES: usize = 4;
const ROW: f32 = 19.0;
const PLAIN: Style = Style::ui(13.5, 450);

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Close,
    Minimise,
    New,
    Search,
    Note(usize),
    Delete(usize),
}

struct Entry {
    note: Stick,
    lines: Vec<String>,
    when: String,
}

pub struct List {
    all: Vec<Entry>,
    search: Input,
    scroll: Scroll,
    most: f32,
    over: Option<Hot>,
    held: Option<Hot>,
    hot: Vec<(Rect, Hot)>,
    text: Text,
}

impl List {
    pub fn new() -> Self {
        Self { all: Vec::new(), search: Input::default(), scroll: Scroll::default(), most: 0.0, over: None, held: None, hot: Vec::new(), text: Text::new() }
    }

    /// Reads them again, those with the words that are looked for.
    fn read(&mut self) {
        let words = self.search.text().trim().to_lowercase();
        let found = Stick::all().into_iter().map(|note| (note.text(), note)).filter(|(text, _)| words.is_empty() || text.to_lowercase().contains(&words));
        self.all = found.map(|(text, note)| {
            let mut lines: Vec<String> = text.lines().map(|line| line.trim_end().to_string()).skip_while(|line| line.is_empty()).take(LINES).collect();
            while lines.last().is_some_and(|line| line.is_empty()) {
                lines.pop();
            }
            Entry { lines, when: written(&note), note }
        }).collect();
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().rev().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, win: Win, hot: Hot) {
        match hot {
            Hot::Close => stick::leave(win),
            Hot::Minimise => win.command(SC_MINIMIZE),
            Hot::New => Stick::new(self.all.first().map_or(0, |entry| entry.note.colour)).open(),
            Hot::Search => {}
            Hot::Note(at) => {
                if let Some(entry) = self.all.get(at) {
                    entry.note.clone().open();
                }
            }
            Hot::Delete(at) => {
                let Some(note) = self.all.get(at).map(|entry| entry.note.clone()) else { return };
                if is_sure(win) {
                    stick::take_down(&note.id);
                    note.remove(true);
                }
            }
        }
    }

    fn icon(&mut self, c: &mut Canvas, (x, y): (f32, f32), glyph: &str, size: f32, hot: Hot) {
        let area = Rect::around(x, y, 30.0, 30.0);
        if self.over == Some(hot) {
            c.fill(area, 9.0, theme::hover());
        }
        self.text.draw(c, glyph, Style::icon(size), (x, y), Align::Centre, theme::ink());
        self.hot.push((area, hot));
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        let (w, h) = (c.w as f32, c.h as f32);
        let moving = self.scroll.step(dt, self.most);
        c.clear(theme::page());
        self.hot.clear();
        let y = HEADER / 2.0;
        self.text.draw(c, "Sticky Notes", Style::ui(15.0, 600), (EDGE + 4.0, y), Align::Left, theme::ink());
        self.icon(c, (w - 26.0, y), "\u{E8BB}", 10.5, Hot::Close);
        self.icon(c, (w - 60.0, y), "\u{E921}", 10.5, Hot::Minimise);
        self.icon(c, (w - 98.0, y), "\u{E710}", 15.0, Hot::New);

        let field = Rect::new(EDGE, HEADER, w - 2.0 * EDGE, 38.0);
        c.fill(field, 11.0, theme::card());
        self.hot.push((field, Hot::Search));
        self.text.draw(c, "\u{E721}", Style::icon(12.5), (field.x + 19.0, field.centre().1), Align::Centre, theme::muted());
        let inner = Rect { x: field.x + 36.0, w: field.w - 48.0, ..field };
        if self.search.is_empty() {
            self.text.draw(c, "Search", PLAIN, (inner.x, inner.centre().1 - 0.5), Align::Left, theme::faint());
        }
        self.search.draw(c, &mut self.text, PLAIN, inner, theme::ink());

        let list = Rect::new(EDGE, field.bottom() + 10.0, w - 2.0 * EDGE, h - field.bottom() - 10.0);
        if self.all.is_empty() {
            let words = if self.search.is_empty() { "No notes" } else { "No note has these words" };
            self.text.draw(c, words, PLAIN, list.centre(), Align::Centre, theme::muted());
        }
        let mut top = list.y - self.scroll.x();
        c.clipped(list, |c| {
            for i in 0..self.all.len() {
                let tall = 40.0 + self.all[i].lines.len().max(1) as f32 * ROW;
                self.draw_note(c, Rect::new(list.x, top, list.w, tall), list, i);
                top += tall + GAP;
            }
        });
        self.most = (top + self.scroll.x() - list.bottom() + EDGE - GAP).max(0.0);
        moving || self.scroll.is_past(self.most)
    }

    fn draw_note(&mut self, c: &mut Canvas, card: Rect, list: Rect, i: usize) {
        if card.bottom() < list.y || card.y > list.bottom() {
            return;
        }
        let top = card.y.max(list.y);
        self.hot.push((Rect { y: top, h: card.bottom().min(list.bottom()) - top, ..card }, Hot::Note(i)));
        let is_over = matches!(self.over, Some(Hot::Note(own) | Hot::Delete(own)) if own == i);
        let entry = &self.all[i];
        let look = entry.note.look(theme::is_dark());
        theme::wearing(look, || {
            c.fill(card, 12.0, if theme::is_dark() { theme::side() } else { theme::sheet() });
            if is_over {
                c.fill(card, 12.0, theme::hover());
            }
            let (left, right) = (card.x + 16.0, card.right() - 14.0);
            self.text.draw(c, &entry.when, Style::ui(11.0, 500), (left, card.y + 17.0), Align::Left, theme::muted());
            if entry.note.is_open {
                self.text.draw(c, "\u{E8A7}", Style::icon(10.5), (right - 5.0, card.y + 17.0), Align::Centre, theme::muted());
            }
            if entry.lines.is_empty() {
                self.text.draw(c, "Empty", PLAIN, (left, card.y + 39.0), Align::Left, theme::faint());
            }
            for (line, row) in entry.lines.iter().zip(0..) {
                self.text.draw_fit(c, line, PLAIN, (left, card.y + 39.0 + row as f32 * ROW), right - left, theme::ink());
            }
        });
        if is_over {
            let area = Rect::around(card.right() - 38.0, card.y + 17.0, 26.0, 26.0);
            if self.over == Some(Hot::Delete(i)) {
                c.fill(area, 8.0, theme::press());
            }
            self.text.draw(c, "\u{E74D}", Style::icon(12.5), area.centre(), Align::Centre, theme::danger());
            self.hot.push((area, Hot::Delete(i)));
        }
    }
}

/// When it was written last.
fn written(note: &Stick) -> String {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(note.file()).map(|file| kit::date(file.last_write_time())).unwrap_or_default()
}

pub fn is_sure(win: Win) -> bool {
    Dialog::new("Delete this note?", "It goes to the Recycle Bin.").buttons(&["Delete", "Keep"]).ask(Some(win)).button == 0
}

impl kit::View for List {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::User(NEWS, ..) => self.read(),
            Event::User(WM_COPYDATA, ..) => {
                while let Some(word) = win.handed() {
                    stick::obey(&word);
                }
            }
            Event::Move(x, y) => {
                let over = self.at(x, y);
                if over == self.over {
                    return;
                }
                self.over = over;
            }
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) | Event::Double(x, y) => {
                self.held = self.at(x, y);
                if self.held == Some(Hot::Search) {
                    self.search.click(&mut self.text, PLAIN, EDGE + 36.0, x);
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(win, hot);
                    if hot == Hot::Close {
                        return;
                    }
                }
            }
            Event::Wheel(by) => self.scroll.wheel(-by * 80.0, self.most),
            Event::Key(key) => match VIRTUAL_KEY(key) {
                VK_N if key_down(VK_CONTROL) => self.press(win, Hot::New),
                VK_W if key_down(VK_CONTROL) => return stick::leave(win),
                VK_ESCAPE if self.search.is_empty() => return stick::leave(win),
                VK_ESCAPE => {
                    self.search.clear();
                    self.read();
                }
                VK_RETURN if !self.all.is_empty() => self.press(win, Hot::Note(0)),
                _ => {
                    self.search.key(key);
                    self.read();
                }
            },
            Event::Char(c) if !c.is_control() => {
                self.search.char(c);
                self.read();
            }
            Event::Close => return stick::leave(win),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if y < HEADER && self.at(x, y).is_none() { Hit::Drag } else { Hit::Client }
    }

    fn pointer(&self) -> Pointer {
        if self.over == Some(Hot::Search) { Pointer::Text } else { Pointer::Arrow }
    }

    fn least(&self) -> (i32, i32) {
        (260, 300)
    }
}

/// How it looks, for checks.
pub fn picture(w: i32, h: i32) -> Canvas {
    let mut list = List::new();
    let texts = [("Shopping", "Milk\nBread\nTwo lemons\nCoffee"), ("", "Call the dentist about Thursday"), ("", "Ideas for the garden:\n- a bench under the tree\n- lights along the path, and something against the slugs"), ("", ""), ("", "Wi-Fi for guests is on the fridge")];
    list.all = texts.iter().enumerate().map(|(i, (title, text))| {
        let lines = [title].into_iter().filter(|title| !title.is_empty()).map(|title| title.to_string()).chain(text.lines().map(String::from)).take(LINES).collect();
        Entry { note: Stick { colour: i % COLOURS.len(), is_open: i == 1, ..Stick::new(0) }, lines, when: "Today 09:41".into() }
    }).collect();
    let mut canvas = Canvas::new(w, h);
    list.draw(&mut canvas, 1.0);
    canvas
}
