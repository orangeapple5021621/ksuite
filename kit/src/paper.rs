//! What the programs that show files have in common.

use crate::Win;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetPropW, SetPropW};

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// Why a file could not be read or written, as the end of a sentence.
pub fn why(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "Windows does not allow it".into(),
        std::io::ErrorKind::NotFound => "that place does not exist".into(),
        std::io::ErrorKind::StorageFull => "the disk is full".into(),
        _ => error.to_string(),
    }
}

fn number_of(path: &Path) -> usize {
    let mut hasher = DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    hasher.finish() as usize | 1
}

/// Writes on a window which file it shows. `mark` is the program's own word for that.
pub fn shows(win: Win, mark: PCWSTR, path: Option<&Path>) {
    let _ = unsafe { SetPropW(win.hwnd, mark, Some(HANDLE(path.map_or(0, number_of) as *mut _))) };
}

/// Brings a window to the front that shows this file already.
pub fn go_to(mark: PCWSTR, path: &Path) -> bool {
    let (number, mut last) = (number_of(path), None);
    while let Ok(window) = unsafe { FindWindowExW(None, last, w!("ksuite"), None) } {
        if unsafe { GetPropW(window, mark) }.0 as usize == number {
            crate::window::switch_to(window);
            return true;
        }
        last = Some(window);
    }
    false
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
    let mut units = vec![0; bytes.len() + 1];
    let length = unsafe { MultiByteToWideChar(CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units[..length.max(0) as usize])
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
    fn a_file_has_one_number_however_it_is_written() {
        assert_eq!(number_of(Path::new(r"C:\A\b.txt")), number_of(Path::new(r"c:\a\B.TXT")));
        assert_ne!(number_of(Path::new(r"C:\a.txt")), number_of(Path::new(r"C:\b.txt")));
    }
}
