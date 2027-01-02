//! Reading and writing text files as they are, and keeping unsaved text safe.

use crate::document::Document;
use kit::old;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Code {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// The letters of older programs, which depend on the country.
    Ansi,
}

pub const CODES: [(Code, &str); 5] =
    [(Code::Utf8, "UTF-8"), (Code::Utf8Bom, "UTF-8 with BOM"), (Code::Utf16Le, "UTF-16"), (Code::Utf16Be, "UTF-16 BE"), (Code::Ansi, "ANSI")];

impl Code {
    pub fn name(self) -> &'static str {
        CODES.iter().find(|(code, _)| *code == self).map_or("", |(_, name)| name)
    }
}

/// The text in `bytes` and how it is written. Files that are no text come out as ANSI.
pub fn decode(bytes: &[u8]) -> (String, Code) {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| read([pair[0], pair[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] if std::str::from_utf8(rest).is_ok() => (String::from_utf8_lossy(rest).into_owned(), Code::Utf8Bom),
        [0xFF, 0xFE, rest @ ..] => (wide(rest, u16::from_le_bytes), Code::Utf16Le),
        [0xFE, 0xFF, rest @ ..] => (wide(rest, u16::from_be_bytes), Code::Utf16Be),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => (text.into(), Code::Utf8),
            Err(_) => (old::read(old::usual(), bytes).unwrap_or_else(|| String::from_utf8_lossy(bytes).into_owned()), Code::Ansi),
        },
    }
}

/// None if the older letters cannot write this text.
pub fn encode(text: &str, code: Code) -> Option<Vec<u8>> {
    let wide = |mark: [u8; 2], write: fn(u16) -> [u8; 2]| mark.into_iter().chain(text.encode_utf16().flat_map(write)).collect();
    Some(match code {
        Code::Utf8 => text.into(),
        Code::Utf8Bom => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        Code::Utf16Le => wide([0xFF, 0xFE], u16::to_le_bytes),
        Code::Utf16Be => wide([0xFE, 0xFF], u16::to_be_bytes),
        Code::Ansi => return old::write(old::usual(), text),
    })
}

pub fn changed(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|about| about.modified()).ok()
}

/// Text that is not saved yet, kept in a file of its own until it is. The file stays open, so other
/// Notepads can tell it from one that was left behind by a crash or a restart of the PC.
pub struct Draft {
    path: PathBuf,
    file: Option<std::fs::File>,
}

/// What a draft remembers besides the text.
pub struct Kept {
    pub text: String,
    pub path: Option<PathBuf>,
    pub code: Code,
}

fn folder() -> PathBuf {
    kit::settings::folder().join("notes")
}

/// Opens a draft so that others can still read it, but not hold it as well.
#[cfg(windows)]
fn hold(path: &Path, is_new: bool) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
    std::fs::OpenOptions::new().write(true).create(is_new).truncate(is_new).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(path)
}

#[cfg(not(windows))]
fn hold(path: &Path, is_new: bool) -> std::io::Result<std::fs::File> {
    let file = std::fs::OpenOptions::new().write(true).create(is_new).truncate(is_new).open(path)?;
    file.try_lock()?;
    Ok(file)
}

impl Draft {
    pub fn new() -> Self {
        let moment = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
        Self { path: folder().join(format!("{moment}-{}.txt", std::process::id())), file: None }
    }

    /// The first line says where the text belongs and how it is written.
    pub fn keep(&mut self, document: &Document, path: Option<&Path>, code: Code) -> std::io::Result<()> {
        use std::io::Seek;
        std::fs::create_dir_all(folder())?;
        let mut file = match self.file.take() {
            Some(file) => file,
            None => hold(&self.path, true)?,
        };
        let place = path.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
        let text = format!("{}\t{place}\n{}", code.name(), document.text());
        file.rewind()?;
        file.write_all(text.as_bytes())?;
        file.set_len(text.len() as u64)?;
        self.file = Some(file);
        Ok(())
    }

    pub fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    /// Takes over a draft that nobody holds any more.
    pub fn adopt(path: &Path) -> Option<(Self, Kept)> {
        let file = hold(path, false).ok()?;
        let text = std::fs::read_to_string(path).ok()?;
        let (head, text) = text.split_once('\n')?;
        let (code, place) = head.split_once('\t')?;
        let code = CODES.iter().find(|(_, name)| *name == code).map_or(Code::Utf8, |(code, _)| *code);
        let kept = Kept { text: text.into(), path: (!place.is_empty()).then(|| place.into()), code };
        Some((Self { path: path.into(), file: Some(file) }, kept))
    }
}

/// Drafts nobody holds, the newest first.
pub fn left_behind() -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|entry| entry.path());
    let free = |path: &PathBuf| hold(path, false).is_ok();
    let mut drafts: Vec<PathBuf> = files.filter(free).collect();
    drafts.sort_by_key(|path| std::cmp::Reverse(changed(path)));
    drafts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_are_written_back_byte_for_byte() {
        let plain = "Grüße\r\n日本\n".as_bytes().to_vec();
        let ansi = b"Gr\xFC\xDFe\r\nna\xEFve \x80".to_vec();
        let wide: Vec<u8> = [0xFF, 0xFE].into_iter().chain("Hé\u{1F600}\r\n".encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let big: Vec<u8> = [0xFE, 0xFF].into_iter().chain("Hé\r\n".encode_utf16().flat_map(u16::to_be_bytes)).collect();
        let marked = [&[0xEF, 0xBB, 0xBF], &plain[..]].concat();
        for (bytes, code) in [(plain, Code::Utf8), (marked, Code::Utf8Bom), (ansi, Code::Ansi), (wide, Code::Utf16Le), (big, Code::Utf16Be), (vec![], Code::Utf8)] {
            let (text, found) = decode(&bytes);
            assert_eq!(found, code);
            assert_eq!(encode(&Document::new(&text).text(), code).unwrap(), bytes, "{code:?}");
        }
        assert!(encode("日本", Code::Ansi).is_none() && encode("", Code::Ansi).is_some());
    }

    #[test]
    fn a_draft_is_only_found_once_its_owner_is_gone() {
        let _ = std::fs::create_dir_all(folder());
        let mut draft = Draft::new();
        let place = PathBuf::from("C:\\some folder\\ü.txt");
        draft.keep(&Document::new("a much longer first text"), Some(&place), Code::Utf16Le).unwrap();
        draft.keep(&Document::new("short\r\ntext"), Some(&place), Code::Utf16Le).unwrap();
        let path = draft.path.clone();
        assert!(!left_behind().contains(&path) && Draft::adopt(&path).is_none());
        drop(draft);
        assert!(left_behind().contains(&path));
        let (mut draft, kept) = Draft::adopt(&path).unwrap();
        assert_eq!((kept.text.as_str(), kept.path, kept.code), ("short\r\ntext", Some(place), Code::Utf16Le));
        assert!(!left_behind().contains(&path));
        draft.drop();
        assert!(!path.exists());
    }
}
