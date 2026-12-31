//! Characters that somebody drew. Each is a picture named after its number and what it is called, as in `E000 cat.png`.

use std::path::PathBuf;

/// Unicode leaves these to everybody. Windows' own icons begin behind them.
pub const FIRST: u32 = 0xE000;
pub const LAST: u32 = 0xE6FF;

pub struct Character {
    pub letter: char,
    pub name: String,
    pub picture: PathBuf,
}

pub fn folder() -> PathBuf {
    crate::settings::folder().join("characters")
}

/// All of them, by their number.
pub fn characters() -> Vec<Character> {
    let mut all: Vec<Character> = std::fs::read_dir(folder()).into_iter().flatten().flatten().filter_map(|file| {
        let name = file.file_name().to_string_lossy().into_owned();
        let (letter, name) = understood(&name)?;
        Some(Character { letter, name, picture: file.path() })
    }).collect();
    all.sort_by_key(|one| one.letter);
    all
}

fn understood(file: &str) -> Option<(char, String)> {
    let (number, name) = file.strip_suffix(".png")?.split_at_checked(4)?;
    let number = u32::from_str_radix(number, 16).ok().filter(|number| (FIRST..=LAST).contains(number))?;
    Some((char::from_u32(number)?, name.trim().to_string()))
}

pub fn file_name(letter: char, name: &str) -> String {
    format!("{:04X} {name}", letter as u32).trim().to_string() + ".png"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_files_are_understood_again() {
        for (letter, name) in [('\u{E000}', "cat"), ('\u{E6FF}', "")] {
            assert_eq!(understood(&file_name(letter, name)), Some((letter, name.to_string())));
        }
        assert_eq!((understood("0041 a.png"), understood("E000.bmp"), understood("\u{e4}\u{e4}\u{e4}.png")), (None, None, None));
    }
}
