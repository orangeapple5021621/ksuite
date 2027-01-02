//! Files with small files and folders in them, as Word had them until 2003 and Outlook still does.
//! https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-cfb

use std::rc::Rc;
use windows::core::Result;

/// More than that no document has in one piece.
const MOST: usize = 512 << 20;
const HEAD: usize = 512;
const ENTRY: usize = 128;
/// Every number from here on says that there is no other part.
const LAST: u32 = 0xFFFF_FFFA;
const FOLDER: u8 = 1;
const FILE: u8 = 2;
const ROOT: u8 = 5;

struct Entry {
    name: String,
    kind: u8,
    beside: [u32; 2],
    inside: u32,
    first: u32,
    size: usize,
}

struct Whole {
    bytes: Vec<u8>,
    part: usize,
    /// Which part comes after which.
    next: Vec<u32>,
    /// The same for the small parts, which lie together in one file.
    next_small: Vec<u32>,
    small: Vec<u8>,
    small_part: usize,
    /// Files below this size are made of small parts.
    least: usize,
    entries: Vec<Entry>,
}

pub struct Store {
    whole: Rc<Whole>,
    folder: usize,
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn numbers(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes.chunks_exact(4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// The parts from the first on. None if they go round in circles or lead nowhere.
fn chain(next: &[u32], first: u32) -> Option<Vec<usize>> {
    let (mut all, mut at) = (Vec::new(), first);
    while at < LAST {
        all.push(at as usize);
        at = *next.get(at as usize).filter(|_| all.len() <= next.len())?;
    }
    Some(all)
}

impl Whole {
    fn part(&self, at: usize) -> Option<&[u8]> {
        let start = at.checked_add(1)?.checked_mul(self.part)?;
        // The last one may be shorter.
        self.bytes.get(start..(start + self.part).min(self.bytes.len())).filter(|part| !part.is_empty())
    }

    fn parts(&self, first: u32) -> Option<Vec<u8>> {
        let mut all = Vec::new();
        for at in chain(&self.next, first)? {
            all.extend_from_slice(self.part(at)?);
        }
        Some(all)
    }

    fn open(bytes: &[u8]) -> Option<Self> {
        let part = 1usize << u16::from_le_bytes(bytes.get(30..32)?.try_into().ok()?);
        let small_part = 1usize << u16::from_le_bytes(bytes.get(32..34)?.try_into().ok()?);
        if ![512, 4096].contains(&part) || !(16..=512).contains(&small_part) {
            return None;
        }
        let mut whole = Self { bytes: bytes.into(), part, next: Vec::new(), next_small: Vec::new(), small: Vec::new(), small_part, least: number(bytes, 56)? as usize, entries: Vec::new() };
        // Where the list of what follows what lies, of which the head has only the beginning.
        let mut lists: Vec<u32> = numbers(bytes.get(76..HEAD)?).collect();
        let (mut more, most) = (number(bytes, 68)?, bytes.len() / part);
        while more < LAST && lists.len() <= most + 109 {
            let page: Vec<u32> = numbers(whole.part(more as usize)?).collect();
            let (last, page) = page.split_last()?;
            lists.extend_from_slice(page);
            more = *last;
        }
        for list in lists.into_iter().take_while(|list| *list < LAST) {
            let page: Vec<u32> = numbers(whole.part(list as usize)?).collect();
            whole.next.extend(page);
        }
        whole.entries = whole.parts(number(bytes, 48)?)?.chunks_exact(ENTRY).map(|entry| Entry::read(entry, part)).collect::<Option<_>>()?;
        let root = whole.entries.first().filter(|root| root.kind == ROOT)?;
        whole.small = whole.parts(root.first).unwrap_or_default();
        whole.next_small = numbers(&whole.parts(number(bytes, 60)?).unwrap_or_default()).collect();
        Some(whole)
    }

    fn read(&self, entry: &Entry) -> Option<Vec<u8>> {
        if entry.size > MOST {
            return None;
        }
        let mut bytes = Vec::new();
        if entry.size >= self.least {
            bytes = self.parts(entry.first)?;
        } else if entry.size > 0 {
            for at in chain(&self.next_small, entry.first)? {
                let start = at * self.small_part;
                bytes.extend_from_slice(self.small.get(start..(start + self.small_part).min(self.small.len()))?);
            }
        }
        bytes.truncate(entry.size);
        Some(bytes)
    }
}

impl Entry {
    fn read(bytes: &[u8], part: usize) -> Option<Self> {
        let length = u16::from_le_bytes([bytes[64], bytes[65]]).clamp(2, 64) as usize - 2;
        let units: Vec<u16> = bytes[..length].chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        // Old programs left anything at all in the upper half.
        let size = number(bytes, 120)? as usize | if part > 512 { (number(bytes, 124)? as usize) << 32 } else { 0 };
        Some(Self { name: String::from_utf16_lossy(&units), kind: bytes[66], beside: [number(bytes, 68)?, number(bytes, 72)?], inside: number(bytes, 76)?, first: number(bytes, 116)?, size })
    }
}

impl Store {
    pub fn is_one(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
    }

    pub fn open(bytes: &[u8]) -> Result<Self> {
        let whole = Some(bytes).filter(|bytes| Self::is_one(bytes)).and_then(Whole::open).ok_or("This is no such file, or only a part of one")?;
        Ok(Self { whole: Rc::new(whole), folder: 0 })
    }

    /// What lies in this folder, in order.
    fn all(&self) -> Vec<usize> {
        let entries = &self.whole.entries;
        let (mut found, mut open) = (Vec::new(), vec![entries[self.folder].inside]);
        while let Some(at) = open.pop() {
            let Some(entry) = entries.get(at as usize).filter(|_| !found.contains(&(at as usize))) else { continue };
            found.push(at as usize);
            open.extend(entry.beside);
        }
        found.sort();
        found
    }

    fn named(&self, name: &str, kind: u8) -> Option<usize> {
        let is_it = |at: &usize| {
            let entry = &self.whole.entries[*at];
            entry.kind == kind && entry.name.to_lowercase() == name.to_lowercase()
        };
        self.all().into_iter().find(is_it)
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.whole.read(&self.whole.entries[self.named(name, FILE)?])
    }

    pub fn inside(&self, name: &str) -> Option<Self> {
        Some(Self { whole: self.whole.clone(), folder: self.named(name, FOLDER)? })
    }

    /// The folders in it.
    pub fn folders(&self) -> Vec<String> {
        self.all().into_iter().map(|at| &self.whole.entries[at]).filter(|entry| entry.kind == FOLDER).map(|entry| entry.name.clone()).collect()
    }
}

/// Makes such files, for the tests of everything that reads them.
#[cfg(any(test, feature = "tests"))]
pub mod packing {
    use super::*;

    const PART: usize = 512;
    const SMALL: usize = 64;
    const LEAST: usize = 4096;
    const END: u32 = 0xFFFF_FFFE;
    const NONE: u32 = 0xFFFF_FFFF;
    const LIST: u32 = 0xFFFF_FFFD;

    /// Adds bytes as parts of their own, and returns the first of them.
    fn add(to: &mut Vec<u8>, next: &mut Vec<u32>, bytes: &[u8], part: usize) -> u32 {
        if bytes.is_empty() {
            return END;
        }
        let (first, count) = (next.len() as u32, bytes.len().div_ceil(part) as u32);
        next.extend((1..count).map(|i| first + i).chain([END]));
        to.extend_from_slice(bytes);
        to.resize(next.len() * part, 0);
        first
    }

    /// Packs files whose names may begin with one folder: `folder/name`.
    pub fn packed(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let (mut body, mut next, mut small, mut next_small) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        // Name, kind, what comes beside it, what is inside, where it begins and how long it is.
        let mut entries: Vec<(String, u8, u32, u32, u32, usize)> = vec![("Root Entry".into(), ROOT, NONE, NONE, END, 0)];
        let put = |entries: &mut Vec<(String, u8, u32, u32, u32, usize)>, folder: usize, name: &str, kind: u8, first: u32, size: usize| {
            let at = entries.len() as u32;
            let before = std::mem::replace(&mut entries[folder].3, at);
            entries.push((name.into(), kind, before, NONE, first, size));
            at as usize
        };
        for (name, bytes) in files {
            let (folder, name) = match name.split_once('/') {
                Some((folder, name)) => (entries.iter().position(|entry| entry.1 == FOLDER && entry.0 == folder).unwrap_or_else(|| put(&mut entries, 0, folder, FOLDER, 0, 0)), name),
                None => (0, *name),
            };
            let first = if bytes.len() < LEAST { add(&mut small, &mut next_small, bytes, SMALL) } else { add(&mut body, &mut next, bytes, PART) };
            put(&mut entries, folder, name, FILE, first, bytes.len());
        }
        (entries[0].4, entries[0].5) = (add(&mut body, &mut next, &small, PART), small.len());
        let list: Vec<u8> = next_small.iter().flat_map(|next| next.to_le_bytes()).chain([0xFF; PART]).take(next_small.len().div_ceil(PART / 4) * PART).collect();
        let small_list = add(&mut body, &mut next, &list, PART);
        let mut table = Vec::new();
        for (name, kind, beside, inside, first, size) in &entries {
            let mut entry: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let length = entry.len() as u16 + 2;
            entry.resize(64, 0);
            entry.extend(length.to_le_bytes());
            entry.extend([*kind, 1]);
            entry.extend([NONE, *beside, *inside].map(u32::to_le_bytes).concat());
            entry.resize(116, 0);
            entry.extend([*first, *size as u32, 0].map(u32::to_le_bytes).concat());
            table.extend(entry);
        }
        let first_entry = add(&mut body, &mut next, &table, PART);
        let pages = (1..).find(|pages| (next.len() + pages) * 4 <= pages * PART).unwrap_or(1);
        let first_page = next.len() as u32;
        next.extend(std::iter::repeat_n(LIST, pages));
        next.resize(pages * PART / 4, NONE);
        body.extend(next.iter().flat_map(|next| next.to_le_bytes()));
        let mut head = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        head.resize(24, 0);
        head.extend([0x3E, 0, 3, 0, 0xFE, 0xFF, 9, 0, 6, 0]);
        head.resize(44, 0);
        head.extend([pages as u32, first_entry, 0, LEAST as u32, small_list, (list.len() / PART) as u32, END, 0].map(u32::to_le_bytes).concat());
        head.extend((0..109).flat_map(|i| if i < pages as u32 { first_page + i } else { NONE }.to_le_bytes()));
        [head, body].concat()
    }
}

#[cfg(test)]
mod tests {
    use super::packing::packed;
    use super::*;

    #[test]
    fn what_was_packed_comes_out() {
        let long: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let bytes = packed(&[("a", b"one".to_vec()), ("in/b", b"two".to_vec()), ("in/long", long.clone()), ("empty", Vec::new()), ("middle", long[..4000].to_vec())]);
        assert!(Store::is_one(&bytes));
        let store = Store::open(&bytes).unwrap();
        assert_eq!((store.read("a"), store.read("x"), store.read("in"), store.read("Empty")), (Some(b"one".to_vec()), None, None, Some(Vec::new())));
        assert_eq!(store.read("middle").as_deref(), Some(&long[..4000]));
        assert_eq!(store.folders(), ["in"]);
        let inside = store.inside("in").unwrap();
        assert_eq!((inside.read("b"), inside.read("long"), inside.read("a")), (Some(b"two".to_vec()), Some(long), None));
        assert!(Store::open(&bytes[..100]).is_err());
    }

    #[test]
    fn broken_ones_do_no_harm() {
        let whole = packed(&[("a", vec![1; 5000]), ("in/b", vec![2; 300])]);
        let mut dice = 17u32;
        for round in 0..3000 {
            let mut bytes = whole.clone();
            for _ in 0..4 {
                dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let at = dice as usize / 7 % bytes.len();
                bytes[at] = (dice >> 16) as u8;
            }
            bytes.truncate(if round % 3 == 0 { dice as usize / 3 % bytes.len() } else { usize::MAX });
            if let Ok(store) = Store::open(&bytes) {
                let _ = (store.read("a"), store.folders(), store.inside("in").and_then(|inside| inside.read("b")));
            }
        }
    }
}
