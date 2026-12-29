//! Wallpaper Engine's packages: one file that holds a scene, its pictures and its sounds.

use crate::map::Map;
use std::collections::HashMap;
use std::ops::Deref;
use std::path::Path;

pub type Result<T> = std::result::Result<T, String>;

pub struct Package {
    bytes: Box<dyn Deref<Target = [u8]>>,
    files: HashMap<String, (usize, usize)>,
}

/// How the bytes of a texture are to be read.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// A whole picture file, such as a JPEG.
    File,
    Rgba,
    /// Two bytes per pixel, used for the masks that say where things move.
    Pair,
}

pub struct Texture {
    pub kind: Kind,
    pub width: usize,
    pub height: usize,
    pub bytes: Vec<u8>,
}

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        Self::read(Map::open(path).map_err(|e| format!("{}: {}", path.display(), e.message()))?)
    }

    fn read(bytes: impl Deref<Target = [u8]> + 'static) -> Result<Self> {
        let index = |bytes: &[u8]| {
            let mut rest = Rest(bytes);
            rest.text()?.starts_with("PKGV").then_some(())?;
            let mut files = Vec::new();
            for _ in 0..rest.number()? {
                files.push((rest.text()?, rest.number()?, rest.number()?));
            }
            let start = bytes.len() - rest.0.len();
            let within = |(name, at, size): (String, usize, usize)| {
                let at = start.checked_add(at)?;
                (at.checked_add(size)? <= bytes.len()).then_some((name, (at, size)))
            };
            files.into_iter().map(within).collect::<Option<_>>()
        };
        let files = index(&bytes).ok_or("not a Wallpaper Engine package")?;
        Ok(Self { bytes: Box::new(bytes), files })
    }

    pub fn file(&self, name: &str) -> Result<&[u8]> {
        let (at, size) = *self.files.get(name).ok_or_else(|| format!("{name} is missing from the package"))?;
        Ok(&self.bytes[at..at + size])
    }

    pub fn texture(&self, name: &str) -> Result<Texture> {
        let file = self.file(&format!("materials/{name}.tex"))?;
        texture(file).ok_or_else(|| format!("the picture {name} is of a kind that is not supported"))
    }
}

fn texture(file: &[u8]) -> Option<Texture> {
    let mut rest = Rest(file);
    (rest.take(9)? == b"TEXV0005\0" && rest.take(9)? == b"TEXI0001\0").then_some(())?;
    let (format, _flags) = (rest.number()?, rest.number()?);
    let _stored = (rest.number()?, rest.number()?);
    let (width, height) = (rest.number()?, rest.number()?);
    let _average = rest.number()?;
    let version = rest.take(9)?;
    let _pictures = rest.number()?;
    let file_kind = if version >= b"TEXB0003\0".as_slice() { rest.number()? as u32 } else { u32::MAX };
    if version >= b"TEXB0004\0".as_slice() && rest.number()? != 0 {
        return None;
    }
    let _sizes = rest.number()?;
    let (across, down) = (rest.number()?, rest.number()?);
    let (packed, full) = if version >= b"TEXB0002\0".as_slice() { (rest.number()? != 0, rest.number()?) } else { (false, 0) };
    let size = rest.number()?;
    let mut bytes = rest.take(size)?.to_vec();
    if packed {
        bytes = unpack(&bytes, full)?;
    }
    if file_kind != u32::MAX {
        return Some(Texture { kind: Kind::File, width, height, bytes });
    }
    let (kind, each) = match format {
        0 => (Kind::Rgba, 4),
        8 => (Kind::Pair, 2),
        _ => return None,
    };
    // Stored pictures can be larger than what is shown of them.
    let sensible = (1..=16384).contains(&width) && (1..=16384).contains(&height) && width <= across && height <= down;
    (sensible && bytes.len() == across.checked_mul(down)?.checked_mul(each)?).then_some(())?;
    if width < across {
        bytes = bytes.chunks_exact(across * each).flat_map(|line| &line[..width * each]).copied().collect();
    }
    bytes.truncate(width * height * each);
    Some(Texture { kind, width, height, bytes })
}

