//! What is in a ZIP file, one after the other.

const LIST: &[u8] = b"PK\x01\x02";
const END: &[u8] = b"PK\x05\x06";
/// A few bytes can unpack to gigabytes, which some files do on purpose.
const MOST: usize = 128 << 20;
const ALL: usize = 512 << 20;
const COUNT: usize = 4000;

pub struct Entry {
    pub name: String,
    /// None if it is locked with a password, or packed in a way that is not known here.
    pub content: Option<Vec<u8>>,
    pub is_locked: bool,
}

fn number(data: &[u8], at: usize, size: usize) -> Option<usize> {
    data.get(at..at + size).map(|bytes| bytes.iter().rev().fold(0, |all, byte| all << 8 | *byte as usize))
}

/// Hands every file to `see` until that says stop.
pub fn each(data: &[u8], mut see: impl FnMut(Entry) -> bool) {
    let from = data.len().saturating_sub(66 << 10);
    let Some(end) = data[from..].windows(4).rposition(|part| part == END).map(|at| from + at) else { return };
    let (mut at, mut room) = (number(data, end + 16, 4).unwrap_or(0), ALL);
    for _ in 0..number(data, end + 10, 2).unwrap_or(0).min(COUNT) {
        if data.get(at..at + 4) != Some(LIST) {
            return;
        }
        let read = |offset, size| number(data, at + offset, size).unwrap_or(0);
        let (flags, how, packed, full, place) = (read(8, 2), read(10, 2), read(20, 4), read(24, 4), read(42, 4));
        let (name, extra, comment) = (read(28, 2), read(30, 2), read(32, 2));
        let title = String::from_utf8_lossy(data.get(at + 46..at + 46 + name).unwrap_or_default()).into_owned();
        at += 46 + name + extra + comment;
        if title.ends_with('/') {
            continue;
        }
        let is_locked = flags & 1 != 0;
        let content = (!is_locked && full <= MOST.min(room)).then(|| open(data, place, how, packed, full)).flatten();
        room -= content.as_ref().map_or(0, |content| content.len()).min(room);
        if !see(Entry { name: title, content, is_locked }) {
            return;
        }
    }
}

fn open(data: &[u8], place: usize, how: usize, packed: usize, full: usize) -> Option<Vec<u8>> {
    let from = place + 30 + number(data, place + 26, 2)? + number(data, place + 28, 2)?;
    let content = data.get(from..from.checked_add(packed)?)?;
    match how {
        0 => Some(content.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(content, full.max(1)).ok(),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn packed(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let (mut all, mut list) = (Vec::new(), Vec::new());
        for (name, content, is_locked) in files {
            let (place, small) = (all.len() as u32, miniz_oxide::deflate::compress_to_vec(content, 6));
            let mut head = Vec::new();
            head.extend([20, 0, *is_locked as u8, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            head.extend((small.len() as u32).to_le_bytes());
            head.extend((content.len() as u32).to_le_bytes());
            head.extend((name.len() as u16).to_le_bytes());
            head.extend([0, 0]);
            all.extend(b"PK\x03\x04");
            all.extend(&head);
            all.extend(name.as_bytes());
            all.extend(&small);
            list.extend(LIST);
            list.extend([20, 0]);
            list.extend(&head);
            list.extend([0; 10]);
            list.extend(place.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let place = all.len() as u32;
        all.extend(&list);
        all.extend(END);
        all.extend([0; 4]);
        all.extend([files.len() as u8, 0, files.len() as u8, 0]);
        all.extend((list.len() as u32).to_le_bytes());
        all.extend(place.to_le_bytes());
        all.extend([0, 0]);
        all
    }

    #[test]
    fn files_come_out_and_broken_ones_do_no_harm() {
        let made = packed(&[("a.txt", b"one one one one", false), ("b/c.exe", b"MZ", true)]);
        let mut seen = Vec::new();
        each(&made, |entry| {
            seen.push((entry.name, entry.content, entry.is_locked));
            true
        });
        assert_eq!(seen, [("a.txt".to_string(), Some(b"one one one one".to_vec()), false), ("b/c.exe".to_string(), None, true)]);
        for cut in 0..made.len() {
            each(&made[..cut], |_| true);
            let mut broken = made.clone();
            broken[cut] ^= 0xFF;
            each(&broken, |_| true);
        }
    }
}
