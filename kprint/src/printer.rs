//! What can be chosen about printing, and what a printer can do.

/// Papers that people have at home, by their numbers in Windows.
pub const USUAL: [i16; 9] = [9, 1, 5, 8, 11, 3, 7, 27, 20];

#[derive(Clone, PartialEq, Debug)]
pub struct Choices {
    /// Empty for the usual one.
    pub printer: String,
    pub copies: u32,
    /// Empty for all of them.
    pub pages: String,
    pub paper: Option<i16>,
    /// Nobody has said, so it follows what is printed.
    pub sideways: Option<bool>,
    pub colour: bool,
    pub both_sides: bool,
    pub size: Size,
    pub numbers: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Fit,
    Fill,
    Real,
}

impl Default for Choices {
    fn default() -> Self {
        Self { printer: String::new(), copies: 1, pages: String::new(), paper: None, sideways: None, colour: true, both_sides: false, size: Size::Fit, numbers: true }
    }
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Abilities {
    pub name: String,
    /// Numbers and names of its papers, and the one it takes by itself.
    pub papers: Vec<(i16, String)>,
    pub paper: i16,
    pub colour: bool,
    pub both_sides: bool,
    /// It makes a file of this kind instead of using paper.
    pub makes: Option<&'static str>,
}

/// Which pages somebody means by `1-3, 5`, counted from 0. Nothing if it makes no sense.
pub fn chosen(text: &str, count: usize) -> Option<Vec<usize>> {
    let text = text.trim().trim_end_matches(',');
    if text.is_empty() {
        return Some((0..count).collect());
    }
    let mut pages = Vec::new();
    for part in text.split([',', ';']).map(str::trim) {
        let (from, to) = match part.split_once(['-', '\u{2013}']) {
            Some((from, "")) => (from.trim(), None),
            Some((from, to)) => (from.trim(), Some(to.trim())),
            None => (part, Some(part)),
        };
        let from: usize = if from.is_empty() { 1 } else { from.parse().ok()? };
        let to: usize = to.map_or(Some(count), |to| to.parse().ok())?.min(count);
        if from == 0 || from > to {
            return None;
        }
        pages.extend(from - 1..to);
    }
    Some(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_understood() {
        assert_eq!(chosen("", 3), Some(vec![0, 1, 2]));
        assert_eq!(chosen("1-2, 4", 5), Some(vec![0, 1, 3]));
        assert_eq!(chosen("3-", 4), Some(vec![2, 3]));
        assert_eq!((chosen("-2", 4), chosen("2,", 4)), (Some(vec![0, 1]), Some(vec![1])));
        assert_eq!(chosen("4-99", 5), Some(vec![3, 4]));
        assert!([chosen("0", 5), chosen("6", 5), chosen("3-2", 5), chosen("a", 5), chosen("1,,2", 5)].iter().all(Option::is_none));
    }
}
