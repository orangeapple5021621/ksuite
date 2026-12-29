//! The field in which messages are written.

use crate::brush::{edge, Brush, Hot};
use crate::lay::LINE;
use crate::model::{Id, Letter, World};
use crate::picture::Want;
use crate::side::{CARD, FREE};
use kit::window::key_down;
use kit::{theme, Input, Rect, Spring, Style, Text};
use std::path::PathBuf;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const STYLE: Style = Style::ui(15.0, 400);
const MOST_ROWS: usize = 9;
/// One line is as high as the card with the own account.
const PAD: f32 = (CARD - LINE) / 2.0;
/// Free above the field, where it says who is typing.
const ABOVE: f32 = 24.0;
const STRIP: f32 = 30.0;
const FILE: f32 = 40.0;
const SMALL: f32 = 28.0;
/// Files in one message.
const MOST_FILES: usize = 10;

#[derive(Clone, PartialEq, Debug)]
pub enum About {
    Nothing,
    Answer(Id, String),
    Change(Id),
}

/// Something that could be meant by the word before the caret.
#[derive(Clone, PartialEq, Debug)]
pub enum Meant {
    Person(Id, String),
    /// An emoji by its name; a server's own ones have a number.
    Letter(Id, String, String),
}

/// What could be meant, and where the word begins.
#[derive(Default)]
pub struct Hints {
    from: usize,
    pub all: Vec<Meant>,
    pub chosen: usize,
    /// The word for which somebody wanted no help.
    refused: Option<usize>,
}

const MOST_HINTS: usize = 6;

pub struct Write {
    pub hints: Hints,
    /// People who are called by name in the text.
    called: Vec<(String, Id)>,
    letters: Vec<(String, Id)>,
    pub input: Input,
    pub files: Vec<PathBuf>,
    /// Small pictures of those that are pictures.
    small: Vec<Option<Want>>,
    pub about: About,
    /// Where each line starts, for the width it was last drawn in.
    rows: Vec<usize>,
    width: f32,
    /// The first line that is shown.
    first: usize,
    high: Spring,
    ready: Spring,
    field: Rect,
    top: f32,
}

impl Default for Write {
    fn default() -> Self {
        Self { hints: Hints::default(), called: Vec::new(), letters: Vec::new(), input: Input::default(), files: Vec::new(), small: Vec::new(), about: About::Nothing, rows: vec![0], width: 0.0, first: 0, high: Spring::at(0.0), ready: Spring::at(0.0), field: Rect::new(0.0, 0.0, 0.0, 0.0), top: 0.0 }
    }
}

/// Where the lines of `text` start when it is broken to fit `width`.
fn rows(input: &str, text: &mut Text, width: f32) -> Vec<usize> {
    let (mut all, mut at) = (Vec::new(), 0);
    for line in input.split('\n') {
        all.extend(text.rows(line, STYLE, width).iter().map(|start| at + *start as usize));
        at += line.len() + 1;
    }
    all
}

impl Write {
    pub fn is_empty(&self) -> bool {
        self.input.text().trim().is_empty() && self.files.is_empty()
    }

    pub fn set(&mut self, text: &str) {
        self.input = Input::new(text, 0);
        self.input.go(text.len(), false);
    }

