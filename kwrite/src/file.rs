//! Documents from files and into files, and drafts of what is not saved yet.

use crate::model::{Block, Document, Line, Look, Sheet};
use crate::{docx, odt, rtf};
use std::fs::OpenOptions;
use std::io::{Error, Result, Seek, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IPAPERSIZE, LOCALE_RETURN_NUMBER};
use windows::Win32::Storage::FileSystem::{ReplaceFileW, FILE_SHARE_DELETE, FILE_SHARE_READ, REPLACE_FILE_FLAGS};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Word,
    Rich,
    Plain,
}

/// The kinds that can be written, what they are called, and their files.
pub const KINDS: [(Kind, &str, &str); 3] = [(Kind::Word, "Word document", "*.docx"), (Kind::Rich, "Rich text", "*.rtf"), (Kind::Plain, "Only the text", "*.txt")];
pub const READABLE: &str = "*.docx;*.rtf;*.odt;*.docm;*.dotx;*.dotm;*.ott;*.txt";
/// Windows' editor would take minutes for more.
const BIGGEST: u64 = 256 << 20;

fn ending(path: &Path) -> String {
    path.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

impl Kind {
    /// How a file with this name is written. Templates, files with programs in them and LibreOffice's are only read.
    pub fn of(path: &Path) -> Option<Self> {
        let pattern = format!("*.{}", ending(path));
        KINDS.iter().find(|(.., files)| *files == pattern).map(|(kind, ..)| *kind)
    }

    pub fn ending(self) -> &'static str {
        KINDS.iter().find(|(kind, ..)| *kind == self).map_or("", |(.., files)| &files[1..])
    }
}

pub enum Paper {
    Document(Document),
    /// As it is in the file, because Windows' editor understands more of it than Write does.
    Rich(Vec<u8>, Sheet),
}

pub fn read(path: &Path) -> Result<Paper> {
    let about = std::fs::metadata(path)?;
    if about.is_dir() {
        return Err(Error::other("it is a folder"));
    }
    if about.len() > BIGGEST {
        return Err(Error::other("it is too big"));
    }
    understand(std::fs::read(path)?, &ending(path)).map_err(Error::other)
}

/// Goes by what a file is and not by what it is called, because people rename them.
fn understand(bytes: Vec<u8>, ending: &str) -> std::result::Result<Paper, &'static str> {
    let paper = match &bytes[..] {
        // Word up to 2003 kept everything in files like these, and later ones keep what has a password in them.
        [0xD0, 0xCF, 0x11, 0xE0, ..] => return Err("it has a password or was made by a Word from before 2007"),
        [b'P', b'K', 3, 4, ..] if ending.starts_with('o') => odt::read(&bytes).or_else(|| docx::read(&bytes)).map(Paper::Document),
        [b'P', b'K', 3, 4, ..] => docx::read(&bytes).or_else(|| odt::read(&bytes)).map(Paper::Document),
        [b'{', b'\\', b'r', b't', b'f', ..] => {
            let sheet = rtf::read(&bytes).sheet;
            Some(Paper::Rich(bytes, sheet))
        }
        _ => Some(Paper::Document(plain(&kit::paper::text_of(&bytes)))),
    };
    paper.ok_or("it is damaged, or not what its name says")
}

/// The paper that is usual where the user lives.
pub fn usual_sheet() -> Sheet {
    const LETTER: u32 = 1;
    let mut paper = [0u16; 2];
    let _ = unsafe { GetLocaleInfoEx(None, LOCALE_IPAPERSIZE | LOCALE_RETURN_NUMBER, Some(&mut paper)) };
    let usual = Sheet::default();
    if paper[0] as u32 == LETTER { Sheet { w: 12240, h: 15840, ..usual } } else { usual }
}

/// A document from text that says nothing about how it looks.
pub fn plain(text: &str) -> Document {
    let mut document = Document { sheet: usual_sheet(), ..Document::default() };
    for row in text.lines() {
        let mut line = Line::default();
        line.write(row, &Look::default());
        document.blocks.push(Block::Line(line));
    }
    document
}

/// Puts a file in the place of another only once it is whole.
pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let near = path.with_file_name(format!("~{}.tmp", kit::paper::name_of(path)));
    let written = std::fs::write(&near, bytes).and_then(|()| {
        if !path.exists() {
            return std::fs::rename(&near, path);
        }
        let (to, from) = (HSTRING::from(path), HSTRING::from(near.as_path()));
        unsafe { ReplaceFileW(&to, &from, PCWSTR::null(), REPLACE_FILE_FLAGS(0), None, None) }.map_err(Error::from)
    });
    if written.is_ok() {
        return Ok(());
    }
    let _ = std::fs::remove_file(&near);
    // Some places allow no second file, or no change of names.
    let mut file = OpenOptions::new().write(true).create(true).truncate(false).open(path)?;
    file.write_all(bytes)?;
    file.set_len(bytes.len() as u64)
}

pub fn changed(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|about| about.modified()).ok()
}

