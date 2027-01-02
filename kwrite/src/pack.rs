//! The zip files in which Word and LibreOffice keep a document.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// No part of a document is larger, only one that wants to fill the memory.
const MOST: usize = 256 << 20;

/// Name, how it is packed, where its header is, and how long it is in here.
type Part = (String, u16, usize, usize);

pub struct Pack<'a> {
    bytes: &'a [u8],
    parts: Vec<Part>,
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

fn longest(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?)).ok()
}

/// Stands where a number is too large, which then comes somewhere else with twice as many bytes.
const ELSEWHERE: usize = 0xFFFF_FFFF;

/// The numbers that did not fit, one after the other.
fn large(mut more: &[u8]) -> Option<&[u8]> {
    loop {
        let (kind, size) = (short(more, 0)?, short(more, 2)?);
        let (own, rest) = more[4..].split_at_checked(size)?;
        if kind == 1 {
            return Some(own);
        }
        more = rest;
    }
}

impl<'a> Pack<'a> {
    pub fn open(bytes: &'a [u8]) -> Option<Self> {
        let end = bytes.len().checked_sub(22)?;
        let end = (end.saturating_sub(65535)..=end).rev().find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))?;
        let other = end.checked_sub(20).filter(|at| bytes[*at..].starts_with(b"PK\x06\x07")).and_then(|at| longest(bytes, at + 8));
        let (mut at, count) = match other {
            Some(other) => (longest(bytes, other.checked_add(48)?)?, longest(bytes, other + 32)?),
            None => (long(bytes, end + 16)?, short(bytes, end + 10)?),
        };
        let mut parts = Vec::new();
        for _ in 0..count {
            if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (name, more, note) = (short(bytes, at + 28)?, short(bytes, at + 30)?, short(bytes, at + 32)?);
            let text = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name)?).replace('\\', "/");
            let mut others = bytes.get(at + 46 + name..at + 46 + name + more).and_then(large).unwrap_or_default();
            let mut number = |at: usize| match long(bytes, at)? {
                ELSEWHERE => {
                    let (own, rest) = others.split_at_checked(8)?;
                    others = rest;
                    longest(own, 0)
                }
                number => Some(number),
            };
            let (_whole, size, place) = (number(at + 24)?, number(at + 20)?, number(at + 42)?);
            parts.push((text, short(bytes, at + 10)? as u16, place, size));
            at += 46 + name + more + note;
        }
        Some(Self { bytes, parts })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        if let Some(part) = self.part(name) {
            return self.unpacked(part);
        }
        // Programs that print write their parts in pieces.
        let mut whole = Vec::new();
        for at in 0.. {
            match self.part(&format!("{name}/[{at}].piece")) {
                Some(piece) => whole.extend(self.unpacked(piece)?),
                None => {
                    whole.extend(self.unpacked(self.part(&format!("{name}/[{at}].last.piece"))?)?);
                    break;
                }
            }
        }
        Some(whole)
    }

    fn part(&self, name: &str) -> Option<&Part> {
        self.parts.iter().find(|(known, ..)| known.eq_ignore_ascii_case(name))
    }

    fn unpacked(&self, (_, how, at, size): &Part) -> Option<Vec<u8>> {
        let from = at.checked_add(30)? + short(self.bytes, at + 26)? + short(self.bytes, at + 28)?;
        let packed = self.bytes.get(from..from.checked_add(*size)?)?;
        match how {
            0 => Some(packed.to_vec()),
            8 => decompress_to_vec_with_limit(packed, MOST).ok(),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let bytes = self.read(name)?;
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes)).into_owned();
        Some(text)
    }
}

fn check(bytes: &[u8]) -> u32 {
    let mut sum = !0u32;
    for byte in bytes {
        sum ^= *byte as u32;
        for _ in 0..8 {
            sum = sum >> 1 ^ if sum & 1 == 1 { 0xEDB8_8320 } else { 0 };
        }
    }
    !sum
}

