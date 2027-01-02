//! Writes sound into a FLAC file, which every player knows and nothing is lost in.
//! https://www.rfc-editor.org/rfc/rfc9639.html

use crate::sound::RATE;
use std::fs::File;
use std::io::{BufWriter, Result, Seek, SeekFrom, Write};
use std::path::Path;

/// Left and right at one moment.
pub type Pair = [i16; 2];
/// How many moments are packed together.
const BLOCK: usize = 4096;
/// Where the number of all moments stands in the file, together with what comes before it in the same bytes.
const COUNT_AT: u64 = 18;

pub struct Flac {
    file: BufWriter<File>,
    waiting: Vec<Pair>,
    blocks: u32,
    count: u64,
}

impl Flac {
    pub fn create(path: &Path) -> Result<Self> {
        let mut flac = Self { file: BufWriter::new(File::create(path)?), waiting: Vec::new(), blocks: 0, count: 0 };
        let mut head = Bits::default();
        b"fLaC".iter().for_each(|letter| head.put(*letter as u32, 8));
        // The last part before the sound, its kind, and how long it is.
        [(1, 1), (0, 7), (34, 24), (BLOCK as u32, 16), (BLOCK as u32, 16), (0, 24), (0, 24)].into_iter().for_each(|(value, bits)| head.put(value, bits));
        flac.file.write_all(&head.bytes)?;
        flac.file.write_all(&about(0))?;
        flac.file.write_all(&[0; 16])?;
        Ok(flac)
    }

    pub fn add(&mut self, pairs: impl Iterator<Item = Pair>) -> Result<()> {
        self.waiting.extend(pairs);
        while self.waiting.len() >= BLOCK {
            let rest = self.waiting.split_off(BLOCK);
            let block = std::mem::replace(&mut self.waiting, rest);
            self.write(&block)?;
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        let rest = std::mem::take(&mut self.waiting);
        if !rest.is_empty() {
            self.write(&rest)?;
        }
        self.file.seek(SeekFrom::Start(COUNT_AT))?;
        self.file.write_all(&about(self.count))?;
        self.file.flush()
    }

    fn write(&mut self, block: &[Pair]) -> Result<()> {
        self.file.write_all(&packed(block, self.blocks))?;
        self.blocks += 1;
        self.count += block.len() as u64;
        Ok(())
    }
}

/// Moments in a second, two sides with sixteen bits, and how many moments there are.
fn about(count: u64) -> [u8; 8] {
    ((RATE as u64) << 44 | 1 << 41 | 15 << 36 | count).to_be_bytes()
}

#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    held: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, bits: u32) {
        self.held = self.held << bits | (value as u64 & ((1 << bits) - 1));
        self.count += bits;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.held >> self.count) as u8);
        }
    }

    fn put_signed(&mut self, value: i32, bits: u32) {
        self.put(value as u32, bits);
    }

    /// As many zeros, and a one.
    fn put_row(&mut self, mut count: u32) {
        while count >= 32 {
            self.put(0, 32);
            count -= 32;
        }
        self.put(1, count + 1);
    }

    fn fill_up(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

/// How one side is written with the fewest bits.
struct Plan<'a> {
    sound: &'a [i32],
    /// How many bits each moment would need by itself.
    bits: u32,
    way: Way,
    cost: usize,
}

enum Way {
    Still,
    Plain,
    /// What is left once each moment was guessed from so many before it, and how it is divided: the power of two, and the number for each part.
    Guessed { before: usize, left: Vec<u32>, halves: u32, parts: Vec<u32> },
}

/// Small numbers either side of zero become small ones without a sign.
fn folded(x: i32) -> u32 {
    (x << 1 ^ x >> 31) as u32
}

/// The best number of low bits for a part, and what the part costs with it.
fn best(part: &[u32]) -> (u32, usize) {
    /// Fifteen means something else.
    const MOST: u32 = 14;
    let mean = part.iter().map(|x| *x as u64).sum::<u64>() / part.len().max(1) as u64;
    let guess = (mean + 1).ilog2();
    (guess.saturating_sub(1)..=guess + 1)
        .map(|low| low.min(MOST))
        .map(|low| (low, part.iter().map(|x| (x >> low) as usize + 1 + low as usize).sum()))
        .min_by_key(|(_, cost)| *cost)
        .unwrap()
}

