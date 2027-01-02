//! Music from a CD. Windows shows each song of one as a small file, which only says where on the disc it is.

use crate::sound::Sound;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::IO::DeviceIoControl;

/// So many parts of a disc are a second, and so many samples are in each.
const PARTS: u32 = 75;
const SAMPLES: usize = 588;
/// `IOCTL_CDROM_RAW_READ`
const READ_RAW: u32 = 0x2403E;
/// Drives give no more at once.
const AT_ONCE: u32 = 20;

pub struct Song {
    drive: File,
    first: u32,
    count: u32,
    /// In samples from the beginning of the song.
    at: u64,
    /// The parts that were read last, and which the first of them is.
    read: (u32, Vec<[i16; 2]>),
    misses: u32,
}

/// Where a song begins on the disc and how long it is, both in parts.
fn place(file: &[u8]) -> Option<(u32, u32)> {
    let long = |at: usize| file.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]));
    (file.starts_with(b"RIFF") && file.get(8..12) == Some(b"CDDA")).then_some((long(28)?, long(32)?))
}

impl Song {
    pub fn open(path: &Path) -> std::io::Result<Self> {
        const NO_SONG: std::io::ErrorKind = std::io::ErrorKind::InvalidData;
        let (first, count) = place(&std::fs::read(path)?).ok_or(NO_SONG)?;
        let drive = path.to_str().and_then(|path| path.get(..2)).filter(|drive| drive.ends_with(':')).ok_or(NO_SONG)?;
        Ok(Self { drive: File::open(format!(r"\\.\{drive}"))?, first, count, at: 0, read: (0, Vec::new()), misses: 0 })
    }

    /// Reads the next parts. A scratch is silent, but after many of them the disc is gone.
    fn fetch(&mut self, part: u32) -> bool {
        const MOST: u32 = 12;
        #[repr(C)]
        struct Wish {
            from: i64,
            count: u32,
            /// Music, and not files.
            kind: u32,
        }
        const MUSIC: u32 = 2;
        const PLAIN: i64 = 2048;
        let count = AT_ONCE.min(self.count - part);
        let wish = Wish { from: (self.first + part) as i64 * PLAIN, count, kind: MUSIC };
        let mut samples = vec![[0i16; 2]; count as usize * SAMPLES];
        let mut given = 0;
        let size = (samples.len() * 4) as u32;
        let is_read = (0..3).any(|_| unsafe { DeviceIoControl(HANDLE(self.drive.as_raw_handle()), READ_RAW, Some((&raw const wish).cast()), size_of::<Wish>() as u32, Some(samples.as_mut_ptr().cast()), size, Some(&mut given), None) }.is_ok());
        self.misses = if is_read { 0 } else { self.misses + 1 };
        if !is_read {
            samples.fill([0; 2]);
        }
        self.read = (part, samples);
        self.misses < MOST
    }
}

impl Sound for Song {
    fn length(&self) -> Duration {
        Duration::from_secs_f64(self.count as f64 / PARTS as f64)
    }

    fn go(&mut self, to: Duration) {
        self.at = (to.as_secs_f64() * PARTS as f64 * SAMPLES as f64) as u64;
    }

    fn read(&mut self, out: &mut [[i16; 2]]) -> usize {
        let mut done = 0;
        while done < out.len() {
            let part = (self.at / SAMPLES as u64) as u32;
            if part >= self.count {
                break;
            }
            let (first, samples) = &self.read;
            let from = self.at.checked_sub(*first as u64 * SAMPLES as u64).map(|from| from as usize).filter(|from| *from < samples.len());
            let Some(from) = from else {
                if !self.fetch(part) {
                    break;
                }
                continue;
            };
            let count = (samples.len() - from).min(out.len() - done);
            out[done..done + count].copy_from_slice(&samples[from..from + count]);
            done += count;
            self.at += count as u64;
        }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_small_file_says_where_a_song_is() {
        let mut file = b"RIFF\x24\0\0\0CDDAfmt \x18\0\0\0\x01\0\x03\0".to_vec();
        file.extend([1, 2, 3, 4, 0x10, 0x27, 0, 0, 0x94, 0x11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(place(&file), Some((10000, 4500)));
        assert!(place(b"RIFF\0\0\0\0WAVE").is_none() && place(&file[..30]).is_none());
        assert!(Song::open(Path::new("C:/Windows/win.ini")).is_err());
    }
}