/// Puts parts into one file, in this order.
pub fn pack(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, bytes) in parts {
        let packed = compress_to_vec(bytes, 6);
        let is_smaller = packed.len() < bytes.len();
        let held = if is_smaller { &packed } else { bytes };
        let mut about = Vec::new();
        about.extend(20u16.to_le_bytes());
        // Names are UTF-8.
        about.extend(0x800u16.to_le_bytes());
        about.extend((if is_smaller { 8u16 } else { 0 }).to_le_bytes());
        // Midnight on the first day that zip files know.
        about.extend([0, 0, 0x21, 0]);
        about.extend(check(bytes).to_le_bytes());
        about.extend((held.len() as u32).to_le_bytes());
        about.extend((bytes.len() as u32).to_le_bytes());
        about.extend((name.len() as u16).to_le_bytes());
        about.extend([0, 0]);
        let at = out.len() as u32;
        out.extend(b"PK\x03\x04");
        out.extend(&about);
        out.extend(name.as_bytes());
        out.extend(held);
        list.extend(b"PK\x01\x02\x14\x00");
        list.extend(&about);
        list.extend([0; 10]);
        list.extend(at.to_le_bytes());
        list.extend(name.as_bytes());
    }
    let (from, count) = (out.len() as u32, parts.len() as u16);
    out.extend(&list);
    out.extend(b"PK\x05\x06\0\0\0\0");
    out.extend(count.to_le_bytes());
    out.extend(count.to_le_bytes());
    out.extend((list.len() as u32).to_le_bytes());
    out.extend(from.to_le_bytes());
    out.extend([0, 0]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_packed_can_be_read() {
        let parts = vec![("a/one.txt".to_string(), b"hello ".repeat(100)), ("zwei \u{FC}.bin".to_string(), vec![1, 2, 3]), ("empty".to_string(), Vec::new())];
        let file = pack(&parts);
        let packed = Pack::open(&file).unwrap();
        for (name, bytes) in &parts {
            assert_eq!(packed.read(name).as_ref(), Some(bytes));
        }
        assert!(packed.read("A/ONE.txt").is_some() && packed.read("other").is_none());
        assert_eq!(check(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn pieces_belong_together() {
        let file = pack(&[("a.xml/[0].piece".into(), b"one ".to_vec()), ("a.xml/[1].last.piece".into(), b"two".to_vec()), ("b.xml/[0].piece".into(), b"x".to_vec())]);
        let packed = Pack::open(&file).unwrap();
        assert_eq!(packed.read("A.xml").as_deref(), Some(&b"one two"[..]));
        assert_eq!(packed.read("b.xml"), None);
    }

    #[test]
    fn numbers_of_large_files_come_later() {
        let plain = pack(&[("a".into(), vec![1, 2, 3])]);
        let list = plain.windows(4).position(|four| four == b"PK\x01\x02").unwrap();
        let end = plain.len() - 22;
        let mut file = plain[..end].to_vec();
        for at in [20, 24, 42] {
            file[list + at..list + at + 4].fill(0xFF);
        }
        file[list + 30] = 28;
        // What says nothing about sizes comes first.
        file.extend([9, 0, 0, 0, 1, 0, 24, 0]);
        file[list + 30] += 4;
        file.extend([3u64, 3, 0].map(u64::to_le_bytes).concat());
        let other = file.len() as u64;
        file.extend(b"PK\x06\x06");
        file.extend([0; 20]);
        file.extend([1u64, 1, 0, list as u64].map(u64::to_le_bytes).concat());
        file.extend(b"PK\x06\x07\0\0\0\0");
        file.extend(other.to_le_bytes());
        file.extend([1, 0, 0, 0]);
        file.extend(b"PK\x05\x06\0\0\0\0");
        file.extend([0xFF; 12]);
        file.extend([0, 0]);
        assert_eq!(Pack::open(&file).unwrap().read("a"), Some(vec![1, 2, 3]));
    }

    #[test]
    fn damaged_files_are_refused() {
        let file = pack(&[("one".to_string(), b"text text text text text text".to_vec())]);
        for cut in 0..file.len() {
            if let Some(packed) = Pack::open(&file[..cut]) {
                packed.read("one");
            }
        }
        assert!(Pack::open(b"").is_none() && Pack::open(&[0; 100]).is_none());
    }
}
