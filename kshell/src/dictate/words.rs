//! How what was heard is joined to a text.

/// How a phrase wants to stand between others, as the speech recognition says it.
pub const TWO_SPACES_AFTER: u8 = 4;
pub const NO_SPACE_BEFORE: u8 = 8;
pub const SPACE_AFTER: u8 = 2;

/// Where the text stands: whether a sentence begins, and whether a space is still missing.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    is_fresh: bool,
    owes_space: bool,
}

impl Default for Flow {
    fn default() -> Self {
        Self { is_fresh: true, owes_space: false }
    }
}

impl Flow {
    /// What to write for a phrase.
    pub fn next(&mut self, phrase: &str, marks: u8) -> String {
        let phrase = phrase.replace("\r\n", "\n").replace('\r', "\n");
        let mut written = String::new();
        if self.owes_space && marks & NO_SPACE_BEFORE == 0 && !phrase.starts_with(char::is_whitespace) {
            written.push(' ');
        }
        for letter in phrase.chars() {
            if self.is_fresh && letter.is_alphanumeric() {
                written.extend(letter.to_uppercase());
                self.is_fresh = false;
            } else {
                written.push(letter);
            }
        }
        if let Some(last) = phrase.trim_end_matches(' ').chars().next_back() {
            self.is_fresh |= matches!(last, '.' | '?' | '!' | '\n');
            self.owes_space = marks & (SPACE_AFTER | TWO_SPACES_AFTER) != 0 && !phrase.ends_with(char::is_whitespace);
        }
        written
    }
}

/// The end of a text, from a word that still has room. `wide` measures.
pub fn tail(text: &str, room: f32, mut wide: impl FnMut(&str) -> f32) -> String {
    if wide(text) <= room {
        return text.to_string();
    }
    let starts = text.char_indices().filter(|(_, letter)| *letter == ' ').map(|(at, _)| at + 1);
    starts.map(|at| format!("…{}", &text[at..])).find(|part| wide(part) <= room).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_begin_large_and_words_are_apart() {
        let mut flow = Flow::default();
        assert_eq!(flow.next("hello there", SPACE_AFTER), "Hello there");
        assert_eq!(flow.next("how are you", SPACE_AFTER), " how are you");
        assert_eq!(flow.next("?", SPACE_AFTER | NO_SPACE_BEFORE), "?");
        assert_eq!(flow.next("i am fine", SPACE_AFTER), " I am fine");
    }

    #[test]
    fn a_new_line_needs_no_space() {
        let mut flow = Flow::default();
        flow.next("dear all", SPACE_AFTER);
        assert_eq!(flow.next("\r\n", NO_SPACE_BEFORE), "\n");
        assert_eq!(flow.next("the meeting", SPACE_AFTER), "The meeting");
    }

    #[test]
    fn a_mark_before_the_first_word_leaves_it_large() {
        assert_eq!(Flow::default().next("\"hello", SPACE_AFTER), "\"Hello");
    }

    #[test]
    fn nothing_changes_nothing() {
        let mut flow = Flow::default();
        flow.next("one", SPACE_AFTER);
        assert_eq!((flow.next("", 0).trim(), flow), ("", Flow { is_fresh: false, owes_space: true }));
    }

    #[test]
    fn the_end_is_what_stays_in_sight() {
        let wide = |text: &str| text.chars().count() as f32;
        assert_eq!(tail("one two three", 13.0, wide), "one two three");
        assert_eq!(tail("one two three", 10.0, wide), "…two three");
        assert_eq!(tail("one two three", 3.0, wide), "");
    }
}
