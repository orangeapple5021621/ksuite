//! Songs that are only written down: which note begins when, on which instrument. `synth` plays them.

/// What happens on one of the sixteen channels, after how many seconds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Moment {
    pub at: f64,
    pub channel: u8,
    pub what: What,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    /// A key goes down this hard, or up at 0.
    Key(u8, u8),
    /// Such as how loud a channel is, and what its pedal does.
    Control(u8, u8),
    Instrument(u8),
    /// From -1 to 1.
    Bend(f32),
}

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (first, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(first)
    }

    fn byte(&mut self) -> Option<u8> {
        self.take(1).map(|one| one[0])
    }

    fn number(&mut self, count: usize) -> Option<usize> {
        self.take(count).map(|all| all.iter().fold(0, |number, byte| number << 8 | *byte as usize))
    }

    /// Seven bits in each byte, and the eighth says that more follow.
    fn length(&mut self) -> Option<usize> {
        let mut length = 0;
        for _ in 0..4 {
            let byte = self.byte()?;
            length = length << 7 | (byte & 0x7F) as usize;
            if byte < 0x80 {
                return Some(length);
            }
        }
        None
    }

    /// The next part of a file: its name, and what is in it.
    fn part(&mut self) -> Option<(&'a [u8], Bytes<'a>)> {
        let name = self.take(4)?;
        let long = self.number(4)?.min(self.0.len());
        Some((name, Bytes(self.take(long)?)))
    }
}

/// How fast it goes from a place on, in millionths of a second for a beat.
type Tempo = (u64, f64);

/// Reads a song. `None` if it is none.
pub fn read(bytes: &[u8]) -> Option<Vec<Moment>> {
    // Windows' own kind has it in a wrapper.
    let at = if bytes.starts_with(b"RIFF") { bytes.windows(4).take(4096).position(|name| name == b"MThd")? } else { 0 };
    let mut file = Bytes(&bytes[at..]);
    let (name, mut head) = file.part()?;
    let (_, _, beat) = (head.number(2)?, head.number(2)?, head.number(2)?);
    if name != b"MThd" || beat == 0 {
        return None;
    }
    let (mut moments, mut tempos) = (Vec::new(), Vec::new());
    while let Some((name, track)) = file.part() {
        if name == b"MTrk" {
            read_track(track, &mut moments, &mut tempos);
        }
    }
    moments.sort_by_key(|(at, _)| *at);
    tempos.sort_by_key(|(at, _): &Tempo| *at);
    if moments.is_empty() {
        return None;
    }
    // Either it counts parts of a beat, or parts of the pictures of a film.
    let film = (beat & 0x8000 != 0).then(|| 1.0 / ((256 - (beat >> 8)) as f64 * (beat & 255).max(1) as f64));
    let (mut now, mut from, mut each) = (0.0, 0, film.unwrap_or(0.5 / beat as f64));
    let mut tempos = tempos.into_iter().filter(|_| film.is_none()).peekable();
    let timed = moments.into_iter().map(|(at, moment)| {
        while let Some((changes, tempo)) = tempos.next_if(|(changes, _)| *changes <= at) {
            now += (changes - from) as f64 * each;
            (from, each) = (changes, tempo / 1e6 / beat as f64);
        }
        Moment { at: now + (at - from) as f64 * each, ..moment }
    });
    Some(timed.collect())
}

/// Goes as far as it is undamaged.
fn read_track(mut track: Bytes, moments: &mut Vec<(u64, Moment)>, tempos: &mut Vec<Tempo>) -> Option<()> {
    let (mut at, mut kind) = (0u64, 0);
    loop {
        at += track.length()? as u64;
        let mut first = track.byte()?;
        // A byte that begins nothing goes on with what came before.
        if first >= 0x80 {
            kind = first;
            if kind < 0xF0 {
                first = track.byte()?;
            }
        }
        let channel = kind & 15;
        let what = match kind >> 4 {
            8 => {
                track.byte()?;
                What::Key(first & 127, 0)
            }
            9 => What::Key(first & 127, track.byte()? & 127),
            11 => What::Control(first & 127, track.byte()? & 127),
            12 => What::Instrument(first & 127),
            14 => What::Bend(((track.byte()? as i32 & 127) << 7 | first as i32 & 127) as f32 / 8192.0 - 1.0),
            10 => {
                track.byte()?;
                continue;
            }
            13 => continue,
            _ => {
                let about = if kind == 0xFF { track.byte()? } else { 0 };
                let long = track.length()?;
                let told = track.take(long)?;
                match (kind, about, told) {
                    (0xFF, 0x2F, _) => return Some(()),
                    (0xFF, 0x51, [a, b, c]) => tempos.push((at, ((*a as u32) << 16 | (*b as u32) << 8 | *c as u32).max(1) as f64)),
                    _ => {}
                }
                continue;
            }
        };
        moments.push((at, Moment { at: 0.0, channel, what }));
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn file(beat: u16, tracks: &[&[u8]]) -> Vec<u8> {
        let mut file = [b"MThd", &[0, 0, 0, 6, 0, 1, 0, tracks.len() as u8][..], &beat.to_be_bytes()].concat();
        tracks.iter().for_each(|track| file.extend([&b"MTrk"[..], &(track.len() as u32).to_be_bytes(), track].concat()));
        file
    }

    #[test]
    fn moments_have_their_time() {
        // A beat of half a second, which takes a whole one from the second beat on.
        let tempo = [0x60, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40, 0, 0xFF, 0x2F, 0];
        let notes = [0, 0xC1, 5, 0x60, 0x91, 60, 100, 0x60, 60, 0, 0x81, 0x40, 0xE1, 0, 0x60, 0, 0xF0, 2, 1, 0xF7, 0, 0xFF, 0x2F, 0];
        let song = read(&file(0x60, &[&tempo, &notes])).unwrap();
        let at = |at: f64, what: What| Moment { at, channel: 1, what };
        assert_eq!(song, [at(0.0, What::Instrument(5)), at(0.5, What::Key(60, 100)), at(1.5, What::Key(60, 0)), at(3.5, What::Bend(0.5))]);
        let wrapped = [&b"RIFF\0\0\0\0RMIDdata\0\0\0\0"[..], &file(0x60, &[&notes])].concat();
        assert_eq!(read(&wrapped).unwrap().last().unwrap().at, 2.0);
        assert!(read(b"RIFFabc").is_none() && read(b"").is_none() && read(&file(0, &[&notes])).is_none());
    }

    #[test]
    fn songs_of_windows_are_read() {
        let folder = std::path::PathBuf::from(std::env::var_os("windir").unwrap()).join("Media");
        for file in ["flourish.mid", "onestop.mid", "town.mid"].map(|name| folder.join(name)).iter().filter(|path| path.exists()) {
            let song = read(&std::fs::read(file).unwrap()).unwrap();
            let keys = |is_down: bool| song.iter().filter(|moment| matches!(moment.what, What::Key(_, hard) if (hard > 0) == is_down)).count();
            assert!(song.len() > 100 && song.last().unwrap().at > 10.0 && song.is_sorted_by_key(|moment| moment.at));
            assert_eq!(keys(true), keys(false), "{}", file.display());
        }
    }

    #[test]
    fn damaged_songs_bring_nothing_down() {
        let whole = file(0x60, &[&[0, 0xC1, 5, 0x60, 0x91, 60, 100, 0x60, 60, 0, 0, 0xFF, 0x2F, 0]]);
        for at in 0..whole.len() {
            for bit in 0..8 {
                let mut other = whole.clone();
                other[at] ^= 1 << bit;
                read(&other);
            }
            read(&whole[..at]);
        }
    }
}