impl<'a> Plan<'a> {
    fn new(sound: &'a [i32], bits: u32) -> Self {
        const BEFORE: usize = 4;
        const HALVES: u32 = 4;
        if sound.iter().all(|x| *x == sound[0]) {
            return Self { sound, bits, way: Way::Still, cost: bits as usize };
        }
        let mut plan = Self { sound, bits, way: Way::Plain, cost: bits as usize * sound.len() };
        let (mut left, mut guessed): (_, Option<(u64, usize, Vec<u32>)>) = (sound.to_vec(), None);
        for before in 0..=BEFORE.min(sound.len() - 1) {
            if before > 0 {
                (before..left.len()).rev().for_each(|i| left[i] -= left[i - 1]);
            }
            let size: u64 = left[before..].iter().map(|x| x.unsigned_abs() as u64).sum::<u64>() * 1000 / (sound.len() - before) as u64;
            if guessed.as_ref().is_none_or(|(least, ..)| size < *least) {
                guessed = Some((size, before, left[before..].iter().map(|x| folded(*x)).collect()));
            }
        }
        let Some((_, before, left)) = guessed else { return plan };
        for halves in (0..=HALVES).filter(|halves| sound.len() % (1 << halves) == 0 && sound.len() >> halves > BEFORE) {
            let long = sound.len() >> halves;
            let parts: Vec<_> = (0..1 << halves).map(|i| best(&left[(i * long).saturating_sub(before)..(i + 1) * long - before])).collect();
            let cost = before * bits as usize + 6 + parts.iter().map(|(_, cost)| cost + 4).sum::<usize>();
            if cost < plan.cost {
                (plan.cost, plan.way) = (cost, Way::Guessed { before, left: Vec::new(), halves, parts: parts.into_iter().map(|(low, _)| low).collect() });
            }
        }
        if let Way::Guessed { left: own, .. } = &mut plan.way {
            *own = left;
        }
        plan
    }

    fn write(&self, out: &mut Bits) {
        let kind = match &self.way {
            Way::Still => 0,
            Way::Plain => 1,
            Way::Guessed { before, .. } => 8 + *before as u32,
        };
        out.put(kind << 1, 8);
        match &self.way {
            Way::Still => out.put_signed(self.sound[0], self.bits),
            Way::Plain => self.sound.iter().for_each(|x| out.put_signed(*x, self.bits)),
            Way::Guessed { before, left, halves, parts } => {
                self.sound[..*before].iter().for_each(|x| out.put_signed(*x, self.bits));
                out.put(*halves, 6);
                let (long, mut left) = (self.sound.len() >> halves, left.iter());
                for (i, low) in parts.iter().enumerate() {
                    out.put(*low, 4);
                    for x in left.by_ref().take(if i == 0 { long - before } else { long }) {
                        out.put_row(x >> low);
                        out.put(*x, *low);
                    }
                }
            }
        }
    }
}

fn packed(block: &[Pair], number: u32) -> Vec<u8> {
    let side = |of: fn(&Pair) -> i32| block.iter().map(of).collect::<Vec<i32>>();
    let left = side(|pair| pair[0] as i32);
    let right = side(|pair| pair[1] as i32);
    let middle = side(|pair| (pair[0] as i32 + pair[1] as i32) >> 1);
    let apart = side(|pair| pair[0] as i32 - pair[1] as i32);
    let [left, right, middle] = [&left, &right, &middle].map(|sound| Plan::new(sound, 16));
    let apart = Plan::new(&apart, 17);
    let ways = [(1, &left, &right), (8, &left, &apart), (9, &apart, &right), (10, &middle, &apart)];
    let (sides, first, second) = ways.into_iter().min_by_key(|(_, first, second)| first.cost + second.cost).unwrap();
    let mut out = Bits::default();
    out.put(0xFFF8, 16);
    let is_whole = block.len() == BLOCK;
    // How many moments, 48000 in a second, which sides, sixteen bits.
    [(if is_whole { 12 } else { 7 }, 4), (10, 4), (sides, 4), (4, 3), (0, 1)].into_iter().for_each(|(value, bits)| out.put(value, bits));
    put_number(&mut out, number);
    if !is_whole {
        out.put(block.len() as u32 - 1, 16);
    }
    let check = rest(&out.bytes, 8, 0x07);
    out.put(check, 8);
    first.write(&mut out);
    second.write(&mut out);
    out.fill_up();
    let check = rest(&out.bytes, 16, 0x8005);
    out.put(check, 16);
    out.bytes
}

