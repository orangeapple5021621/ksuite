//! The text, line by line, and every step needed to take a change back.

/// How a line ends. Kept for each line, so saving changes nothing the user did not touch.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum End {
    /// Only the last line.
    #[default]
    None,
    Lf,
    CrLf,
    Cr,
}

impl End {
    pub fn text(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
            Self::Cr => "\r",
        }
    }
}

/// A place in the text: a line and a byte in it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
pub struct Pos {
    pub line: usize,
    pub at: usize,
}

impl Pos {
    pub const fn new(line: usize, at: usize) -> Self {
        Self { line, at }
    }

    /// Where `text` ends when it starts here.
    fn after(self, text: &str) -> Self {
        let last = pieces(text).last().map_or(0, |(piece, _)| piece.len());
        match pieces(text).count() {
            0 | 1 => Self::new(self.line, self.at + last),
            lines => Self::new(self.line + lines - 1, last),
        }
    }
}

#[derive(Debug)]
pub struct Line {
    pub text: String,
    pub end: End,
    /// Another one after every change, so whoever worked something out about the line knows if it still holds.
    pub id: u32,
}

struct Edit {
    at: Pos,
    old: String,
    new: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Typing,
    Erasing,
    Other,
}

struct Step {
    edits: Vec<Edit>,
    /// The caret and the other end of what was selected, before and after.
    before: (Pos, Pos),
    after: (Pos, Pos),
    kind: Kind,
    id: u32,
}

pub struct Document {
    pub lines: Vec<Line>,
    /// What a new line ends with.
    pub end: End,
    past: Vec<Step>,
    future: Vec<Step>,
    next: u32,
    saved: u32,
}

/// `text` cut into lines, each with its ending. The last one has none.
fn pieces(text: &str) -> impl Iterator<Item = (&str, End)> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some(at) = text.find(['\r', '\n']) else {
            rest = None;
            return Some((text, End::None));
        };
        let end = match text.as_bytes()[at..] {
            [b'\r', b'\n', ..] => End::CrLf,
            [b'\r', ..] => End::Cr,
            _ => End::Lf,
        };
        rest = Some(&text[at + end.text().len()..]);
        Some((&text[..at], end))
    })
}

impl Document {
    pub fn new(text: &str) -> Self {
        let mut next = 0;
        let lines: Vec<Line> = pieces(text)
            .map(|(text, end)| {
                next += 1;
                Line { text: text.into(), end, id: next }
            })
            .collect();
        let count = |end| lines.iter().take(1000).filter(|line| line.end == end).count();
        let end = [End::CrLf, End::Lf, End::Cr].into_iter().rev().max_by_key(|end| count(*end)).filter(|end| count(*end) > 0);
        Self { lines, end: end.unwrap_or(End::CrLf), past: Vec::new(), future: Vec::new(), next, saved: 0 }
    }

    fn fresh(&mut self) -> u32 {
        self.next = self.next.wrapping_add(1);
        self.next
    }

    /// Another number after every change.
    pub fn version(&self) -> u32 {
        self.next
    }

    pub fn last(&self) -> Pos {
        let line = self.lines.len() - 1;
        Pos::new(line, self.lines[line].text.len())
    }

    pub fn is_empty(&self) -> bool {
        self.last() == Pos::default()
    }