    /// Looks for what the word before the caret could mean. `people` are those who can be called here.
    pub fn guess(&mut self, people: &[(Id, String)], letters: &[Letter]) {
        let before = &self.input.text()[..self.input.caret()];
        let from = before.rfind(char::is_whitespace).map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8));
        let word = before[from..].to_lowercase();
        self.hints.refused = self.hints.refused.filter(|refused| *refused == from && !word.is_empty());
        let mut all: Vec<(bool, Meant)> = Vec::new();
        if let (Some(name), None) = (word.strip_prefix('@'), self.hints.refused) {
            all.extend(people.iter().filter(|(_, known)| known.to_lowercase().contains(name)).map(|(id, known)| (!known.to_lowercase().starts_with(name), Meant::Person(*id, known.clone()))));
        }
        if let (Some(name), None) = (word.strip_prefix(':').filter(|name| name.len() > 1), self.hints.refused) {
            // Emoji that move are something Discord only lets paying accounts send.
            all.extend(letters.iter().filter(|known| !known.moves && known.name.to_lowercase().contains(name)).map(|known| (!known.name.to_lowercase().starts_with(name), Meant::Letter(known.id, known.name.clone(), String::new()))));
            all.extend(crate::cover::NAMES.iter().zip(crate::cover::EMOJI).filter(|(known, _)| known.contains(name)).map(|(known, letter)| (!known.starts_with(name), Meant::Letter(Id::NONE, (*known).into(), letter.into()))));
        }
        all.sort_by_key(|(is_inside, _)| *is_inside);
        let all: Vec<Meant> = all.into_iter().take(MOST_HINTS).map(|(_, meant)| meant).collect();
        if all != self.hints.all {
            self.hints.chosen = 0;
        }
        (self.hints.from, self.hints.all) = (from, all);
    }

    /// Puts what was meant in the place of the word.
    pub fn choose(&mut self, at: usize) {
        let Some(meant) = self.hints.all.get(at).cloned() else { return };
        self.input.go(self.hints.from, true);
        match meant {
            Meant::Person(id, name) => {
                self.input.insert(&format!("@{name} "));
                self.called.push((name, id));
            }
            Meant::Letter(Id::NONE, _, letter) => self.input.insert(&format!("{letter} ")),
            Meant::Letter(id, name, _) => self.own_letter(id, &name),
        }
        self.hints = Hints::default();
    }

    /// Writes an emoji that belongs to the server.
    pub fn own_letter(&mut self, id: Id, name: &str) {
        self.input.insert(&format!(":{name}: "));
        self.letters.push((name.into(), id));
    }

    pub fn refuse(&mut self) {
        self.hints = Hints { refused: Some(self.hints.from), ..Default::default() };
    }

    /// The text with people and emoji as Discord wants to have them.
    pub fn spoken(&self) -> String {
        let mut text = self.input.text().to_string();
        let mut called = self.called.clone();
        // Ann Marie before Ann.
        called.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        called.iter().for_each(|(name, id)| text = text.replace(&format!("@{name}"), &format!("<@{id}>")));
        // The marks keep an emoji from being found inside of one that is there already.
        self.letters.iter().for_each(|(name, id)| text = text.replace(&format!(":{name}:"), &format!("<\u{1}{name}\u{1}{id}>")));
        text.replace('\u{1}', ":")
    }

    pub fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.files.extend(paths.into_iter().filter(|path| path.is_file()));
        self.files.truncate(MOST_FILES);
        let real = |long: f32| (long * kit::scale::now()).round() as u16;
        let small = |path: &PathBuf| {
            crate::picture::size(path)?;
            Some(Want { from: format!("file:{}", path.display()).into(), w: real(SMALL), h: real(SMALL), round: real(6.0), is_letter: false, is_whole: false })
        };
        self.small = self.files.iter().map(small).collect();
    }

    pub fn drop(&mut self, i: usize) {
        self.files.remove(i);
        self.small.remove(i);
    }

    fn row_of(&self, at: usize) -> usize {
        self.rows.partition_point(|start| *start <= at).saturating_sub(1)
    }

    fn row_text(&self, row: usize) -> &str {
        let end = self.rows.get(row + 1).copied().unwrap_or(self.input.text().len());
        self.input.text()[self.rows[row]..end].trim_end_matches('\n')
    }

    /// The place in `row` that is nearest to `x`.
    fn near(&self, text: &mut Text, row: usize, x: f32) -> usize {
        let cuts = text.cuts(self.row_text(row), STYLE);
        let nearest = cuts.iter().min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()));
        self.rows[row] + nearest.map_or(0, |(at, _)| *at)
    }

    /// Returns true if the key belonged to the field.
    pub fn key(&mut self, key: u16, text: &mut Text) -> bool {
        self.rows = rows(self.input.text(), text, self.width.max(50.0));
        let (shift, ctrl, row) = (key_down(VK_SHIFT), key_down(VK_CONTROL), self.row_of(self.input.caret()));
        match VIRTUAL_KEY(key) {
            VK_UP | VK_DOWN => {
                let to = if key == VK_UP.0 { row.checked_sub(1) } else { Some(row + 1).filter(|row| *row < self.rows.len()) };
                let own = &self.input.text()[self.rows[row]..self.input.caret()];
                let x = text.width(own, STYLE);
                let end = if key == VK_UP.0 { 0 } else { self.input.text().len() };
                let at = to.map_or(end, |row| self.near(text, row, x));
                self.input.go(at, shift);
            }
            VK_HOME if !ctrl => self.input.go(self.rows[row], shift),
            VK_END if !ctrl => self.input.go(self.rows[row] + self.row_text(row).len(), shift),
            VK_V if ctrl => match kit::input::paste() {
                Some(pasted) => self.input.insert(&pasted.replace("\r\n", "\n").replace('\r', "\n")),
                None => return false,
            },
            _ => return self.input.key(key),
        }
        true
    }

    pub fn click(&mut self, x: f32, y: f32, extend: bool, text: &mut Text) {
        let row = self.first + ((y - self.field.y) / LINE).max(0.0) as usize;
        let at = self.near(text, row.min(self.rows.len() - 1), x - self.field.x);
        self.input.go(at, extend || key_down(VK_SHIFT));
    }

    /// Draws the field at the bottom of `area` and returns where the conversation ends.
    pub fn draw(&mut self, b: &mut Brush, area: Rect, place: &str, may_write: bool, typing: Option<String>) -> f32 {
        let (left, wide) = (area.x + 9.0, area.w - 18.0);
        let bottom = area.bottom() - FREE;
        if !may_write {
            let field = Rect::new(left, bottom - CARD, wide, CARD);
            b.c.fill(field, 8.0, theme::shade(6));
            b.c.stroke(field, 8.0, 1.0, edge());
            b.middle("You can only read here.", Style::ui(14.0, 400), field.centre(), theme::muted());
            return field.y - 8.0;
        }
        self.width = wide - 64.0 - 92.0;
        self.rows = rows(self.input.text(), b.text, self.width);
        let (count, caret) = (self.rows.len().min(MOST_ROWS), self.row_of(self.input.caret()));
        self.first = self.first.clamp((caret + 1).saturating_sub(count), caret).min(self.rows.len() - count);
        let strip = if self.about == About::Nothing { 0.0 } else { STRIP };
        let files = if self.files.is_empty() { 0.0 } else { FILE * self.files.len() as f32 + 2.0 };
        self.high.to = count as f32 * LINE + PAD * 2.0 + strip + files;
        if self.high.x == 0.0 {
            self.high.jump(self.high.to);
        }
        b.moving |= self.high.step(b.dt, 0.2, 1.0);
        let field = Rect::new(left, bottom - self.high.x, wide, self.high.x);
        b.c.fill(field, 8.0, theme::sheet());
        b.c.stroke(field, 8.0, 1.0, edge());
        b.hot.push((field, Hot::Write));
        if let Some(typing) = typing {
            self.typing(b, &typing, (left + 16.0, field.y - ABOVE / 2.0), wide);
        }
        b.inside(field, |b| {
            let mut y = field.y;
            if self.about != About::Nothing {
                let text = match &self.about {
                    About::Answer(_, who) => format!("Answer to {who}"),
                    _ => "Change this message".into(),
                };
                b.middle(if matches!(self.about, About::Change(_)) { "\u{E70F}" } else { "\u{E97A}" }, Style::icon(11.0), (left + 24.0, y + STRIP / 2.0 + 2.0), theme::accent());
                b.fit(&text, Style::ui(12.5, 550), (left + 40.0, y + STRIP / 2.0 + 1.5), wide - 90.0, theme::muted());
                b.button(field.right() - 24.0, y + STRIP / 2.0 + 2.0, "\u{E8BB}", 9.0, Hot::Leave);
                y += strip;
            }
            for (i, path) in self.files.iter().enumerate() {
                let row = Rect::new(left + 8.0, y + 6.0, wide - 16.0, FILE - 4.0);
                b.c.fill(row, 8.0, theme::hover());
                match self.small.get(i) {
                    Some(Some(small)) => _ = b.picture(small, row.x + 6.0, row.centre().1 - SMALL / 2.0, 1.0),
                    _ => b.middle("\u{E7C3}", Style::icon(15.0), (row.x + 20.0, row.centre().1), theme::accent()),
                }
                let size = std::fs::metadata(path).map_or(0, |about| about.len());
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let w = b.fit(&name, Style::ui(13.0, 550), (row.x + 44.0, row.centre().1 - 0.5), row.w - 160.0, theme::ink());
                b.say(&crate::talk::weight(size), Style::ui(12.0, 400), (row.x + 54.0 + w, row.centre().1), theme::muted());
                b.button(row.right() - 18.0, row.centre().1, "\u{E8BB}", 9.0, Hot::Drop(i));
                y += FILE;
            }
        });
        let middle = field.bottom() - PAD - LINE / 2.0;
        b.button(field.x + 28.0, middle, "\u{E710}", 16.0, Hot::Add);
        self.ready.to = !self.is_empty() as u8 as f32;
        b.moving |= self.ready.step(b.dt, 0.22, 0.75);
        b.button(field.right() - 28.0 - self.ready.x.min(1.0) * 38.0, middle, "\u{E76E}", 18.0, Hot::Smile);
        if self.ready.x > 0.02 {
            let size = 32.0 * self.ready.x * b.give(&Hot::Send);
            let spot = Rect::around(field.right() - 28.0, middle, size, size);
            b.c.fill(spot, size / 2.0, theme::accent().fade(if b.is_over(&Hot::Send) { 0.85 } else { 1.0 }));
            b.middle("\u{E74A}", Style::icon(12.0), spot.centre(), theme::WHITE.fade(self.ready.x.min(1.0)));
            b.hot.push((spot, Hot::Send));
        }
        self.field = Rect::new(field.x + 63.0, field.bottom() - PAD - count as f32 * LINE, self.width, count as f32 * LINE);
        b.inside(Rect { w: self.width + 4.0, ..self.field }, |b| self.letters(b, count, place));
        self.top = field.y;
        field.y - ABOVE
    }

    /// The words that could be meant, above the field.
    pub fn offer(&self, b: &mut Brush, world: &World, area: Rect) {
        let (x, end, wide) = (area.x + 9.0, self.top - 8.0, (area.w - 18.0).min(380.0));
        const ROW: f32 = 38.0;
        if self.hints.all.is_empty() {
            return;
        }
        let card = Rect::new(x, end - self.hints.all.len() as f32 * ROW - 12.0, wide, self.hints.all.len() as f32 * ROW + 12.0);
        b.hot.push((card, Hot::Nothing));
        b.c.shadow(card, 12.0, 22.0, theme::shadow(44));
        b.c.fill(card, 12.0, theme::raised());
        for (i, meant) in self.hints.all.iter().enumerate() {
            let (row, hot) = (Rect::new(x + 6.0, card.y + 6.0 + i as f32 * ROW, wide - 12.0, ROW), Hot::Hint(i));
            if i == self.hints.chosen || b.is_over(&hot) {
                b.c.fill(row, 8.0, if i == self.hints.chosen { theme::tint(0.16) } else { theme::hover() });
            }
            let y = row.centre().1;
            let name = match meant {
                Meant::Person(id, name) => {
                    let nobody = Default::default();
                    b.face(*id, world.people.get(id).unwrap_or(&nobody), row.x + 21.0, y, 24.0, 1.0);
                    name.clone()
                }
                Meant::Letter(id, name, letter) => {
                    b.picture(&crate::lay::emoji(letter, *id, 22.0), row.x + 10.0, y - 11.0, 1.0);
                    format!(":{name}:")
                }
            };
            b.fit(&name, Style::ui(14.0, 550), (row.x + 44.0, y - 0.5), row.w - 54.0, theme::ink());
            b.hot.push((row, hot));
        }
    }

    fn letters(&self, b: &mut Brush, count: usize, place: &str) {
        let (x, caret) = (self.field.x, self.row_of(self.input.caret()));
        let (from, to) = self.input.selection();
        if self.input.is_empty() {
            b.fit(place, STYLE, (x + 1.0, self.field.y + LINE / 2.0 - 0.5), self.width, theme::faint());
        }
        for (line, row) in (self.first..self.first + count).enumerate() {
            let (text, start, y) = (self.row_text(row), self.rows[row], self.field.y + (line as f32 + 0.5) * LINE);
            let end = start + text.len();
            if from < end.max(start + 1) && to > start && from != to {
                let (low, high) = (from.max(start), to.min(end));
                let low_x = b.text.width(&text[..low.max(start) - start], STYLE);
                let high_x = b.text.width(&text[..high.max(low) - start], STYLE).max(low_x + if to > end { 5.0 } else { 0.0 });
                b.c.fill(Rect::new(x + low_x, y - LINE / 2.0, high_x - low_x, LINE), 3.0, theme::tint(0.3));
            }
            b.say(text, STYLE, (x, y - 0.5), theme::ink());
            if row == caret {
                let at = b.text.width(&text[..self.input.caret().min(end) - start], STYLE);
                b.c.fill(Rect::new(x + at, y - 9.0, 1.5, 18.0), 0.0, theme::accent());
            }
        }
    }

    fn typing(&self, b: &mut Brush, who: &str, (x, y): (f32, f32), wide: f32) {
        let turn = (crate::model::now() % 1200) as f32 / 1200.0;
        for i in 0..3 {
            let wave = ((turn - i as f32 * 0.16) * std::f32::consts::TAU).sin().max(0.0);
            b.c.fill(Rect::around(x + i as f32 * 7.0, y - wave * 2.5, 4.5, 4.5), 2.25, theme::muted().fade(0.5 + wave * 0.5));
        }
        b.fit(who, Style::ui(12.0, 450), (x + 24.0, y), wide - 60.0, theme::muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caret_goes_up_and_down() {
        let (mut write, mut text) = (Write { width: 400.0, ..Default::default() }, Text::new());
        write.set("first line\nab\nthird line here");
        write.input.go(9, false);
        write.key(VK_DOWN.0, &mut text);
        assert_eq!(write.input.caret(), 13, "a short line ends earlier");
        write.key(VK_DOWN.0, &mut text);
        assert!((15..=17).contains(&write.input.caret()));
        write.key(VK_END.0, &mut text);
        assert_eq!(write.input.caret(), write.input.text().len());
        write.key(VK_HOME.0, &mut text);
        assert_eq!(write.input.caret(), 14);
        write.key(VK_UP.0, &mut text);
        write.key(VK_UP.0, &mut text);
        write.key(VK_UP.0, &mut text);
        assert_eq!(write.input.caret(), 0);
    }

    #[test]
    fn names_are_completed_and_sent_as_people() {
        let mut write = Write::default();
        let people = [(Id(1), "Ann".to_string()), (Id(2), "Ann Marie".to_string()), (Id(3), "Joanna".to_string())];
        let letters = [Letter { id: Id(9), name: "partyfox".into(), moves: false }, Letter { id: Id(8), name: "partydance".into(), moves: true }];
        write.set("hello @ann");
        write.guess(&people, &letters);
        assert_eq!(write.hints.all.len(), 3);
        assert_eq!(write.hints.all[2], Meant::Person(Id(3), "Joanna".into()), "names that begin so come first");
        write.choose(1);
        assert_eq!(write.input.text(), "hello @Ann Marie ");
        write.input.insert("and @an");
        write.guess(&people, &letters);
        write.choose(0);
        write.input.insert(":party");
        write.guess(&people, &letters);
        let names: Vec<_> = write.hints.all.iter().map(|meant| if let Meant::Letter(_, name, _) = meant { name.as_str() } else { "" }).collect();
        assert_eq!(names, ["partyfox", "partying_face"], "the one that moves is left out");
        write.choose(0);
        assert_eq!(write.spoken(), "hello <@2> and <@1> <:partyfox:9> ");
        write.input.insert("at 12:30 a:b @an");
        write.guess(&people, &letters);
        write.refuse();
        write.guess(&people, &letters);
        assert!(write.hints.all.is_empty() && write.spoken().contains("12:30 a:b @an"));
    }

    #[test]
    fn long_lines_are_broken() {
        let (mut write, mut text) = (Write::default(), Text::new());
        write.set(&"word ".repeat(40));
        write.rows = rows(write.input.text(), &mut text, 200.0);
        assert!(write.rows.len() > 4);
        let all: String = (0..write.rows.len()).map(|row| write.row_text(row)).collect();
        assert_eq!(all, write.input.text());
    }
}
