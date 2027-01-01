//! Takes the scripts out of a program that PyInstaller made. Most thieves of accounts among players are
//! written in Python and packed like this, where nothing in the file itself gives them away.

const MARK: &[u8] = b"MEI\x0c\x0b\x0a\x0b\x0e";
/// The mark and what follows it: sizes, places, the version, and the name of the library.
const NOTE: usize = 88;
const MOST: usize = 32 << 20;

fn note(data: &[u8]) -> Option<usize> {
    // Behind it there is only a signature, if anything.
    let from = data.len().saturating_sub(64 << 10);
    data[from..].windows(MARK.len()).rposition(|part| part == MARK).map(|at| from + at)
}

pub fn is_one(data: &[u8]) -> bool {
    note(data).is_some()
}

fn number(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Name and content of every script of its own. Libraries of others are left out.
pub fn scripts(data: &[u8]) -> Vec<(String, Vec<u8>)> {
    inside(data).unwrap_or_default()
}

fn inside(data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let note = note(data)?;
    let (size, list, list_size) = (number(data, note + 8)?, number(data, note + 12)?, number(data, note + 16)?);
    let start = (note + NOTE).checked_sub(size)?;
    let list = data.get(start.checked_add(list)?..)?;
    let list = &list[..list_size.min(list.len())];
    let (mut found, mut at) = (Vec::new(), 0);
    while let Some(length) = number(list, at).filter(|length| *length > 18 && at + length <= list.len()) {
        let entry = &list[at..at + length];
        at += length;
        let (place, packed, full) = (number(entry, 4)?, number(entry, 8)?, number(entry, 12)?);
        let (is_packed, kind) = (entry[16] == 1, entry[17]);
        if kind != b's' || full > MOST {
            continue;
        }
        let name = String::from_utf8_lossy(entry[18..].split(|byte| *byte == 0).next().unwrap_or_default()).into_owned();
        let Some(content) = start.checked_add(place).and_then(|from| data.get(from..from.checked_add(packed)?)) else { continue };
        let content = if is_packed { miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(content, MOST).ok() } else { Some(content.to_vec()) };
        found.extend(content.map(|content| (name, content)));
    }
    Some(found)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A program as PyInstaller would make it, with one script in it.
    pub fn packed(script: &[u8]) -> Vec<u8> {
        let content = miniz_oxide::deflate::compress_to_vec_zlib(script, 6);
        let name = b"main\0";
        let mut list = Vec::new();
        for value in [18 + name.len() as u32, 0, content.len() as u32, script.len() as u32] {
            list.extend(value.to_be_bytes());
        }
        list.extend([1, b's']);
        list.extend(name);
        let mut archive = content.clone();
        archive.extend(&list);
        archive.extend(MARK);
        for value in [(content.len() + list.len() + NOTE) as u32, content.len() as u32, list.len() as u32, 311] {
            archive.extend(value.to_be_bytes());
        }
        archive.extend([0; 64]);
        [b"MZ and the rest of the starter".to_vec(), archive].concat()
    }

    #[test]
    fn scripts_come_out_as_they_went_in() {
        let made = packed(b"print('hello')");
        assert_eq!(scripts(&made), [("main".to_string(), b"print('hello')".to_vec())]);
        // With a signature behind it.
        assert_eq!(scripts(&[made.clone(), vec![0; 5000]].concat()).len(), 1);
        for cut in 0..made.len() {
            scripts(&made[..cut]);
            let mut broken = made.clone();
            broken[cut] ^= 0xFF;
            scripts(&broken);
        }
    }
}