    /// The nearest place that exists.
    pub fn valid(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line].text;
        let at = (0..=pos.at.min(text.len())).rev().find(|at| text.is_char_boundary(*at));
        Pos::new(line, at.unwrap_or(0))
    }

    pub fn text(&self) -> String {
        self.slice(Pos::default(), self.last())
    }

    pub fn slice(&self, from: Pos, to: Pos) -> String {
        if from.line == to.line {
            return self.lines[from.line].text[from.at..to.at].into();
        }
        let mut text = self.lines[from.line].text[from.at..].to_string();
        text += self.lines[from.line].end.text();
        for line in &self.lines[from.line + 1..to.line] {
            text += &line.text;
            text += line.end.text();
        }
        text + &self.lines[to.line].text[..to.at]
    }

    /// Puts `text` in place of what is between the two places, and returns where it ends.
    fn put(&mut self, from: Pos, to: Pos, text: &str) -> Pos {
        if from.line == to.line && !text.contains(['\r', '\n']) {
            let id = self.fresh();
            let line = &mut self.lines[from.line];
            line.text.replace_range(from.at..to.at, text);
            line.id = id;
            return Pos::new(from.line, from.at + text.len());
        }
        let end = from.after(text);
        let (rest, rest_end) = (self.lines[to.line].text[to.at..].to_string(), self.lines[to.line].end);
        let mut new: Vec<Line> = Vec::new();
        for (text, end) in pieces(text) {
            let id = self.fresh();
            new.push(Line { text: text.into(), end, id });
        }
        new[0].text.insert_str(0, &self.lines[from.line].text[..from.at]);
        if let Some(last) = new.last_mut() {
            last.text += &rest;
            last.end = rest_end;
        }
        self.lines.splice(from.line..=to.line, new);
        end
    }

    /// New lines the way this text ends its lines.
    pub fn native(&self, text: &str) -> String {
        pieces(text).fold(String::with_capacity(text.len()), |all, (piece, end)| {
            all + piece + if end == End::None { "" } else { self.end.text() }
        })
    }

    /// One change the user can take back. Returns where the caret goes.
    pub fn replace(&mut self, from: Pos, to: Pos, text: &str, kind: Kind, before: (Pos, Pos)) -> Pos {
        let edit = Edit { at: from, old: self.slice(from, to), new: text.into() };
        let end = self.put(from, to, text);
        self.future.clear();
        let id = self.fresh();
        if let Some(step) = self.past.last_mut().filter(|step| step.kind == kind && step.id != self.saved) {
            if step.edits[0].goes_on(&edit, kind) {
                step.edits[0].join(edit, kind);
                (step.after, step.id) = ((end, end), id);
                return end;
            }
        }
        self.past.push(Step { edits: vec![edit], before, after: (end, end), kind, id });
        end
    }

    /// Puts `text` in place of every one of `places`, which are in order and `long` bytes each.
    pub fn replace_all(&mut self, places: &[Pos], long: impl Fn(Pos) -> usize, text: &str, before: (Pos, Pos)) {
        // From the end, so the places that come first stay where they are.
        let mut edits = Vec::with_capacity(places.len());
        for &at in places.iter().rev() {
            let to = Pos::new(at.line, at.at + long(at));
            edits.push(Edit { at, old: self.slice(at, to), new: text.into() });
            self.put(at, to, text);
        }
        if let Some(first) = places.first() {
            let (id, end) = (self.fresh(), first.after(text));
            self.future.clear();
            self.past.push(Step { edits, before, after: (end, end), kind: Kind::Other, id });
        }
    }

    /// The next change starts a step of its own.
    pub fn pause(&mut self) {
        if let Some(step) = self.past.last_mut() {
            step.kind = Kind::Other;
        }
    }

    /// Returns the caret and the other end of the selection.
    pub fn undo(&mut self) -> Option<(Pos, Pos)> {
        let step = self.past.pop()?;
        for edit in step.edits.iter().rev() {
            self.put(edit.at, edit.at.after(&edit.new), &edit.old);
        }
        let before = step.before;
        self.future.push(step);
        Some(before)
    }

    pub fn redo(&mut self) -> Option<(Pos, Pos)> {
        let step = self.future.pop()?;
        for edit in &step.edits {
            self.put(edit.at, edit.at.after(&edit.old), &edit.new);
        }
        let after = step.after;
        self.past.push(step);
        Some(after)
    }

    fn state(&self) -> u32 {
        self.past.last().map_or(0, |step| step.id)
    }

    pub fn is_saved(&self) -> bool {
        self.saved == self.state()
    }

    pub fn saved(&mut self) {
        self.saved = self.state();
    }

    /// For text that was never saved, or that has to be saved in another form.
    pub fn unsaved(&mut self) {
        self.saved = u32::MAX;
    }

    /// Changes the ending of every line.
    pub fn end_with(&mut self, end: End) {
        self.end = end;
        self.lines.iter_mut().filter(|line| line.end != End::None).for_each(|line| line.end = end);
        // Steps remember endings too, and would bring the old ones back.
        for edit in self.past.iter_mut().chain(&mut self.future).flat_map(|step| &mut step.edits) {
            for text in [&mut edit.old, &mut edit.new] {
                if text.contains(['\r', '\n']) {
                    *text = pieces(text).fold(String::new(), |all, (piece, old)| all + piece + if old == End::None { "" } else { end.text() });
                }
            }
        }
        self.unsaved();
    }

    /// Everywhere `what` is. Without `exact`, small and capital letters are the same.
    pub fn find(&self, what: &str, exact: bool) -> Vec<Pos> {
        let mut found = Vec::new();
        for (line, content) in self.lines.iter().enumerate() {
            let mut from = 0;
            while let Some((at, long)) = find_in(&content.text[from..], what, exact) {
                found.push(Pos::new(line, from + at));
                from += at + long;
            }
        }
        found
    }
}

