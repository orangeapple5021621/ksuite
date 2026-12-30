//! The files that the installer brings along, packed behind its own program: first the parts, then a list
//! of everything, the length of that list and a mark.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Read, Result, Seek, SeekFrom};
use std::os::windows::fs::FileExt;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use windows::Win32::Storage::Compression::*;

const MARK: [u8; 8] = *b"K SUITE\n";
/// All files are packed as one long row, cut into parts that several threads can unpack side by side.
const PART: usize = 16 << 20;

struct Part {
    at: u64,
    packed: usize,
    size: usize,
    sum: u64,
}

pub struct Bundle {
    program: File,
    parts: Vec<Part>,
    files: Vec<Placed>,
}

/// The name of a file, where it lies in the row, and how long it is.
type Placed = (String, u64, u64);

fn broken() -> Error {
    Error::new(ErrorKind::InvalidData, "The installer is damaged. Please download it again.")
}

impl Bundle {
    /// What `program` brings along, if it is an installer.
    pub fn open(program: &Path) -> Option<Self> {
        Self::read_from(File::open(program).ok()?)
    }

    pub fn read_from(mut program: File) -> Option<Self> {
        let (mut length, mut mark) = ([0; 8], [0; 8]);
        let end = program.seek(SeekFrom::End(-16)).ok()?;
        program.read_exact(&mut length).ok()?;
        program.read_exact(&mut mark).ok()?;
        let start = end.checked_sub(u64::from_le_bytes(length)).filter(|_| mark == MARK)?;
        let mut list = vec![0; (end - start) as usize];
        program.seek_read(&mut list, start).ok()?;

        let (mut parts, mut files, mut row) = (Vec::new(), Vec::new(), 0);
        for line in std::str::from_utf8(&list).ok()?.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["part", packed, size, sum] => parts.push(Part { at: 0, packed: packed.parse().ok()?, size: size.parse().ok()?, sum: sum.parse().ok()? }),
                ["file", size, name] => {
                    let size = size.parse().ok()?;
                    files.push((name.to_string(), row, size));
                    row += size;
                }
                _ => return None,
            }
        }
        let mut at = start.checked_sub(parts.iter().map(|part| part.packed as u64).sum())?;
        for part in &mut parts {
            part.at = at;
            at += part.packed as u64;
        }
        Some(Self { program, parts, files })
    }

    /// How many bytes the files have once they are unpacked.
    pub fn size(&self) -> u64 {
        self.size_of(&|_| true)
    }

    pub fn size_of(&self, is_wanted: &dyn Fn(&str) -> bool) -> u64 {
        self.files.iter().filter(|(name, ..)| is_wanted(name)).map(|(.., size)| size).sum()
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(name, ..)| name.as_str())
    }

    /// Writes the files whose names are wanted below `folder`. `done` counts the bytes of all files meanwhile.
    pub fn unpack(&self, is_wanted: &dyn Fn(&str) -> bool, folder: &Path, done: &AtomicU64) -> Result<()> {
        let files: Vec<&Placed> = self.files.iter().filter(|(name, ..)| is_wanted(name)).collect();
        for (name, _, size) in &files {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap_or(folder))?;
            File::create(path)?.set_len(*size)?;
        }
        let next = AtomicUsize::new(0);
        let work = || {
            while let Some((index, part)) = Some(next.fetch_add(1, Relaxed)).and_then(|index| Some((index, self.parts.get(index)?))) {
                let from = (index * PART) as u64;
                if files.iter().any(|file| touches(file, from, from + part.size as u64)) {
                    write(&files, &self.read(part)?, from, folder)?;
                }
                done.fetch_add(part.size as u64, Relaxed);
            }
            Ok(())
        };
        let threads = std::thread::available_parallelism().map_or(4, |count| count.get()).min(8);
        std::thread::scope(|scope| {
            let all: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            all.into_iter().try_for_each(|thread| thread.join().unwrap_or_else(|_| Err(broken())))
        })
    }

    fn read(&self, part: &Part) -> Result<Vec<u8>> {
        let mut packed = vec![0; part.packed];
        let mut got = 0;
        while got < packed.len() {
            match self.program.seek_read(&mut packed[got..], part.at + got as u64)? {
                0 => return Err(broken()),
                more => got += more,
            }
        }
        let plain = unpacked(&packed, part.size).map_err(|_| broken())?;
        if sum(&plain) == part.sum { Ok(plain) } else { Err(broken()) }
    }
}

/// Writes a piece of the row, which starts at `from`, into the files that it belongs to.
fn write(files: &[&Placed], piece: &[u8], from: u64, folder: &Path) -> Result<()> {
    let to = from + piece.len() as u64;
    for (name, start, size) in files.iter().filter(|file| touches(file, from, to)) {
        let (low, high) = (from.max(*start), to.min(start + size));
        let file = OpenOptions::new().write(true).open(folder.join(name))?;
        let (mut bytes, mut at) = (&piece[(low - from) as usize..(high - from) as usize], low - start);
        while !bytes.is_empty() {
            let written = file.seek_write(bytes, at)?;
            (bytes, at) = (&bytes[written..], at + written as u64);
        }
    }
    Ok(())
}

fn touches((_, start, size): &Placed, from: u64, to: u64) -> bool {
    *start < to && start + size > from
}

/// Tells whether something arrived whole.
fn sum(bytes: &[u8]) -> u64 {
    let word = |chunk: &[u8]| chunk.iter().fold(0, |word, byte| word << 8 | *byte as u64);
    bytes.chunks(8).fold(0xcbf2_9ce4_8422_2325, |sum: u64, chunk| (sum ^ word(chunk)).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(23))
}

