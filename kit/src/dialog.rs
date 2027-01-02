//! A small window that says or asks something and waits for the answer, in place of Windows' message boxes.

use crate::input::{self, Input};
use crate::window::{self, key_down, Pointer};
use crate::{scale, theme, Align, Button, Canvas, Event, Hit, Rect, Spring, Sprite, Style, Text, View, Win};
use std::cell::RefCell;
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const WIDE: f32 = 460.0;
const PAD: f32 = 26.0;
const LINE: f32 = 19.0;
const FIELD: f32 = 36.0;
const TICK: f32 = 30.0;
const PUSH: f32 = 34.0;
/// How high a card is at least, and a line on it.
const CARD: f32 = 88.0;
const CARD_LINE: f32 = 19.0;
const PICTURE: f32 = 48.0;
const SMALL: Style = Style::ui(12.0, 400);
const STRONG: Style = Style::ui(12.0, 600);
const TITLE: Style = Style::ui(17.0, 600);
const PLAIN: Style = Style::ui(13.0, 400);
const LABEL: Style = Style::ui(13.0, 600);

/// One of the things that the user compares, side by side.
pub struct Card {
    pub picture: Option<Sprite>,
    pub name: String,
    /// What there is to say about it, and whether that speaks for it.
    pub about: Vec<(String, bool)>,
}

pub struct Dialog {
    title: String,
    text: String,
    note: String,
    cards: Vec<Card>,
    field: Option<(Input, bool)>,
    tick: Option<(String, bool)>,
    buttons: Vec<String>,
    warns: bool,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Answer {
    /// Which button, counted from the first. Closing the window counts as the last.
    pub button: usize,
    pub text: String,
    pub ticked: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hot {
    Field,
    Tick,
    Push(usize),
}

impl Dialog {
    pub fn new(title: impl Into<String>, text: impl Into<String>) -> Self {
        Self { title: title.into(), text: text.into(), note: String::new(), cards: Vec::new(), field: None, tick: None, buttons: vec!["OK".into()], warns: false }
    }

    /// Something less important below the text.
    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }

    pub fn cards(mut self, cards: impl Into<Vec<Card>>) -> Self {
        self.cards = cards.into();
        self
    }

    /// Something to type, which can be hidden from others who look.
    pub fn field(mut self, text: &str, is_secret: bool) -> Self {
        self.field = Some((Input::new(text, text.len()), is_secret));
        self
    }

    pub fn tick(mut self, label: impl Into<String>, on: bool) -> Self {
        self.tick = Some((label.into(), on));
        self
    }

    /// The first is what Enter does, and the last is what Esc does.
    pub fn buttons(mut self, buttons: &[&str]) -> Self {
        self.buttons = buttons.iter().map(|label| label.to_string()).collect();
        self
    }

    /// The first button does something that cannot be taken back.
    pub fn warns(mut self) -> Self {
        self.warns = true;
        self
    }

    /// Waits for the answer. Any thread can do that; `owner` has to be a window of the same one.
    pub fn ask(self, owner: Option<Win>) -> Answer {
        let (answer, last) = (Rc::new(RefCell::new(None)), Answer { button: self.buttons.len() - 1, ..Default::default() });
        // Helpers that otherwise show nothing have not done this yet.
        window::init();
        crate::settings::Settings::load();
        let title = self.title.clone();
        let mut sheet = Sheet::new(self, answer.clone());
        let tall = scale::at(owner.map_or_else(scale::at_pointer, Win::scale), || sheet.tall());
        let Ok(win) = Win::small(&title, WIDE as i32, tall as i32, owner, Box::new(sheet)) else { return last };
        win.show(SW_SHOWNORMAL);
        win.focus();
        window::modal(|| window::run_until(|| answer.borrow().is_some()));
        win.close();
        answer.take().unwrap_or(last)
    }

    /// Says something that has no answer.
    pub fn say(title: impl Into<String>, text: impl Into<String>) {
        Self::new(title, text).ask(None);
    }

    pub fn shot(self, out: &str) {
        let mut sheet = Sheet::new(self, Rc::default());
        let mut c = Canvas::new(WIDE as i32, sheet.tall() as i32);
        sheet.draw(&mut c, 0.0);
        c.save(out).unwrap();
    }
}

struct Sheet {
    dialog: Dialog,
    answer: Rc<RefCell<Option<Answer>>>,
    text: Text,
    hot: Vec<(Rect, Hot)>,
    glow: Vec<(Hot, Spring)>,
    over: Option<Hot>,
    held: Option<Hot>,
    /// What the keys work on, and whether that is shown.
    at: Hot,
    shows: bool,
}

impl Sheet {
    fn new(dialog: Dialog, answer: Rc<RefCell<Option<Answer>>>) -> Self {
        let at = if dialog.field.is_some() { Hot::Field } else { Hot::Push(0) };
        Self { dialog, answer, text: Text::new(), hot: Vec::new(), glow: Vec::new(), over: None, held: None, at, shows: false }
    }

