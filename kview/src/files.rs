//! Which files are pictures, and which one is meant.

use std::path::{Path, PathBuf};

/// The file that a word on the command line means. Other programs may send a link, such as
/// `ms-photos:viewer?fileName=C%3A%5Ca.png`.
pub fn linked(word: &str) -> Option<PathBuf> {
    if !word.to_lowercase().starts_with("ms-photos:") {
        return std::path::absolute(word).ok();
    }
    let (_, wishes) = word.split_once('?')?;
    let file = wishes.split('&').find_map(|wish| wish.split_once('=').filter(|(name, _)| name.eq_ignore_ascii_case("fileName")))?.1;
    let mut bytes = Vec::with_capacity(file.len());
    let mut rest = file.bytes();
    while let Some(byte) = rest.next() {
        let hex = |rest: &mut std::str::Bytes| u8::from_str_radix(&String::from_utf8(vec![rest.next()?, rest.next()?]).ok()?, 16).ok();
        bytes.push(if byte == b'%' { hex(&mut rest)? } else { byte });
    }
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
}

pub fn is_picture(path: &Path) -> bool {
    let kind = format!("*.{}", path.extension().unwrap_or_default().to_string_lossy().to_lowercase());
    kpaint::files::READABLE.split(';').any(|known| known == kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_their_file() {
        let usual = std::env::temp_dir().join("a b.png");
        assert_eq!(linked("ms-photos:viewer?source=x&fileName=C%3A%5CMy%20pictures%5C%C3%A4.png"), Some(PathBuf::from(r"C:\My pictures\ä.png")));
        assert_eq!((linked("ms-photos:"), linked("ms-photos:viewer?fileName=%4")), (None, None));
        assert_eq!(linked(&usual.to_string_lossy()), Some(usual));
    }
}