fn unpacked(packed: &[u8], size: usize) -> windows::core::Result<Vec<u8>> {
    let (mut plain, mut tool, mut length) = (vec![0; size], DECOMPRESSOR_HANDLE::default(), 0);
    unsafe {
        CreateDecompressor(COMPRESS_ALGORITHM_LZMS, None, &mut tool)?;
        let done = Decompress(tool, Some(packed.as_ptr().cast()), packed.len(), Some(plain.as_mut_ptr().cast()), size, Some(&mut length));
        let _ = CloseDecompressor(tool);
        done?;
    }
    plain.truncate(length);
    Ok(plain)
}

/// Writes a copy of `program` to `out` that brings along the files of a folder.
#[cfg(any(test, feature = "pack"))]
pub fn pack(program: &Path, folder: &Path, out: &Path) -> Result<()> {
    use std::io::Write;

    fn find(folder: &Path, all: &mut Vec<std::path::PathBuf>) -> Result<()> {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() { find(&path, all)? } else { all.push(path) }
        }
        Ok(())
    }
    let mut paths = Vec::new();
    find(folder, &mut paths)?;
    // Programs that are alike pack better next to each other.
    let kind = |path: &std::path::PathBuf| (path.parent() != Some(folder), path.extension().map(|kind| kind.to_owned()), path.clone());
    paths.sort_by_cached_key(kind);

    let (mut row, mut list) = (Vec::new(), String::new());
    for path in &paths {
        let from = row.len();
        File::open(path)?.read_to_end(&mut row)?;
        let name = path.strip_prefix(folder).map_err(|_| broken())?.to_string_lossy();
        list += &format!("file\t{}\t{name}\n", row.len() - from);
    }
    let threads: Vec<_> = row.chunks(PART).collect();
    let packed: Vec<_> = threads.chunks(6).flat_map(|some| {
        std::thread::scope(|scope| {
            let all: Vec<_> = some.iter().map(|part| scope.spawn(|| packed(part))).collect();
            all.into_iter().map(|thread| thread.join().unwrap()).collect::<Vec<_>>()
        })
    }).collect();
    std::fs::copy(program, out)?;
    let mut out = OpenOptions::new().append(true).open(out)?;
    for (part, plain) in packed.into_iter().zip(row.chunks(PART)) {
        let part = part.map_err(Error::other)?;
        out.write_all(&part)?;
        list += &format!("part\t{}\t{}\t{}\n", part.len(), plain.len(), sum(plain));
    }
    out.write_all(list.as_bytes())?;
    out.write_all(&(list.len() as u64).to_le_bytes())?;
    out.write_all(&MARK)
}

#[cfg(any(test, feature = "pack"))]
fn packed(plain: &[u8]) -> windows::core::Result<Vec<u8>> {
    /// How far back it looks for something it has seen before.
    static REACH: u32 = 64 << 20;
    let (mut packed, mut tool, mut length) = (vec![0; plain.len() + 65536], COMPRESSOR_HANDLE::default(), 0);
    unsafe {
        CreateCompressor(COMPRESS_ALGORITHM_LZMS, None, &mut tool)?;
        SetCompressorInformation(tool, COMPRESS_INFORMATION_CLASS_BLOCK_SIZE, (&raw const REACH).cast(), 4)?;
        let done = Compress(tool, Some(plain.as_ptr().cast()), plain.len(), Some(packed.as_mut_ptr().cast()), packed.len(), &mut length);
        let _ = CloseCompressor(tool);
        done?;
    }
    packed.truncate(length);
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_arrive_whole_or_not_at_all() {
        let folder = std::env::temp_dir().join(format!("ksetup bundle {}", std::process::id()));
        let (from, to, out) = (folder.join("from"), folder.join("to"), folder.join("setup.exe"));
        std::fs::create_dir_all(from.join(r"deep\er")).unwrap();
        // The second one crosses the border between two parts, and the last one is empty.
        let long: Vec<u8> = (0..PART + 5000).map(|i| (i * i / 977) as u8).collect();
        let files: [(&str, &[u8]); 4] = [("a.exe", b"first"), (r"deep\b.bin", &long), (r"deep\er\c.txt", "käse".as_bytes()), ("d.txt", b"")];
        files.iter().for_each(|(name, bytes)| std::fs::write(from.join(name), bytes).unwrap());
        std::fs::write(folder.join("program.exe"), [7; 300]).unwrap();
        pack(&folder.join("program.exe"), &from, &out).unwrap();
        assert!(Bundle::open(&folder.join("program.exe")).is_none(), "a plain program brings nothing along");

        let (bundle, done) = (Bundle::open(&out).unwrap(), AtomicU64::new(0));
        bundle.unpack(&|_| true, &to, &done).unwrap();
        assert!(files.iter().all(|(name, bytes)| std::fs::read(to.join(name)).unwrap() == *bytes));
        assert_eq!((bundle.size(), done.into_inner(), bundle.names().count()), (long.len() as u64 + 10, long.len() as u64 + 10, 4));
        drop(bundle);

        let mut whole = std::fs::read(&out).unwrap();
        whole[5000] ^= 1;
        std::fs::write(&out, &whole).unwrap();
        assert!(Bundle::open(&out).unwrap().unpack(&|_| true, &to, &AtomicU64::new(0)).is_err(), "one wrong bit is noticed");
        std::fs::write(&out, &whole[..whole.len() - 1]).unwrap();
        assert!(Bundle::open(&out).is_none(), "half a download is no installer");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
