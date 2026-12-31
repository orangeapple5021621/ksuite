//! The zip files in which Word and LibreOffice keep a document.

use miniz_oxide::deflate::compress_to_vec;
use miniz_oxide::inflate::decompress_to_vec_with_limit;

/// No part of a document is larger, only one that wants to fill the memory.
const MOST: usize = 256 << 20;

pub struct Pack<'a> {
    bytes: &'a [u8],
    /// Name, how it is packed, where its header is, and how long it is in here.
    parts: Vec<(String, u16, usize, usize)>,
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?) as usize)
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize)
}

impl<'a> Pack<'a> {
    pub fn open(bytes: &'a [u8]) -> Option<Self> {
        let end = bytes.len().checked_sub(22)?;
        let end = (end.saturating_sub(65535)..=end).rev().find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))?;
        let mut at = long(bytes, end + 16)?;
        let mut parts = Vec::new();
        for _ in 0..short(bytes, end + 10)? {
            if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
                return None;
            }
            let (name, more, note) = (short(bytes, at + 28)?, short(bytes, at + 30)?, short(bytes, at + 32)?);
            let text = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name)?).replace('\\', "/");
            parts.push((text, short(bytes, at + 10)? as u16, long(bytes, at + 42)?, long(bytes, at + 20)?));
            at += 46 + name + more + note;
        }
        Some(Self { bytes, parts })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let (_, how, at, size) = self.parts.iter().find(|(known, ..)| known.eq_ignore_ascii_case(name))?;
        let from = at + 30 + short(self.bytes, at + 26)? + short(self.bytes, at + 28)?;
        let packed = self.bytes.get(from..from + size)?;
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