/// What is not saved yet, kept for when the PC goes off. Its first line says which file it belongs to.
#[derive(Default)]
pub struct Draft {
    held: Option<(PathBuf, std::fs::File)>,
}

fn folder() -> PathBuf {
    kit::settings::folder().join("write")
}

fn hold(path: &Path, is_new: bool) -> Result<std::fs::File> {
    OpenOptions::new().write(true).create(is_new).truncate(false).share_mode((FILE_SHARE_READ | FILE_SHARE_DELETE).0).open(path)
}

impl Draft {
    pub fn keep(&mut self, rich: &[u8], place: Option<&Path>) -> Result<()> {
        if self.held.is_none() {
            let moment = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
            let path = folder().join(format!("{moment}-{}.rtf", std::process::id()));
            std::fs::create_dir_all(folder())?;
            self.held = Some((path.clone(), hold(&path, true)?));
        }
        let Some((_, file)) = &mut self.held else { return Ok(()) };
        let place = place.map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
        let bytes = [place.as_bytes(), b"\n", rich].concat();
        file.rewind()?;
        file.write_all(&bytes)?;
        file.set_len(bytes.len() as u64)
    }

    pub fn drop(&mut self) {
        if let Some((path, file)) = self.held.take() {
            drop(file);
            let _ = std::fs::remove_file(path);
        }
    }

    /// Takes over a draft that nobody holds any more, with the file it belongs to.
    pub fn adopt(path: &Path) -> Option<(Self, Vec<u8>, Option<PathBuf>)> {
        let file = hold(path, false).ok()?;
        let bytes = std::fs::read(path).ok()?;
        let end = bytes.iter().position(|byte| *byte == b'\n')?;
        let place = String::from_utf8_lossy(&bytes[..end]).into_owned();
        Some((Self { held: Some((path.into(), file)) }, bytes[end + 1..].to_vec(), (!place.is_empty()).then(|| place.into())))
    }
}

/// Drafts nobody holds, the newest first.
pub fn left_behind() -> Vec<PathBuf> {
    let files = std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut drafts: Vec<PathBuf> = files.filter(|path| OpenOptions::new().write(true).open(path).is_ok()).collect();
    drafts.sort_by_key(|path| std::cmp::Reverse(changed(path)));
    drafts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder_for(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kwrite {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_kinds_that_are_written_are_saved_over() {
        let of = |name: &str| Kind::of(Path::new(name));
        assert_eq!([of("a.DOCX"), of("a.rtf"), of("a.txt")], [Some(Kind::Word), Some(Kind::Rich), Some(Kind::Plain)]);
        assert_eq!([of("a.docm"), of("a.odt"), of("a"), of("docx")], [None; 4]);
        assert_eq!(Kind::Word.ending(), ".docx");
    }

    #[test]
    fn files_are_what_they_are_and_not_what_they_are_called() {
        let word = docx::write(&plain("Hello\nyou"));
        let text = |paper: std::result::Result<Paper, &str>| match paper {
            Ok(Paper::Document(document)) => document.blocks.iter().map(|block| if let Block::Line(line) = block { line.text() } else { String::new() }).collect::<Vec<_>>().join("/"),
            Ok(Paper::Rich(..)) => "rich".into(),
            Err(reason) => reason.into(),
        };
        for ending in ["docx", "odt", "txt"] {
            assert_eq!(text(understand(word.clone(), ending)), "Hello/you");
        }
        assert_eq!(text(understand(br"{\rtf1 Hello}".to_vec(), "docx")), "rich");
        assert_eq!(text(understand(b"Gr\xFC\r\n\r\nend".to_vec(), "txt")).matches('/').count(), 2);
        assert_eq!(text(understand(vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1], "docx")), "it has a password or was made by a Word from before 2007");
        assert_eq!(text(understand(b"PK\x03\x04 broken".to_vec(), "docx")), "it is damaged, or not what its name says");
    }

    #[test]
    fn a_file_is_replaced_as_a_whole() {
        let folder = folder_for("write");
        let path = folder.join("a letter.docx");
        write(&path, b"a long first one").unwrap();
        write(&path, b"short").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"short");
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing stays beside it");
        assert!(write(&folder.join("no such folder").join("a.docx"), b"x").is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_draft_is_only_found_once_its_owner_is_gone() {
        let (mut draft, place) = (Draft::default(), PathBuf::from("C:\\some folder\\ü.docx"));
        draft.keep(b"a much longer first text", Some(&place)).unwrap();
        draft.keep(b"short\ntext", Some(&place)).unwrap();
        let path = draft.held.as_ref().unwrap().0.clone();
        assert!(!left_behind().contains(&path) && Draft::adopt(&path).is_none());
        drop(draft);
        assert!(left_behind().contains(&path));
        let (mut draft, rich, of) = Draft::adopt(&path).unwrap();
        assert_eq!((&rich[..], of), (&b"short\ntext"[..], Some(place)));
        assert!(!left_behind().contains(&path));
        draft.drop();
        assert!(!path.exists());
    }
}