/// Written as letters are in UTF-8, but up to 31 bits long.
fn put_number(out: &mut Bits, number: u32) {
    if number < 0x80 {
        return out.put(number, 8);
    }
    let more = (1..6).find(|more| number >> (more * 5 + 6) == 0).unwrap_or(5);
    out.put(0xFFu32 << (7 - more - 1) & 0xFF & !(1 << (6 - more)) | number >> (more * 6), 8);
    (0..more).rev().for_each(|i| out.put(0x80 | (number >> (i * 6) & 0x3F), 8));
}

/// What a check finds wrong later if any bit has changed.
fn rest(bytes: &[u8], wide: u32, turn: u32) -> u32 {
    let (top, all) = (1 << (wide - 1), ((1u64 << wide) - 1) as u32);
    bytes.iter().fold(0, |rest, byte| {
        (0..8).fold(rest ^ (*byte as u32) << (wide - 8), |rest, _| if rest & top != 0 { rest << 1 ^ turn } else { rest << 1 } & all)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::songs::{Song, Source};

    fn there_and_back(name: &str, sound: &[Pair]) -> u64 {
        let path = std::env::temp_dir().join(format!("kit {name} {}.flac", std::process::id()));
        let mut flac = Flac::create(&path).unwrap();
        sound.chunks(1111).for_each(|part| flac.add(part.iter().copied()).unwrap());
        flac.finish().unwrap();
        let mut song = Song::open(&path).unwrap();
        assert_eq!((song.rate(), (song.length.as_secs_f64() * RATE as f64).round() as usize), (RATE, sound.len()), "{name}");
        let mut read = Vec::new();
        while song.more(&mut read) {}
        let long = std::fs::metadata(&path).unwrap().len();
        std::fs::remove_file(path).unwrap();
        assert_eq!(read.len(), sound.len(), "{name}");
        let wrong = read.iter().zip(sound).position(|(read, own)| read.map(|x| (x * 32768.0) as i16) != *own);
        assert_eq!(wrong, None, "{name}");
        long
    }

    #[test]
    fn nothing_is_lost() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as i16
        };
        let wild: Vec<Pair> = (0..10_000).map(|_| [noise(), noise()]).collect();
        let edges: Vec<Pair> = (0..9_000).map(|i| if i / 3 % 2 == 0 { [i16::MIN, i16::MAX] } else { [i16::MAX, i16::MIN] }).collect();
        let tone: Vec<Pair> = (0..48_000).map(|i| [((i as f32 * 0.05).sin() * 9000.0) as i16; 2]).collect();
        let apart: Vec<Pair> = tone.iter().map(|pair| [pair[0], noise() / 800]).collect();
        there_and_back("wild", &wild);
        there_and_back("edges", &edges);
        there_and_back("apart", &apart);
        assert!(there_and_back("tone", &tone) < 48_000 * 4 / 4);
        assert!(there_and_back("still", &[[0; 2]; 100_000]) < 1000);
        for count in [1, 2, 4, 5, 16, 17, 4095, 4097] {
            there_and_back("short", &wild[..count]);
        }
    }

    #[test]
    fn numbers_are_written_like_letters() {
        for number in [0x7F, 0x80, 0x7FF, 0x800, 0xFFFF, 0x10000, 0x10FFFF] {
            let mut out = Bits::default();
            put_number(&mut out, number);
            let Some(letter) = char::from_u32(number) else { continue };
            assert_eq!(out.bytes, letter.to_string().as_bytes(), "{number:x}");
        }
    }

    #[test]
    fn checks_are_the_known_ones() {
        assert_eq!((rest(b"123456789", 8, 0x07), rest(b"123456789", 16, 0x8005)), (0xF4, 0xFEE8));
    }
}