    fn lines(&mut self, text: &str, style: Style) -> Vec<String> {
        let mut all = Vec::new();
        for part in text.lines() {
            let starts = self.text.rows(part, style, WIDE - PAD * 2.0);
            let ends = starts.iter().skip(1).map(|at| *at as usize).chain([part.len()]);
            all.extend(starts.iter().zip(ends).map(|(from, to)| part[*from as usize..to].trim_end().to_string()));
        }
        all
    }

    /// Everything from the top to the bottom, with a canvas also on it.
    fn lay(&mut self, mut c: Option<&mut Canvas>) -> f32 {
        let dialog = [(self.dialog.title.clone(), TITLE, 24.0, 6.0, theme::ink()), (self.dialog.text.clone(), PLAIN, LINE, 4.0, theme::ink()), (self.dialog.note.clone(), PLAIN, LINE, 4.0, theme::muted())];
        let mut y = PAD - 2.0;
        for (text, style, line, gap, ink) in dialog.into_iter().filter(|(text, ..)| !text.is_empty()) {
            for row in self.lines(&text, style) {
                if let Some(c) = &mut c {
                    self.text.draw(c, &row, style, (PAD, y + line / 2.0), Align::Left, ink);
                }
                y += line;
            }
            y += gap;
        }
        if !self.dialog.cards.is_empty() {
            if let Some(c) = &mut c {
                self.draw_cards(c, y + 8.0);
            }
            y += self.card() + 16.0;
        }
        if let Some((input, is_secret)) = &self.dialog.field {
            let area = Rect::new(PAD, y + 8.0, WIDE - PAD * 2.0, FIELD);
            if let Some(c) = &mut c {
                let is_at = self.at == Hot::Field;
                c.fill(area, 9.0, theme::raised());
                c.stroke(area, 9.0, if is_at { 1.5 } else { 1.0 }, if is_at { theme::accent() } else { theme::line() });
                let hidden = is_secret.then(|| input.hidden());
                let shown = hidden.as_ref().unwrap_or(input);
                let inside = Rect::new(area.x + 12.0, area.y, area.w - 24.0, area.h);
                match is_at {
                    true => shown.draw(c, &mut self.text, PLAIN, inside, theme::ink()),
                    false => _ = self.text.draw_fit(c, shown.text(), PLAIN, (inside.x, inside.centre().1), inside.w, theme::ink()),
                }
            }
            self.hot.push((area, Hot::Field));
            y += FIELD + 14.0;
        }
        if let Some((label, on)) = self.dialog.tick.clone() {
            let area = Rect::new(PAD, y + 6.0, WIDE - PAD * 2.0, TICK);
            if let Some(c) = &mut c {
                let square = Rect::around(area.x + 9.0, area.centre().1, 18.0, 18.0);
                c.fill(square, 5.0, if on { theme::accent() } else { theme::raised().towards(theme::hover(), self.glow(Hot::Tick)) });
                if on {
                    self.text.draw(c, "\u{E73E}", Style::icon(11.0), square.centre(), Align::Centre, theme::WHITE);
                } else {
                    c.stroke(square, 5.0, 1.0, theme::faint());
                }
                if self.shows && self.at == Hot::Tick {
                    c.stroke(square.inset(-3.0), 7.0, 1.5, theme::accent());
                }
                self.text.draw_fit(c, &label, PLAIN, (area.x + 28.0, area.centre().1), area.w - 28.0, theme::ink());
            }
            self.hot.push((area, Hot::Tick));
            y += TICK + 8.0;
        }
        y += 18.0;
        let mut x = WIDE - PAD;
        for (i, label) in self.dialog.buttons.clone().iter().enumerate().rev() {
            let area = Rect::new(x - (self.text.width(label, LABEL) + 34.0).max(84.0), y, (self.text.width(label, LABEL) + 34.0).max(84.0), PUSH);
            if let Some(c) = &mut c {
                let (is_main, glow) = (i == 0, self.glow(Hot::Push(i)));
                let back = match (is_main, self.dialog.warns) {
                    (true, true) => theme::danger(),
                    (true, false) => theme::accent(),
                    _ => theme::hover(),
                };
                c.fill(area, 9.0, if is_main { back.towards(theme::ink(), glow * 0.12) } else { back });
                if !is_main {
                    c.fill(area, 9.0, theme::hover().fade(glow));
                }
                if self.shows && self.at == Hot::Push(i) {
                    c.stroke(area.inset(-3.0), 12.0, 1.5, if is_main { back } else { theme::accent() });
                }
                self.text.draw(c, label, LABEL, area.centre(), Align::Centre, if is_main { theme::WHITE } else { theme::ink() });
            }
            self.hot.push((area, Hot::Push(i)));
            x = area.x - 10.0;
        }
        y + PUSH + PAD - 4.0
    }

