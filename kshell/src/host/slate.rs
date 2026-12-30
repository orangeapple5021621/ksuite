//! What the guardian writes down for the bar: the icons of programs that run in the background, and what
//! those programs had to say.

use kit::Sprite;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Threading::*;

const NAME: PCWSTR = w!("Local\\ksuite tray");
const TURN: PCWSTR = w!("Local\\ksuite tray turn");
/// Only what is written takes memory.
const ROOM: usize = 4 << 20;
const PATIENCE: u32 = 500;

/// How a program wants to hear about its icon.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Line {
    pub window: isize,
    pub id: u32,
    pub message: u32,
    pub version: u32,
}

#[derive(Clone, PartialEq, Default)]
pub struct Icon {
    pub line: Line,
    /// Set by programs that name their icon by it instead of by window and number.
    pub guid: u128,
    pub is_hidden: bool,
    pub tip: String,
    pub picture: Option<Sprite>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Note {
    pub number: u32,
    pub arrived: u64,
    pub line: Line,
    pub title: String,
    pub text: String,
    pub is_silent: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Slate {
    pub icons: Vec<Icon>,
    pub notes: Vec<Note>,
}

/// The memory that both programs see. It lasts as long as the guardian does.
pub struct Shared {
    map: Owned<HANDLE>,
    turn: Owned<HANDLE>,
}

impl Shared {
    pub fn make() -> Result<Self> {
        unsafe {
            let map = Owned::new(CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, ROOM as u32, NAME)?);
            Ok(Self { map, turn: Owned::new(CreateMutexW(None, false, TURN)?) })
        }
    }

    fn find() -> Result<Self> {
        unsafe {
            let map = Owned::new(OpenFileMappingW(FILE_MAP_READ.0, false, NAME)?);
            Ok(Self { map, turn: Owned::new(CreateMutexW(None, false, TURN)?) })
        }
    }

    fn with<T>(&self, access: FILE_MAP, job: impl FnOnce(*mut u8) -> T) -> Option<T> {
        unsafe {
            let turn = WaitForSingleObject(*self.turn, PATIENCE);
            if turn == WAIT_TIMEOUT || turn == WAIT_FAILED {
                return None;
            }
            let view = MapViewOfFile(*self.map, access, 0, 0, ROOM);
            let result = (!view.Value.is_null()).then(|| job(view.Value.cast()));
            let _ = UnmapViewOfFile(view);
            let _ = ReleaseMutex(*self.turn);
            result
        }
    }

    pub fn write(&self, slate: &Slate) {
        let bytes = slate.to_bytes();
        if bytes.len() + 4 <= ROOM {
            self.with(FILE_MAP_WRITE, |to| unsafe {
                to.cast::<u32>().write(bytes.len() as u32);
                to.add(4).copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
            });
        }
    }
}

/// What the guardian wrote last. Empty while Explorer looks after the icons.
pub fn read() -> Slate {
    let bytes = Shared::find().ok().and_then(|shared| {
        shared.with(FILE_MAP_READ, |from| unsafe {
            let length = from.cast::<u32>().read() as usize;
            std::slice::from_raw_parts(from.add(4), length.min(ROOM - 4)).to_vec()
        })
    });
    bytes.and_then(|bytes| Slate::from_bytes(&bytes)).unwrap_or_default()
}

impl Slate {
    fn to_bytes(&self) -> Vec<u8> {
        let mut to = Vec::new();
        put(&mut to, self.icons.len() as u32);
        for icon in &self.icons {
            icon.line.put(&mut to);
            to.extend(icon.guid.to_le_bytes());
            put(&mut to, icon.is_hidden as u32);
            put_text(&mut to, &icon.tip);
            put(&mut to, icon.picture.as_ref().map_or(0, |picture| picture.size as u32));
            icon.picture.iter().flat_map(|picture| &picture.px).for_each(|p| put(&mut to, *p));
        }
        put(&mut to, self.notes.len() as u32);
        for note in &self.notes {
            put(&mut to, note.number);
            to.extend(note.arrived.to_le_bytes());
            note.line.put(&mut to);
            put_text(&mut to, &note.title);
            put_text(&mut to, &note.text);
            put(&mut to, note.is_silent as u32);
        }
        to
    }

    fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let mut from = Reader(bytes);
        let mut slate = Self::default();
        for _ in 0..from.number()? {
            let (line, guid) = (from.line()?, u128::from_le_bytes(from.take()?));
            let (is_hidden, tip, side) = (from.number()? != 0, from.text()?, from.number()? as usize);
            let px = (0..side * side).map(|_| from.number()).collect::<Option<Vec<u32>>>()?;
            slate.icons.push(Icon { line, guid, is_hidden, tip, picture: (side > 0).then(|| Sprite::new(side, px)) });
        }
        for _ in 0..from.number()? {
            let (number, arrived, line) = (from.number()?, u64::from_le_bytes(from.take()?), from.line()?);
            slate.notes.push(Note { number, arrived, line, title: from.text()?, text: from.text()?, is_silent: from.number()? != 0 });
        }
        Some(slate)
    }
}

impl Line {
    fn put(&self, to: &mut Vec<u8>) {
        to.extend((self.window as i64).to_le_bytes());
        [self.id, self.message, self.version].into_iter().for_each(|number| put(to, number));
    }
}

fn put(to: &mut Vec<u8>, number: u32) {
    to.extend(number.to_le_bytes());
}

fn put_text(to: &mut Vec<u8>, text: &str) {
    put(to, text.len() as u32);
    to.extend(text.as_bytes());
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (part, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*part)
    }

    fn number(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }

    fn text(&mut self) -> Option<String> {
        let length = self.number()? as usize;
        let (part, rest) = self.0.split_at_checked(length)?;
        self.0 = rest;
        Some(String::from_utf8_lossy(part).into_owned())
    }

    fn line(&mut self) -> Option<Line> {
        let window = i64::from_le_bytes(self.take()?) as isize;
        Some(Line { window, id: self.number()?, message: self.number()?, version: self.number()? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_arrives_as_it_was_written() {
        let line = Line { window: -5, id: 7, message: 0x401, version: 4 };
        let icon = Icon { line, guid: 9 << 100, is_hidden: true, tip: "Gr\u{fc}\u{df}e\nzwei".into(), picture: Some(Sprite::new(2, vec![1, 2, 3, u32::MAX])) };
        let note = Note { number: 3, arrived: 1 << 40, line, title: "Done".into(), text: String::new(), is_silent: true };
        let slate = Slate { icons: vec![icon, Icon::default()], notes: vec![note] };
        let bytes = slate.to_bytes();
        assert!(Slate::from_bytes(&bytes) == Some(slate));
        assert!(Slate::from_bytes(&bytes[..bytes.len() - 1]).is_none() && Slate::from_bytes(&[]).is_none());
    }
}