impl Edit {
    /// True if `next` continues what this change did, so both are taken back together.
    fn goes_on(&self, next: &Self, kind: Kind) -> bool {
        match kind {
            Kind::Typing => {
                let new_word = next.new.starts_with(char::is_whitespace) && !self.new.ends_with(char::is_whitespace);
                next.old.is_empty() && next.at == self.at.after(&self.new) && !new_word && !next.new.contains('\n')
            }
            Kind::Erasing => {
                let beside = next.at.after(&next.old) == self.at || next.at == self.at;
                self.new.is_empty() && next.new.is_empty() && beside
            }
            Kind::Other => false,
        }
    }

    fn join(&mut self, next: Self, kind: Kind) {
        if kind == Kind::Typing {
            self.new += &next.new;
        } else if next.at == self.at {
            self.old += &next.old;
        } else {
            self.old.insert_str(0, &next.old);
            self.at = next.at;
        }
    }
}

/// The first place of `what` in `text`, and how long it is there.
pub fn find_in(text: &str, what: &str, exact: bool) -> Option<(usize, usize)> {
    if exact || what.is_empty() {
        return text.find(what).filter(|_| !what.is_empty()).map(|at| (at, what.len()));
    }
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let first = what.chars().next()?;
    text.char_indices().filter(|(_, c)| same(*c, first)).find_map(|(at, _)| {
        let mut rest = text[at..].chars();
        let long = what.chars().try_fold(0, |long, wanted| rest.next().filter(|c| same(*c, wanted)).map(|c| long + c.len_utf8()))?;
        Some((at, long))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: (Pos, Pos) = (Pos::new(0, 0), Pos::new(0, 0));

    #[test]
    fn text_comes_out_as_it_went_in() {
        for text in ["", "one", "a\r\nb\nc\rd", "\n", "\r\n\r\n", "\r\r\n\n", "ends\n", "ü\n日本\n\u{1F600}"] {
            let document = Document::new(text);
            assert_eq!(document.text(), text);
            assert!(document.is_saved() && document.lines.last().unwrap().end == End::None);
        }
        assert_eq!(Document::new("a\nb\nc\r\n").end, End::Lf);
        assert_eq!(Document::new("a").end, End::CrLf);
    }

    #[test]
    fn typing_is_taken_back_word_by_word() {
        let mut document = Document::new("");
        let mut at = Pos::default();
        for letter in "two words".chars() {
            at = document.replace(at, at, letter.encode_utf8(&mut [0; 4]), Kind::Typing, (at, at));
        }
        assert_eq!(document.past.len(), 2);
        assert_eq!(document.undo(), Some((Pos::new(0, 3), Pos::new(0, 3))));
        assert_eq!(document.text(), "two");
        document.undo();
        assert!(document.is_empty() && document.is_saved() && document.undo().is_none());
        document.redo();
        assert_eq!(document.redo(), Some((Pos::new(0, 9), Pos::new(0, 9))));
        assert_eq!(document.text(), "two words");
    }

    #[test]
    fn saving_in_the_middle_of_a_word_is_remembered() {
        let mut document = Document::new("");
        let at = document.replace(Pos::default(), Pos::default(), "a", Kind::Typing, START);
        document.saved();
        let at = document.replace(at, at, "b", Kind::Typing, (at, at));
        assert!(!document.is_saved());
        document.undo();
        assert!(document.is_saved() && document.text() == "a");
        document.undo();
        assert!(!document.is_saved());
        assert_eq!(at, Pos::new(0, 2));
    }

    #[test]
    fn erasing_in_both_directions_is_one_step_each() {
        let mut document = Document::new("abc\ndef");
        for at in [2, 1] {
            document.replace(Pos::new(0, at), Pos::new(0, at + 1), "", Kind::Erasing, START);
        }
        assert_eq!(document.text(), "a\ndef");
        document.pause();
        document.replace(Pos::new(0, 1), Pos::new(1, 0), "", Kind::Erasing, START);
        document.replace(Pos::new(0, 1), Pos::new(0, 2), "", Kind::Erasing, START);
        assert_eq!(document.text(), "aef");
        document.undo();
        assert_eq!(document.text(), "a\ndef");
        document.undo();
        assert_eq!(document.text(), "abc\ndef");
    }

    #[test]
    fn finding_ignores_capitals_and_replacing_all_is_one_step() {
        let mut document = Document::new("Tea tea\nÄRGER ärger TEA");
        let found = document.find("tea", false);
        assert_eq!(found, [Pos::new(0, 0), Pos::new(0, 4), Pos::new(1, 14)]);
        assert_eq!(document.find("ärger", false).len(), 2);
        assert_eq!(document.find("Tea", true), [Pos::new(0, 0)]);
        assert!(document.find("", false).is_empty());
        document.replace_all(&found, |_| 3, "coffee", START);
        assert_eq!(document.text(), "coffee coffee\nÄRGER ärger coffee");
        document.undo();
        assert_eq!(document.text(), "Tea tea\nÄRGER ärger TEA");
        document.redo();
        assert_eq!(document.text(), "coffee coffee\nÄRGER ärger coffee");
    }

    #[test]
    fn other_line_endings_survive_going_back() {
        let mut document = Document::new("a\r\nb");
        document.replace(Pos::new(0, 1), Pos::new(1, 0), "", Kind::Other, START);
        document.end_with(End::Lf);
        document.undo();
        assert_eq!(document.text(), "a\nb");
        assert_eq!(document.native("x\r\ny\rz"), "x\ny\nz");
    }

    /// Thousands of random changes, checked against a plain string, then all taken back and done again.
    #[test]
    fn random_changes_agree_with_a_plain_string() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut dice = |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 20) as usize % sides
        };
        let start = "one\ntwo ünï\n\nfour";
        let (mut document, mut plain) = (Document::new(start), start.to_string());
        let offset = |document: &Document, pos: Pos| document.slice(Pos::default(), pos).len();
        for _ in 0..3000 {
            let line = |dice: &mut dyn FnMut(usize) -> usize, document: &Document| {
                let line = dice(document.lines.len());
                document.valid(Pos::new(line, dice(document.lines[line].text.len() + 1)))
            };
            let (a, b) = (line(&mut dice, &document), line(&mut dice, &document));
            let (from, to) = (a.min(b), if dice(3) == 0 { a.max(b) } else { a.min(b) });
            let new = ["x", "", "\n", "é", "long\npiece\n", " "][dice(6)];
            plain.replace_range(offset(&document, from)..offset(&document, to), new);
            let end = document.replace(from, to, new, [Kind::Typing, Kind::Erasing, Kind::Other][dice(3)], (a, b));
            assert_eq!(end, document.valid(end));
            if dice(20) == 0 {
                assert_eq!(document.text(), plain);
            }
        }
        while document.undo().is_some() {}
        assert_eq!(document.text(), start);
        while document.redo().is_some() {}
        assert_eq!(document.text(), plain);
    }
}