/// Unpacks LZ4: runs of new bytes, each followed by a repeat of something earlier.
fn unpack(packed: &[u8], size: usize) -> Option<Vec<u8>> {
    // Nothing packs better than 255 to 1, so a larger claim is a broken file.
    (size <= packed.len().checked_mul(255)?).then_some(())?;
    let mut out: Vec<u8> = Vec::with_capacity(size);
    let mut rest = Rest(packed);
    while !rest.0.is_empty() {
        let token = rest.byte()?;
        let fresh = rest.length(token >> 4)?;
        out.extend(rest.take(fresh)?);
        if rest.0.is_empty() {
            break;
        }
        let back = rest.byte()? | rest.byte()? << 8;
        let again = rest.length(token & 15)? + 4;
        let from = out.len().checked_sub(back).filter(|_| back > 0)?;
        (out.len() + again <= size).then_some(())?;
        if back >= again {
            out.extend_from_within(from..from + again);
        } else {
            (from..from + again).for_each(|at| out.push(out[at]));
        }
    }
    (out.len() == size).then_some(out)
}

/// What is left to read of a file.
struct Rest<'a>(&'a [u8]);

impl<'a> Rest<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn byte(&mut self) -> Option<usize> {
        Some(self.take(1)?[0] as usize)
    }

    fn number(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn text(&mut self) -> Option<String> {
        let length = self.number()?;
        Some(String::from_utf8_lossy(self.take(length)?).into_owned())
    }

    /// An LZ4 length: 15 means that more bytes follow, until one is not full.
    fn length(&mut self, short: usize) -> Option<usize> {
        let mut length = short;
        let mut more = if short == 15 { 255 } else { 0 };
        while more == 255 {
            more = self.byte()?;
            length += more;
        }
        Some(length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str, at: u32, size: u32) -> Vec<u8> {
        [&(name.len() as u32).to_le_bytes(), name.as_bytes(), &at.to_le_bytes(), &size.to_le_bytes()].concat()
    }

    fn package(files: &[Vec<u8>], content: &[u8]) -> Result<Package> {
        let start = [&8u32.to_le_bytes(), b"PKGV0023".as_slice(), &(files.len() as u32).to_le_bytes()].concat();
        Package::read([start, files.concat(), content.to_vec()].concat())
    }

    #[test]
    fn packages_give_their_files() {
        let good = package(&[named("a", 0, 3), named("b", 3, 2)], b"onetw").unwrap();
        assert_eq!((good.file("a").unwrap(), good.file("b").unwrap()), (b"one".as_slice(), b"tw".as_slice()));
        assert!(good.file("c").is_err());
    }

    #[test]
    fn broken_packages_are_refused() {
        assert!(package(&[named("a", 0, 9)], b"short").is_err());
        assert!(package(&[named("a", u32::MAX, u32::MAX)], b"short").is_err());
        assert!(Package::read(b"\x08\0\0\0PKGV0023\xff\xff\xff\xff".to_vec()).is_err());
        assert!(Package::read(Vec::new()).is_err());
    }

    #[test]
    fn lz4_repeats_and_refuses_nonsense() {
        // "ab", then 8 bytes from 2 back, then "c".
        assert_eq!(unpack(&[0x24, b'a', b'b', 2, 0, 0x10, b'c'], 11).unwrap(), b"ababababab".iter().chain(b"c").copied().collect::<Vec<_>>());
        assert_eq!(unpack(&[0x24, b'a', b'b', 9, 0, 0x10, b'c'], 11), None, "reaches before the start");
        assert_eq!(unpack(&[0x24, b'a', b'b', 0, 0, 0x10, b'c'], 11), None, "repeats nothing");
        assert_eq!(unpack(&[0x24, b'a', b'b', 2, 0, 0x10, b'c'], 10), None, "longer than it said");
        assert_eq!(unpack(&[0xF0], 100), None, "stops in the middle");
        assert_eq!(unpack(&[0x10, b'a'], usize::MAX), None, "an impossible size");
    }

    #[test]
    fn cut_off_textures_are_refused() {
        let numbers = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        let whole = [
            b"TEXV0005\0TEXI0001\0".to_vec(),
            numbers(&[8, 0, 4, 2, 3, 2, 0]),
            b"TEXB0004\0".to_vec(),
            numbers(&[1, u32::MAX, 0, 1, 4, 2, 0, 0, 16]),
            (0..16).collect(),
        ]
        .concat();
        let seen = texture(&whole).unwrap();
        assert_eq!((seen.kind, seen.width, seen.height), (Kind::Pair, 3, 2));
        assert_eq!(seen.bytes, [0, 1, 2, 3, 4, 5, 8, 9, 10, 11, 12, 13], "only the shown part");
        assert!((0..whole.len()).all(|end| texture(&whole[..end]).is_none()));
    }
}
