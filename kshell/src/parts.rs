//! Parts of the bar that came later get a place in settings from before, once. Whoever takes one out keeps it out.

use kit::settings::{change, folder, Settings};

const SIDES: [&str; 3] = ["left", "center", "right"];
/// Each with the side it goes to, and the part that it goes in front of.
#[cfg(windows)]
const LATER: [(&str, &str, &str); 1] = [("battery", "right", "volume")];
#[cfg(not(windows))]
const LATER: [(&str, &str, &str); 2] = [("battery", "right", "volume"), ("workspaces", "left", "search")];

pub fn add_later_ones() {
    let file = folder().join("bar parts.txt");
    let known = std::fs::read_to_string(&file).unwrap_or_default();
    let new: Vec<_> = LATER.into_iter().filter(|(part, ..)| !known.lines().any(|line| line == *part)).collect();
    if new.is_empty() {
        return;
    }
    for (part, side, next) in new {
        let settings = Settings::load();
        if SIDES.iter().all(|side| !settings.words(side).contains(&part.to_string())) {
            change(side, &with(settings.words(side), part, next));
        }
    }
    let _ = std::fs::write(file, LATER.map(|(part, ..)| format!("{part}\n")).concat());
}

fn with(mut words: Vec<String>, part: &str, next: &str) -> String {
    let at = words.iter().position(|word| word == next).unwrap_or(words.len());
    words.insert(at, part.into());
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_part_goes_in_front_of_its_neighbour() {
        let words = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(with(words("media volume power"), "battery", "volume"), "media battery volume power");
        assert_eq!(with(words("clock cpu"), "battery", "volume"), "clock cpu battery");
        assert_eq!(with(Vec::new(), "battery", "volume"), "battery");
    }
}
