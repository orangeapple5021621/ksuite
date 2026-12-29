//! The engine keeps its texts and pictures in files of this kind: a list of numbers and places, then
//! everything one after another.

use std::io::{Error, ErrorKind, Read, Result, Write};
use std::path::Path;

const VERSION: u32 = 5;
const HEADER: usize = 12;
const ENTRY: usize = 6;

pub struct Pak {
    encoding: u32,
    entries: Vec<(u16, Vec<u8>)>,
    /// Numbers that stand for another entry, as they are in the file.
    aliases: Vec<u8>,
}

impl Pak {
    pub fn read(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        Self::parse(&bytes).ok_or_else(|| Error::new(ErrorKind::InvalidData, path.display().to_string()))
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let short = |at: usize| Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?));
        let long = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
        if long(0)? != VERSION {
            return None;
        }
        let (count, aliases) = (short(8)? as usize, short(10)? as usize);
        let entry = |n: usize| Some((short(HEADER + n * ENTRY)?, long(HEADER + n * ENTRY + 2)? as usize));
        let entries = (0..count).map(|n| Some((entry(n)?.0, bytes.get(entry(n)?.1..entry(n + 1)?.1)?.to_vec()))).collect::<Option<_>>()?;
        let after = HEADER + (count + 1) * ENTRY;
        Some(Self { encoding: long(4)?, entries, aliases: bytes.get(after..after + aliases * 4)?.to_vec() })
    }

    /// Replaces what `with` returns something for, and tells how many that were.
    pub fn change(&mut self, with: impl Fn(u16, &[u8]) -> Option<Vec<u8>>) -> usize {
        let mut changed = 0;
        for (id, content) in &mut self.entries {
            if let Some(new) = with(*id, content) {
                *content = new;
                changed += 1;
            }
        }
        changed
    }

    fn bytes(&self) -> Vec<u8> {
        let mut at = HEADER + (self.entries.len() + 1) * ENTRY + self.aliases.len();
        let mut file = [VERSION.to_le_bytes(), self.encoding.to_le_bytes()].concat();
        file.extend((self.entries.len() as u16).to_le_bytes());
        file.extend((self.aliases.len() as u16 / 4).to_le_bytes());
        let nothing = (0, Vec::new());
        for (id, content) in self.entries.iter().chain([&nothing]) {
            file.extend(id.to_le_bytes());
            file.extend((at as u32).to_le_bytes());
            at += content.len();
        }
        file.extend(&self.aliases);
        self.entries.iter().for_each(|(_, content)| file.extend(content));
        file
    }

    pub fn write(&self, path: &Path) -> Result<()> {
        let _ = std::fs::remove_file(path);
        std::fs::write(path, self.bytes())
    }
}

/// What stands before an entry packed with Brotli: this mark, then its full length in six bytes.
const PACKED: [u8; 2] = [0x1e, 0x9b];
const BEFORE: usize = 8;
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// Changes a text, whether it is packed or not.
pub fn pack(entry: &[u8], change: impl Fn(&str) -> Option<String>) -> Option<Vec<u8>> {
    if entry.starts_with(&GZIP) {
        let mut text = String::new();
        flate2::read::GzDecoder::new(entry).read_to_string(&mut text).ok()?;
        let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        packed.write_all(change(&text)?.as_bytes()).ok()?;
        return packed.finish().ok();
    }
    if !entry.starts_with(&PACKED) {
        return change(std::str::from_utf8(entry).ok()?).map(String::into_bytes);
    }
    let mut text = Vec::new();
    brotli::BrotliDecompress(&mut entry.get(BEFORE..)?, &mut text).ok()?;
    let new = change(std::str::from_utf8(&text).ok()?)?;
    let mut entry = [&PACKED[..], &(new.len() as u64).to_le_bytes()[..BEFORE - 2]].concat();
    let how = brotli::enc::BrotliEncoderParams { quality: 11, lgwin: 22, size_hint: new.len(), ..Default::default() };
    brotli::BrotliCompress(&mut new.as_bytes(), &mut entry, &how).ok()?;
    Some(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_stays_the_same_until_something_changes() {
        let pak = Pak { encoding: 1, entries: vec![(7, b"seven".to_vec()), (9, b"nine".to_vec())], aliases: vec![12, 0, 1, 0] };
        let bytes = pak.bytes();
        let mut again = Pak::parse(&bytes).unwrap();
        assert_eq!(again.bytes(), bytes);
        assert_eq!(again.change(|id, _| (id == 7).then(|| b"seventy".to_vec())), 1);
        let changed = Pak::parse(&again.bytes()).unwrap();
        assert_eq!((changed.entries[0].1.as_slice(), changed.entries[1].1.as_slice(), changed.aliases), (&b"seventy"[..], &b"nine"[..], vec![12, 0, 1, 0]));
        assert!(Pak::parse(&bytes[..20]).is_none());
    }

    #[test]
    fn packed_texts_are_changed_and_packed_again() {
        let more = |text: &str| Some(text.replace("old", "newer"));
        assert_eq!(pack(b"an old text", more).unwrap(), b"an newer text");
        let mut packed = [&PACKED[..], &[11, 0, 0, 0, 0, 0]].concat();
        brotli::BrotliCompress(&mut &b"an old text"[..], &mut packed, &Default::default()).unwrap();
        let once = pack(&packed, more).unwrap();
        assert_eq!(&once[..3], [0x1e, 0x9b, 13]);
        pack(&once, |text| { assert_eq!(text, "an newer text"); None::<String> });
    }
}
