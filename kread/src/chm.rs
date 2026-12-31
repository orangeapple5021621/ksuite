//! Help files (`.chm`): web pages packed together, with a list of what is where.

use crate::lzx;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

const CONTENT: &str = "::DataSpace/Storage/MSCompressed/Content";
const CONTROL: &str = "::DataSpace/Storage/MSCompressed/ControlData";
const RESETS: &str = "::DataSpace/Storage/MSCompressed/Transform/{7FC28940-9D31-11D0-9B27-00A0C91E9C7C}/InstanceData/ResetTable";
const FRAME: usize = 0x8000;
/// More than any help file has when it is unpacked.
const MOST: usize = 2 << 30;

#[derive(Clone, Copy)]
struct Place {
    is_packed: bool,
    at: usize,
    long: usize,
}

#[derive(Clone)]
struct Packed {
    /// Where every 32 KB begin, counted from `content`.
    begins: Vec<usize>,
    content: Place,
    size: usize,
    window: usize,
    /// How many times 32 KB there are between two places where one can begin.
    step: usize,
}

pub struct Chm {
    bytes: Arc<Vec<u8>>,
    /// By their names in small letters, with the name as it is written.
    files: BTreeMap<String, (String, Place)>,
    base: usize,
    packed: Option<Packed>,
    /// What was unpacked last, and which part it was.
    held: RefCell<(usize, Vec<u8>)>,
    language: u32,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn number(bytes: &[u8], at: usize) -> Option<usize> {
    let number = u64::from_le_bytes(bytes.get(at..at.checked_add(8)?)?.try_into().ok()?);
    usize::try_from(number).ok()
}

/// A number of as many bytes as it needs.
fn packed(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let mut number = 0usize;
    for _ in 0..9 {
        let byte = *bytes.get(*at)?;
        *at += 1;
        number = number << 7 | (byte & 127) as usize;
        if byte < 128 {
            return Some(number);
        }
    }
    None
}

impl Chm {
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        if !bytes.starts_with(b"ITSF") {
            return None;
        }
        let list = number(&bytes, 0x48)?;
        let base = if word(&bytes, 4)? >= 3 { number(&bytes, 0x58)? } else { list + number(&bytes, 0x50)? };
        let mut chm = Self { files: BTreeMap::new(), base, packed: None, held: RefCell::new((usize::MAX, Vec::new())), language: word(&bytes, 0x14)?, bytes: Arc::new(bytes) };
        chm.list(list)?;
        chm.packed = chm.packing();
        Some(chm)
    }

    /// The same once more, for another thread.
    pub fn twin(&self) -> Self {
        Self { bytes: self.bytes.clone(), files: self.files.clone(), base: self.base, packed: self.packed.clone(), held: RefCell::new((usize::MAX, Vec::new())), language: self.language }
    }

    fn list(&mut self, at: usize) -> Option<()> {
        let bytes = self.bytes.clone();
        let about = bytes.get(at..)?;
        if !about.starts_with(b"ITSP") {
            return None;
        }
        let (start, long, count) = (at + word(about, 8)? as usize, word(about, 0x10)? as usize, word(about, 0x2C)? as usize);
        let mut next = word(about, 0x20)?;
        for _ in 0..count {
            let from = start.checked_add((next as usize).checked_mul(long)?)?;
            let Some(part) = bytes.get(from..from.checked_add(long)?).filter(|part| part.starts_with(b"PMGL")) else { break };
            let end = long.checked_sub(word(part, 4)? as usize)?;
            let mut at = 0x14;
            while at < end {
                let Some(entry) = entry(part, &mut at) else { break };
                self.files.insert(entry.0.to_lowercase(), entry);
            }
            next = word(part, 0x10)?;
            if next == u32::MAX {
                break;
            }
        }
        (!self.files.is_empty()).then_some(())
    }

    fn packing(&self) -> Option<Packed> {
        let (control, resets) = (self.raw(CONTROL)?, self.raw(RESETS)?);
        let content = self.files.get(&CONTENT.to_lowercase())?.1;
        let unit = if word(control, 8)? == 2 { FRAME } else { 1 };
        let step = (word(control, 0xC)? as usize).checked_mul(unit)? / FRAME;
        let window = (word(control, 0x10)? as usize).checked_mul(unit)?;
        let (count, first, size) = (word(resets, 4)? as usize, word(resets, 0xC)? as usize, number(resets, 0x10)?);
        let begins = resets.get(first..)?.chunks_exact(8).take(count).map(|bytes| number(bytes, 0)).collect::<Option<Vec<_>>>()?;
        (step > 0 && size < MOST).then_some(Packed { begins, content, size, window, step })
    }