    /// How high the cards are, which is the same for all.
    fn card(&self) -> f32 {
        let lines = self.dialog.cards.iter().map(|card| card.about.len() + 1).max().unwrap_or(0);
        CARD.max(lines as f32 * CARD_LINE + 30.0)
    }

    fn draw_cards(&mut self, c: &mut Canvas, y: f32) {
        const GAP: f32 = 12.0;
        let count = self.dialog.cards.len() as f32;
        let (wide, tall) = ((WIDE - PAD * 2.0 - GAP * (count - 1.0)) / count, self.card());
        for (i, card) in self.dialog.cards.iter().enumerate() {
            let area = Rect::new(PAD + i as f32 * (wide + GAP), y, wide, tall);
            c.fill(area, 10.0, theme::raised());
            c.stroke(area, 10.0, 1.0, theme::line());
            if let Some(picture) = &card.picture {
                c.sprite(picture, Rect::around(area.x + 12.0 + PICTURE / 2.0, area.centre().1, PICTURE, PICTURE), 1.0);
            }
            let (x, rows) = (area.x + PICTURE + 24.0, card.about.len() as f32);
            let (wide, mut y) = (area.right() - 10.0 - x, area.centre().1 - rows * CARD_LINE / 2.0);
            self.text.draw_fit(c, &card.name, LABEL, (x, y), wide, theme::ink());
            for (line, speaks) in &card.about {
                y += CARD_LINE;
                self.text.draw_fit(c, line, if *speaks { STRONG } else { SMALL }, (x, y), wide, if *speaks { theme::ink() } else { theme::muted() });
            }
        }
    }

    fn tall(&mut self) -> f32 {
        self.lay(None).ceil()
    }

    fn glow(&self, hot: Hot) -> f32 {
        self.glow.iter().find(|(own, _)| *own == hot).map_or(0.0, |(_, glow)| glow.x.clamp(0.0, 1.0))
    }

