//! Reads `.spa` files, the packages that Spotify keeps its pages in. They are ordinary zip files.

use std::io::{Error, ErrorKind, Result};

const END: &[u8] = b"PK\x05\x06";
const ENTRY: &[u8] = b"PK\x01\x02";
const LOCAL: &[u8] = b"PK\x03\x04";
/// Nothing in there is anywhere near as large.
const LARGEST: usize = 256 << 20;

pub struct Entry {
    pub name: String,
    pub content: Vec<u8>,
}

fn broken() -> Error {
    Error::new(ErrorKind::InvalidData, "Spotify's package can't be read")
}

fn number(bytes: &[u8], at: usize, length: usize) -> Result<usize> {
    let part = bytes.get(at..at + length).ok_or_else(broken)?;
    Ok(part.iter().rev().fold(0, |sum, byte| sum << 8 | *byte as usize))
}

pub fn read(file: &[u8]) -> Result<Vec<Entry>> {
    let end = file.windows(4).rposition(|four| four == END).ok_or_else(broken)?;
    let (count, mut at) = (number(file, end + 10, 2)?, number(file, end + 16, 4)?);
    let mut all = Vec::with_capacity(count);
    for _ in 0..count {
        if file.get(at..at + 4) != Some(ENTRY) {
            return Err(broken());
        }
        let [name, extra, note] = [28, 30, 32].map(|place| number(file, at + place, 2));
        let (name, next) = (name?, 46 + extra? + note?);
        let text = std::str::from_utf8(file.get(at + 46..at + 46 + name).ok_or_else(broken)?).map_err(|_| broken())?;
        if !text.ends_with('/') {
            all.push(Entry { name: safe(text)?, content: content(file, at)? });
        }
        at += next + name;
    }
    Ok(all)
}

/// A name that stays inside of the folder it is put into.
fn safe(name: &str) -> Result<String> {
    let name = name.replace('\\', "/");
    let is_fine = !name.contains(':') && name.split('/').all(|part| !part.is_empty() && part != ".." && part != ".");
    is_fine.then_some(name).ok_or_else(broken)
}

fn content(file: &[u8], at: usize) -> Result<Vec<u8>> {
    let (how, packed, size, local) = (number(file, at + 10, 2)?, number(file, at + 20, 4)?, number(file, at + 24, 4)?, number(file, at + 42, 4)?);
    if file.get(local..local + 4) != Some(LOCAL) || size > LARGEST {
        return Err(broken());
    }
    let begin = local + 30 + number(file, local + 26, 2)? + number(file, local + 28, 2)?;
    let packed = file.get(begin..begin + packed).ok_or_else(broken)?;
    let content = match how {
        0 => packed.to_vec(),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(packed, size).map_err(|_| broken())?,
        _ => return Err(broken()),
    };
    (content.len() == size).then_some(content).ok_or_else(broken)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A package with these files, every second one packed.
    pub fn made(files: &[(&str, &str)]) -> Vec<u8> {
        let (mut all, mut list) = (Vec::new(), Vec::new());
        let small = |number: usize| (number as u16).to_le_bytes();
        let large = |number: usize| (number as u32).to_le_bytes();
        for (i, (name, content)) in files.iter().enumerate() {
            let (how, packed) = if i % 2 == 0 { (0, content.as_bytes().to_vec()) } else { (8, miniz_oxide::deflate::compress_to_vec(content.as_bytes(), 6)) };
            let shared = [&small(20)[..], &small(0), &small(how), &[0; 8], &large(packed.len()), &large(content.len()), &small(name.len()), &small(0)].concat();
            list.push([ENTRY, &small(20), &shared, &[0; 10], &large(all.len()), name.as_bytes()].concat());
            all.extend([LOCAL, &shared, name.as_bytes(), &packed].concat());
        }
        let (at, list) = (all.len(), list.concat());
        [all, list.clone(), [END, &[0; 4], &small(files.len()), &small(files.len()), &large(list.len()), &large(at), &small(0)].concat()].concat()
    }

    #[test]
    fn packages_are_read() {
        let file = made(&[("index.html", "<html>"), ("a/b.css", "body{}body{}body{}"), ("folder/", "")]);
        let all = read(&file).unwrap();
        assert_eq!(all.iter().map(|entry| (entry.name.as_str(), std::str::from_utf8(&entry.content).unwrap())).collect::<Vec<_>>(), [("index.html", "<html>"), ("a/b.css", "body{}body{}body{}")]);
        assert!((0..file.len() - 2).all(|end| read(&file[..end]).is_err()));
        for bad in ["../x", "a/../../x", "C:/x", "/x", "a//b"] {
            assert!(read(&made(&[(bad, "x")])).is_err(), "{bad}");
        }
    }
}