    fn raw(&self, name: &str) -> Option<&[u8]> {
        let place = self.files.get(&name.to_lowercase())?.1;
        let from = self.base.checked_add(place.at)?;
        self.bytes.get(from..from.checked_add(place.long)?)
    }

    fn unpacked(&self, part: usize) -> Option<()> {
        if self.held.borrow().0 == part {
            return Some(());
        }
        let packed = self.packed.as_ref()?;
        let first = part * packed.step;
        let from = *packed.begins.get(first)?;
        let to = packed.begins.get(first + packed.step).copied().unwrap_or(packed.content.long).min(packed.content.long);
        let start = self.base.checked_add(packed.content.at)?;
        let bytes = self.bytes.get(start.checked_add(from)?..start.checked_add(to)?)?;
        let size = (packed.size.checked_sub(first * FRAME)?).min(packed.step * FRAME);
        *self.held.borrow_mut() = (part, lzx::unpack(bytes, size, packed.window)?);
        Some(())
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let (_, place) = self.files.get(&name.to_lowercase())?;
        if !place.is_packed {
            return self.raw(name).map(<[u8]>::to_vec);
        }
        let packed = self.packed.as_ref()?;
        let end = place.at.checked_add(place.long).filter(|end| *end <= packed.size)?;
        let long = packed.step * FRAME;
        let mut out = Vec::with_capacity(place.long);
        let mut at = place.at;
        while at < end {
            self.unpacked(at / long)?;
            let held = self.held.borrow();
            let from = at % long;
            let piece = held.1.get(from..(from + end - at).min(held.1.len()))?;
            if piece.is_empty() {
                return None;
            }
            out.extend_from_slice(piece);
            at += piece.len();
        }
        Some(out)
    }

    /// The files in it, without what only describes it.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.values().map(|(name, _)| name.as_str()).filter(|name| name.starts_with('/') && !name.starts_with("/#") && !name.starts_with("/$") && !name.ends_with('/'))
    }

    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(&name.to_lowercase())
    }

    pub fn language(&self) -> u32 {
        self.language
    }
}

fn entry(part: &[u8], at: &mut usize) -> Option<(String, Place)> {
    let long = packed(part, at)?;
    let name = String::from_utf8_lossy(part.get(*at..at.checked_add(long)?)?).into_owned();
    *at += long;
    let is_packed = packed(part, at)? != 0;
    let place = Place { is_packed, at: packed(part, at)?, long: packed(part, at)? };
    Some((name, place))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Unpacks a file into a folder, to compare it with what another program makes of it: `CHM` and `CHM_OUT`.
    #[test]
    #[ignore]
    fn unpack_one() {
        let chm = Chm::open(std::fs::read(std::env::var("CHM").unwrap()).unwrap()).unwrap();
        let out = std::env::var("CHM_OUT").unwrap();
        let start = std::time::Instant::now();
        let (mut count, mut size) = (0, 0);
        for name in chm.names() {
            let bytes = chm.read(name).unwrap_or_else(|| panic!("{name}"));
            let path = Path::new(&out).join(&name[1..]);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            (count, size) = (count + 1, size + bytes.len());
            std::fs::write(path, bytes).unwrap();
        }
        println!("{count} files, {size} bytes, {:?}", start.elapsed());
    }

    #[test]
    fn broken_files_are_refused() {
        assert!(Chm::open(b"ITSF".to_vec()).is_none());
        let mut bytes = vec![0u8; 0x200];
        bytes[..4].copy_from_slice(b"ITSF");
        bytes[4] = 3;
        bytes[0x48] = 0x60;
        bytes[0x60..0x64].copy_from_slice(b"ITSP");
        assert!(Chm::open(bytes.clone()).is_none());
        bytes[0x70..0x74].fill(0xFF);
        bytes[0x8C] = 9;
        assert!(Chm::open(bytes).is_none());
    }
}