    fn draw(&mut self, c: &mut Canvas, dt: f32) -> bool {
        if let Some(over) = self.over.filter(|over| self.glow.iter().all(|(own, _)| own != over)) {
            self.glow.push((over, Spring::default()));
        }
        let (over, mut moving) = (self.over, false);
        for (hot, glow) in &mut self.glow {
            glow.to = (over == Some(*hot)) as u8 as f32;
            moving |= glow.step(dt, 0.14, 1.0);
        }
        c.clear(theme::card());
        self.hot.clear();
        self.lay(Some(c));
        moving
    }

    fn at(&self, x: f32, y: f32) -> Option<Hot> {
        self.hot.iter().find(|(area, _)| area.has(x, y)).map(|(_, hot)| *hot)
    }

    fn press(&mut self, hot: Hot) {
        match hot {
            Hot::Field => self.at = Hot::Field,
            Hot::Tick => self.dialog.tick.iter_mut().for_each(|(_, on)| *on ^= true),
            Hot::Push(button) => {
                let text = self.dialog.field.as_ref().map_or(String::new(), |(input, _)| input.text().into());
                *self.answer.borrow_mut() = Some(Answer { button, text, ticked: self.dialog.tick.as_ref().is_some_and(|(_, on)| *on) });
            }
        }
    }

    fn step(&mut self, by: isize) {
        let field = self.dialog.field.as_ref().map(|_| Hot::Field);
        let all: Vec<Hot> = field.into_iter().chain(self.dialog.tick.as_ref().map(|_| Hot::Tick)).chain((0..self.dialog.buttons.len()).map(Hot::Push)).collect();
        let now = all.iter().position(|hot| *hot == self.at).unwrap_or(0) as isize;
        self.at = all[(now + by).rem_euclid(all.len() as isize) as usize];
        self.shows = true;
    }

    fn key(&mut self, key: VIRTUAL_KEY) {
        let types = self.at == Hot::Field;
        match key {
            VK_ESCAPE => self.press(Hot::Push(self.dialog.buttons.len() - 1)),
            VK_RETURN if types => self.press(Hot::Push(0)),
            VK_RETURN | VK_SPACE if !types => self.press(self.at),
            VK_TAB => self.step(if key_down(VK_SHIFT) { -1 } else { 1 }),
            VK_LEFT | VK_UP if !types => self.step(-1),
            VK_RIGHT | VK_DOWN if !types => self.step(1),
            VK_C if key_down(VK_CONTROL) && !types => input::copy(&[&*self.dialog.title, &self.dialog.text, &self.dialog.note].map(str::trim).join("\n")),
            _ if types => _ = self.dialog.field.as_mut().is_some_and(|(input, _)| input.key(key.0)),
            _ => {}
        }
    }
}

impl View for Sheet {
    fn event(&mut self, win: Win, event: Event) {
        match event {
            Event::Move(x, y) => self.over = self.at(x, y),
            Event::Leave => self.over = None,
            Event::Down(Button::Left, x, y) => {
                self.held = self.at(x, y);
                if let (Some(Hot::Field), Some((input, is_secret))) = (self.held, &mut self.dialog.field) {
                    self.at = Hot::Field;
                    if *is_secret { input.go(input.text().len(), false) } else { input.click(&mut self.text, PLAIN, PAD + 12.0, x) }
                }
            }
            Event::Up(Button::Left, x, y) => {
                if let Some(hot) = self.held.take().filter(|hot| self.at(x, y) == Some(*hot)) {
                    self.press(hot);
                }
            }
            Event::Key(key) => self.key(VIRTUAL_KEY(key)),
            Event::Char(letter) if self.at == Hot::Field && !letter.is_control() => self.dialog.field.iter_mut().for_each(|(input, _)| input.char(letter)),
            Event::Close => self.press(Hot::Push(self.dialog.buttons.len() - 1)),
            _ => {}
        }
        win.redraw();
    }

