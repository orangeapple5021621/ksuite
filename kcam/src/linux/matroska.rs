//! Pictures and sound on their way to the program that presses them, each with its own moment: Matroska, which needs no way back.

use std::io::{Result, Write};

/// Ten thousand moments in a second.
const SCALE: u64 = 100_000;
/// Where a length is not known yet.
const OPEN: [u8; 8] = [0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];

pub struct Video {
    /// `V_MJPEG`, or plain pictures with this name.
    pub plain: Option<[u8; 4]>,
    pub size: (u32, u32),
    pub speed: u32,
    pub is_full: bool,
    pub is_wide: bool,
}

fn element(id: u32, content: &[u8]) -> Vec<u8> {
    let mut all: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|byte| *byte == 0).collect();
    all.extend((content.len() as u64 | 1 << 56).to_be_bytes());
    all.extend(content);
    all
}

fn number(id: u32, number: u64) -> Vec<u8> {
    element(id, &number.to_be_bytes())
}

fn all(id: u32, parts: &[Vec<u8>]) -> Vec<u8> {
    element(id, &parts.concat())
}

/// What everything starts with. Sound has two channels of sixteen bits.
pub fn head(video: &Video, sound: Option<u32>) -> Vec<u8> {
    let own = [number(0x4286, 1), number(0x42F7, 1), number(0x42F2, 4), number(0x42F3, 8), element(0x4282, b"matroska"), number(0x4287, 4), number(0x4285, 2)];
    let about = [number(0x2AD7B1, SCALE), element(0x4D80, b"K Suite"), element(0x5741, b"K Suite")];
    let colours = [number(0x55B1, if video.is_wide { 1 } else { 6 }), number(0x55B9, if video.is_full { 2 } else { 1 })];
    let mut shape = vec![number(0xB0, video.size.0 as u64), number(0xBA, video.size.1 as u64), all(0x55B0, &colours)];
    shape.extend(video.plain.map(|name| element(0x2EB524, &name)));
    let track = |at: u64, kind: u64, name: &str| vec![number(0xD7, at), number(0x73C5, at), number(0x83, kind), number(0x9C, 0), element(0x86, name.as_bytes())];
    let mut seen = track(1, 1, if video.plain.is_some() { "V_UNCOMPRESSED" } else { "V_MJPEG" });
    seen.extend([number(0x23E383, 1_000_000_000 / video.speed.max(1) as u64), all(0xE0, &shape)]);
    let mut tracks = vec![all(0xAE, &seen)];
    if let Some(rate) = sound {
        let mut heard = track(2, 2, "A_PCM/INT/LIT");
        heard.push(all(0xE1, &[element(0xB5, &(rate as f32).to_be_bytes()), number(0x9F, 2), number(0x6264, 16)]));
        tracks.push(all(0xAE, &heard));
    }
    [all(0x1A45DFA3, &own), 0x18538067u32.to_be_bytes().to_vec(), OPEN.to_vec(), all(0x1549A966, &about), all(0x1654AE6B, &tracks)].concat()
}

#[derive(Clone, Copy)]
pub enum Track {
    Picture = 1,
    Sound = 2,
}

/// `at` counts in tenths of a microsecond.
pub fn write(out: &mut impl Write, track: Track, at: i64, content: &[u8]) -> Result<()> {
    /// The picture can be understood without the ones before it.
    const ALONE: u8 = 0x80;
    let moment = number(0xE7, at.max(0) as u64 * 100 / SCALE);
    // Each has a group of its own, so that its moment never has to be counted from another one's.
    let block = [0x80 | track as u8, 0, 0, ALONE];
    let long = |count: usize| (count as u64 | 1 << 56).to_be_bytes();
    let inside = moment.len() + 1 + 8 + block.len() + content.len();
    let mut start = 0x1F43B675u32.to_be_bytes().to_vec();
    start.extend(long(inside));
    start.extend(moment);
    start.push(0xA3);
    start.extend(long(block.len() + content.len()));
    start.extend(block);
    out.write_all(&start)?;
    out.write_all(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The elements in there, each with what it holds.
    fn taken_apart(mut bytes: &[u8]) -> Vec<(u32, &[u8])> {
        let mut found = Vec::new();
        while !bytes.is_empty() {
            let wide = bytes[0].leading_zeros() as usize + 1;
            let id = bytes[..wide].iter().fold(0, |sum, byte| sum << 8 | *byte as u32);
            assert_eq!(bytes[wide], 1, "{id:X}");
            let long = u64::from_be_bytes(bytes[wide..wide + 8].try_into().unwrap()) & !(1 << 56);
            let rest = &bytes[wide + 8..];
            if bytes[wide..wide + 8] == OPEN {
                found.push((id, rest));
                return found;
            }
            let (own, others) = rest.split_at(long as usize);
            found.push((id, own));
            bytes = others;
        }
        found
    }

    #[test]
    fn everything_is_as_long_as_it_says() {
        let video = Video { plain: Some(*b"NV12"), size: (640, 480), speed: 30, is_full: false, is_wide: true };
        let mut bytes = head(&video, Some(48000));
        write(&mut bytes, Track::Picture, 0, &[1; 100]).unwrap();
        write(&mut bytes, Track::Sound, 12_345_678, &[2; 8]).unwrap();
        let outer = taken_apart(&bytes);
        assert_eq!(outer.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [0x1A45DFA3, 0x18538067]);
        let inner = taken_apart(outer[1].1);
        assert_eq!(inner.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [0x1549A966, 0x1654AE6B, 0x1F43B675, 0x1F43B675]);
        assert_eq!(taken_apart(inner[1].1).len(), 2);
        let last = taken_apart(inner[3].1);
        assert_eq!(u64::from_be_bytes(last[0].1.try_into().unwrap()), 12_345);
        assert_eq!(last[1].1, [0x82, 0, 0, 0x80, 2, 2, 2, 2, 2, 2, 2, 2]);
    }
}
