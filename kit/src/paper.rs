//! What the programs that show files have in common.

#[cfg(not(windows))]
pub use crate::linux::signs::{go_to, shows};
use crate::old;
#[cfg(windows)]
pub use crate::signs::{go_to, shows};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

/// Whether people use Letter where they say they are, and not A4.
#[cfg(not(windows))]
pub fn is_letter_country() -> bool {
    let place = ["LC_ALL", "LC_PAPER", "LANG"].iter().filter_map(|name| std::env::var(name).ok()).find(|place| !place.is_empty()).unwrap_or_default();
    ["_US", "_CA", "_MX", "_PH", "_CO", "_VE", "_CL", "_GT", "_CR", "_PR"].iter().any(|land| place.contains(land))
}

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Why a file could not be read or written, as the end of a sentence.
pub fn why(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => if cfg!(windows) { "Windows does not allow it" } else { "it is not allowed" }.into(),
        std::io::ErrorKind::NotFound => "that place does not exist".into(),
        std::io::ErrorKind::StorageFull => "the disk is full".into(),
        _ => error.to_string(),
    }
}

pub(crate) fn number_of(path: &Path) -> usize {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    hasher.finish() as usize | 1
}

/// The text of a file, in whichever way it is written.
pub fn text_of(bytes: &[u8]) -> String {
    let pairs = |bytes: &[u8], how: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|pair| how([pair[0], pair[1]])).collect::<Vec<_>>());
    match bytes {
        [0xFF, 0xFE, rest @ ..] => pairs(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => pairs(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => std::str::from_utf8(bytes).map_or_else(|_| old_text(bytes), String::from),
    }
}

/// Text in the letters that programs used before Unicode.
fn old_text(bytes: &[u8]) -> String {
    old::read(old::usual(), bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_of_writing_is_read() {
        let units: Vec<u16> = "Grüße".encode_utf16().collect();
        let small: Vec<u8> = [0xFF, 0xFE].into_iter().chain(units.iter().flat_map(|unit| unit.to_le_bytes())).collect();
        let big: Vec<u8> = [0xFE, 0xFF].into_iter().chain(units.iter().flat_map(|unit| unit.to_be_bytes())).collect();
        for bytes in [&small[..], &big, "Grüße".as_bytes(), "\u{FEFF}Grüße".as_bytes()] {
            assert_eq!(text_of(bytes), "Grüße");
        }
        assert_eq!(text_of(b"Gr\xFC").chars().count(), 3);
    }

    #[test]
    fn old_letters_go_both_ways() {
        assert_eq!(old::read(old::WESTERN, b"Gr\xFC\xDFe \x80").as_deref(), Some("Grüße €"));
        assert_eq!(old::read(932, b"\x93\xFA\x96\x7B").as_deref(), Some("日本"));
        assert_eq!(old::write(1251, "мир"), Some(b"\xEC\xE8\xF0".to_vec()));
        assert_eq!((old::write(old::WESTERN, "日"), old::write(old::WESTERN, "")), (None, Some(Vec::new())));
        assert_eq!((old::of_language(0x0419), old::of_language(0x0409), old::of_language(0x0404)), (1251, 1252, 950));
    }

    #[test]
    fn a_file_has_one_number_however_it_is_written() {
        assert_eq!(number_of(Path::new(r"C:\A\b.txt")), number_of(Path::new(r"c:\a\B.TXT")));
        assert_ne!(number_of(Path::new(r"C:\a.txt")), number_of(Path::new(r"C:\b.txt")));
    }
}