    fn frame(&mut self, _: Win, c: &mut Canvas, dt: f32) -> bool {
        self.draw(c, dt)
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if self.at(x, y).is_some() { Hit::Client } else { Hit::Drag }
    }

    fn pointer(&self) -> Pointer {
        if self.over == Some(Hot::Field) { Pointer::Text } else { Pointer::Arrow }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(dialog: Dialog) -> Sheet {
        let mut sheet = Sheet::new(dialog, Rc::default());
        sheet.draw(&mut Canvas::new(WIDE as i32, 300), 0.0);
        sheet
    }

    #[test]
    fn enter_takes_the_first_and_escape_the_last() {
        let ask = || Dialog::new("Replace it?", "There is a file of this name.").buttons(&["Replace", "Skip", "Cancel"]).tick("The same for all", false);
        let answer = |keys: &[VIRTUAL_KEY]| {
            let mut sheet = sheet(ask());
            keys.iter().for_each(|key| sheet.key(*key));
            let answer = sheet.answer.borrow().clone().unwrap();
            (answer.button, answer.ticked)
        };
        assert_eq!((answer(&[VK_RETURN]), answer(&[VK_ESCAPE])), ((0, false), (2, false)));
        assert_eq!(answer(&[VK_RIGHT, VK_RETURN]), (1, false));
        assert_eq!(answer(&[VK_LEFT, VK_SPACE, VK_RIGHT, VK_RETURN]), (0, true));
    }

    #[test]
    fn a_password_is_typed_but_not_shown() {
        let mut sheet = sheet(Dialog::new("Password", "").field("", true).buttons(&["Open", "Cancel"]));
        "a b".chars().for_each(|letter| sheet.dialog.field.as_mut().unwrap().0.char(letter));
        assert_ne!(sheet.dialog.field.as_ref().unwrap().0.hidden().text(), "a b");
        sheet.key(VK_RETURN);
        assert_eq!(sheet.answer.borrow().as_ref().unwrap().text, "a b");
    }

    #[test]
    #[cfg(windows)]
    #[ignore = "only draws: set DIALOG_SHOT to a folder"]
    fn pictures() {
        let to = std::env::var("DIALOG_SHOT").unwrap();
        for (look, is_dark) in [("light", false), ("dark", true)] {
            theme::set_dark(is_dark);
            let card = |name: &str, size: &str, when: &str, is_newer| Card { picture: crate::icon::load("C:\\Windows\\explorer.exe", 48), name: name.into(), about: vec![(size.into(), false), (when.into(), is_newer)] };
            let cards = [card("The new one", "4.20 MB", "Today 14:03, newer", true), card("The one there", "3.90 MB", "12 Nov 2026", false)];
            Dialog::new("Replace \u{201C}holiday.jpg\u{201D}?", "There is a file of this name in Pictures already.").cards(cards).tick("The same for 12 more", true).buttons(&["Replace", "Keep both", "Skip", "Cancel"]).shot(&format!("{to}/{look}-replace.png"));
            Dialog::new("This archive has a password", "secret files.zip").field("abcdef", true).buttons(&["Open", "Cancel"]).shot(&format!("{to}/{look}-password.png"));
            Dialog::new("Delete 3 files for good?", "They do not go to the Recycle Bin.").note("They cannot be brought back.").buttons(&["Delete", "Cancel"]).warns().shot(&format!("{to}/{look}-delete.png"));
        }
    }

    #[test]
    fn long_text_makes_it_taller_and_loses_nothing() {
        let long = "one two three four five six seven eight nine ten ".repeat(12);
        let (mut small, mut large) = (sheet(Dialog::new("A", "b")), sheet(Dialog::new("A", long.clone())));
        assert!(large.tall() > small.tall() + 60.0);
        let words = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
        assert_eq!(words(&large.lines(&long, PLAIN).join(" ")), words(&long));
    }
}
