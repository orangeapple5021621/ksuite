//! Songs in the format that Sun's computers wrote, which Windows' player does not know: a short head, then plain samples.

use crate::feed::Sound;
use crate::synth::RATE;
use std::path::Path;
use std::time::Duration;

const MARK: &[u8] = b".snd";
/// Everything that has to be in the head.
const HEAD: usize = 24;

/// How a sample is written, by the number in the head.
#[derive(Clone, Copy)]
enum Code {
    Telephone,
    Whole(usize),
    Single,
    Double,
    EuropeanTelephone,
}

impl Code {
    fn of(number: u32) -> Option<Self> {
        Some(match number {
            1 => Self::Telephone,
            2..=5 => Self::Whole(number as usize - 1),
            6 => Self::Single,
            7 => Self::Double,
            27 => Self::EuropeanTelephone,
            _ => return None,
        })
    }

    fn size(self) -> usize {
        match self {
            Self::Telephone | Self::EuropeanTelephone => 1,
            Self::Whole(size) => size,
            Self::Single => 4,
            Self::Double => 8,
        }
    }

    fn read(self, bytes: &[u8]) -> i16 {
        let loud = |x: f64| (x * 32767.0).clamp(-32768.0, 32767.0) as i16;
        match self {
            Self::Telephone => {
                let byte = !bytes[0];
                let size = ((((byte & 15) as i16) << 3) + 132) << (byte >> 4 & 7);
                if byte & 128 != 0 { 132 - size } else { size - 132 }
            }
            Self::EuropeanTelephone => {
                let byte = bytes[0] ^ 0x55;
                let (fine, rough) = (((byte & 15) as i16) << 4, byte >> 4 & 7);
                let size = if rough == 0 { fine + 8 } else { (fine + 264) << (rough - 1) };
                if byte & 128 != 0 { size } else { -size }
            }
            Self::Whole(1) => (bytes[0] as i16) << 8,
            Self::Whole(_) => i16::from_be_bytes([bytes[0], bytes[1]]),
            Self::Single => loud(f32::from_be_bytes(bytes.try_into().unwrap_or_default()) as f64),
            Self::Double => loud(f64::from_be_bytes(bytes.try_into().unwrap_or_default())),
        }
    }
}

pub struct Song {
    /// For both ears, as often a second as the file has them.
    samples: Vec<[i16; 2]>,
    rate: f64,
    /// Where it is, in samples of the file.
    at: f64,
}

impl Song {
    pub fn open(path: &Path) -> Option<Self> {
        Self::read(&std::fs::read(path).ok()?)
    }

    fn read(file: &[u8]) -> Option<Self> {
        let number = |at: usize| Some(u32::from_be_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let (start, size, code, rate, ears) = (number(4)? as usize, number(8)? as usize, Code::of(number(12)?)?, number(16)?, number(20)? as usize);
        if !file.starts_with(MARK) || start < HEAD || !(1000..=400_000).contains(&rate) || !(1..=8).contains(&ears) {
            return None;
        }
        // Who did not know the size beforehand wrote the greatest number there is.
        let sound = file.get(start..)?;
        let sound = &sound[..size.min(sound.len())];
        let both = |bytes: &[u8]| {
            let ear = |ear: usize| code.read(&bytes[ear * code.size()..(ear + 1) * code.size()]);
            [ear(0), ear(1.min(ears - 1))]
        };
        let samples: Vec<_> = sound.chunks_exact(code.size() * ears).map(both).collect();
        (!samples.is_empty()).then_some(Self { samples, rate: rate as f64, at: 0.0 })
    }
}

impl Sound for Song {
    fn length(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / self.rate)
    }

    fn go(&mut self, to: Duration) {
        self.at = to.as_secs_f64() * self.rate;
    }

    fn read(&mut self, out: &mut [[i16; 2]]) -> usize {
        let step = self.rate / RATE as f64;
        let mut count = 0;
        for place in out {
            let Some(here) = self.samples.get(self.at as usize) else { break };
            let (next, part) = (self.samples.get(self.at as usize + 1).unwrap_or(here), self.at.fract());
            *place = [0, 1].map(|ear| (here[ear] as f64 + (next[ear] as f64 - here[ear] as f64) * part) as i16);
            self.at += step;
            count += 1;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(code: u32, rate: u32, ears: u32, sound: &[u8]) -> Vec<u8> {
        let head = [28, u32::MAX, code, rate, ears].map(u32::to_be_bytes).concat();
        [MARK, &head, b"note", sound].concat()
    }

    #[test]
    fn samples_are_read() {
        let first = |code, ears, sound: &[u8]| Song::read(&file(code, 8000, ears, sound)).unwrap().samples[0];
        assert_eq!((first(3, 2, &[1, 2, 0xFF, 0xFE]), first(2, 1, &[0x81])), ([258, -2], [-32512, -32512]));
        assert_eq!((first(4, 1, &[1, 2, 3])[0], first(6, 1, &0.5f32.to_be_bytes())[0], first(7, 1, &(-2f64).to_be_bytes())[0]), (258, 16383, -32768));
        assert_eq!([0xFF, 0x7F, 0x80, 0x00].map(|byte| first(1, 1, &[byte])[0]), [0, 0, 32124, -32124]);
        assert_eq!([0xD5, 0x55, 0xAA, 0x2A].map(|byte| first(27, 1, &[byte])[0]), [8, -8, 32256, -32256]);
    }

    #[test]
    fn it_lasts_as_long_as_it_should() {
        let mut song = Song::read(&file(3, RATE as u32 / 2, 1, &[0, 0, 0, 100, 0, 0, 0, 100])).unwrap();
        let mut out = [[0; 2]; 20];
        assert_eq!((song.read(&mut out), song.read(&mut out)), (8, 0));
        assert_eq!(out[..4].iter().map(|ears| ears[0]).collect::<Vec<_>>(), [0, 50, 100, 50]);
        song.go(song.length() / 2);
        assert_eq!(song.read(&mut out), 4);
    }

    #[test]
    fn anything_else_is_refused() {
        assert!([file(99, 8000, 1, &[1]), file(3, 8000, 0, &[1, 2]), file(3, 8000, 1, &[]), b"RIFF".to_vec(), b".snd".to_vec()].iter().all(|file| Song::read(file).is_none()));
    }
}
