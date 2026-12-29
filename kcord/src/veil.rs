//! What pictures and films say in secret: where they were made, when, and with which camera. It is wiped while they
//! go out; the files on this PC stay as they are. The picture itself doesn't change by a single point.

use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Result, Seek, SeekFrom};

/// What a file looks like to others.
#[derive(Default, PartialEq, Debug)]
pub struct Veil {
    /// Other bytes for some places, in their order.
    pub patches: Vec<(u64, Vec<u8>)>,
    /// How long the file is. What some cameras hide behind the picture is left out.
    pub len: u64,
}

/// More than this is nothing anybody would hide in one piece.
const MOST: u64 = 64 << 20;

impl Veil {
    /// Files that are neither pictures nor films, or broken, stay as they are.
    pub fn of(file: &mut File) -> Result<Self> {
        let len = file.metadata()?.len();
        let mut veil = Self { patches: Vec::new(), len };
        let mut start = [0; 12];
        let known = file.read_exact(&mut start).is_ok();
        file.rewind()?;
        let mut from = BufReader::with_capacity(1 << 16, &mut *file);
        let done = match &start {
            _ if !known => Ok(()),
            [0xFF, 0xD8, 0xFF, ..] => veil.jpeg(&mut from),
            [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => veil.png(&mut from),
            [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P'] => veil.webp(&mut from),
            [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] if !matches!(brand, b"heic" | b"heix" | b"mif1" | b"avif") => veil.film(&mut from, 0, len),
            _ => Ok(()),
        };
        file.rewind()?;
        Ok(if done.is_ok() { veil } else { Self { patches: Vec::new(), len } })
    }

    /// Puts what others may see into a `part` that was read from `at`.
    pub fn cover(&self, at: u64, part: &mut [u8]) {
        let end = at + part.len() as u64;
        for (from, bytes) in self.patches.iter().filter(|(from, bytes)| *from < end && from + bytes.len() as u64 > at) {
            let (low, high) = ((*from).max(at), (from + bytes.len() as u64).min(end));
            part[(low - at) as usize..(high - at) as usize].copy_from_slice(&bytes[(low - from) as usize..(high - from) as usize]);
        }
    }

    fn put(&mut self, at: u64, bytes: Vec<u8>) {
        self.patches.push((at, bytes));
    }

    fn jpeg(&mut self, from: &mut (impl Read + Seek)) -> Result<()> {
        const START: u8 = 0xDA;
        const END: u8 = 0xD9;
        from.seek(SeekFrom::Start(2))?;
        let mut at = 2;
        loop {
            let [mark, kind] = take(from)?;
            at += 2;
            if mark != 0xFF {
                return Err(ErrorKind::InvalidData.into());
            }
            match kind {
                END => {
                    self.len = at;
                    return Ok(());
                }
                0xFF => {
                    // Marks may have more of these before them.
                    from.seek_relative(-1)?;
                    at -= 1;
                    continue;
                }
                0x01 | 0xD0..=0xD8 => continue,
                _ => {}
            }
            let size = u16::from_be_bytes(take(from)?).checked_sub(2).ok_or(ErrorKind::InvalidData)? as u64;
            at += 2;
            let mut data = vec![0; size as usize];
            from.read_exact(&mut data)?;
            let is_index = kind == 0xE2 && data.starts_with(b"MPF\0");
            if matches!(kind, 0xE1 | 0xED | 0xFE) || is_index {
                self.put(at, upright(&data));
            }
            at += size;
            // The picture's points follow, without a length. In them this byte always has another one behind it.
            while kind == START {
                if take::<1>(from)?[0] != 0xFF {
                    at += 1;
                    continue;
                }
                match take::<1>(from)?[0] {
                    0 | 0xD0..=0xD7 => at += 2,
                    0xFF => {
                        from.seek_relative(-1)?;
                        at += 1;
                    }
                    _ => {
                        from.seek_relative(-2)?;
                        break;
                    }
                }
            }
        }
    }

    fn png(&mut self, from: &mut (impl Read + Seek)) -> Result<()> {
        let mut at = 8;
        loop {
            from.seek(SeekFrom::Start(at))?;
            let size = u32::from_be_bytes(take(from)?) as u64;
            let kind: [u8; 4] = take(from)?;
            if at + size + 12 > self.len {
                return Err(ErrorKind::InvalidData.into());
            }
            if matches!(&kind, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") && size <= MOST {
                // Everybody has to skip a part with a name that nobody knows.
                let mut blank = b"zeRo".to_vec();
                blank.resize(4 + size as usize, 0);
                blank.extend(check(&blank).to_be_bytes());
                self.put(at + 4, blank);
            }
            at += size + 12;
            if &kind == b"IEND" {
                self.len = at;
                return Ok(());
            }
        }
    }

    fn webp(&mut self, from: &mut (impl Read + Seek)) -> Result<()> {
        const TELLS: u8 = 0x08 | 0x04;
        from.seek(SeekFrom::Start(4))?;
        let end = u32::from_le_bytes(take(from)?) as u64 + 8;
        if end > self.len {
            return Err(ErrorKind::InvalidData.into());
        }
        let mut at = 12;
        while at + 8 <= end {
            from.seek(SeekFrom::Start(at))?;
            let kind: [u8; 4] = take(from)?;
            let size = u32::from_le_bytes(take(from)?) as u64;
            if matches!(&kind, b"EXIF" | b"XMP ") && size <= MOST {
                self.put(at, b"ZERO".to_vec());
                self.put(at + 8, vec![0; size.min(end - at - 8) as usize]);
            } else if &kind == b"VP8X" {
                let [flags] = take(from)?;
                self.put(at + 8, vec![flags & !TELLS]);
            }
            at += 8 + size + size % 2;
        }
        self.len = end;
        Ok(())
    }

    /// Films are boxes in boxes. Those that tell something become empty room.
    fn film(&mut self, from: &mut (impl Read + Seek), start: u64, end: u64) -> Result<()> {
        let mut at = start;
        while at + 8 <= end {
            from.seek(SeekFrom::Start(at))?;
            let short = u32::from_be_bytes(take(from)?) as u64;
            let kind: [u8; 4] = take(from)?;
            let (head, size) = match short {
                0 => (8, end - at),
                1 => (16, u64::from_be_bytes(take(from)?)),
                _ => (8, short),
            };
            if size < head || size > end - at {
                return Err(ErrorKind::InvalidData.into());
            }
            let inside = at + head;
            match &kind {
                b"udta" | b"meta" | b"uuid" if size <= MOST => {
                    self.put(at + 4, b"free".to_vec());
                    self.put(inside, vec![0; (size - head) as usize]);
                }
                b"moov" | b"trak" | b"mdia" => self.film(from, inside, at + size)?,
                // When it was made and changed.
                b"mvhd" | b"tkhd" | b"mdhd" => {
                    let [version] = take(from)?;
                    self.put(inside + 4, vec![0; (if version == 1 { 16 } else { 8 }).min((size - head).saturating_sub(4)) as usize]);
                }
                _ => {}
            }
            at += size;
        }
        Ok(())
    }
}

fn take<const N: usize>(from: &mut impl Read) -> Result<[u8; N]> {
    let mut bytes = [0; N];
    from.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Nothing but which side of the picture is up, in the same room as `data`.
fn upright(data: &[u8]) -> Vec<u8> {
    let mut blank = vec![0; data.len()];
    if let Some(turn) = data.strip_prefix(b"Exif\0\0").and_then(turn_of).filter(|turn| (2..=8).contains(turn)) {
        let words = [b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".as_slice(), &[turn as u8]].concat();
        if words.len() + 6 <= blank.len() {
            blank[..words.len()].copy_from_slice(&words);
        }
    }
    blank
}

fn turn_of(notes: &[u8]) -> Option<u16> {
    let is_big = notes.starts_with(b"MM");
    let short = |at: usize| notes.get(at..at + 2).map(|b| if is_big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
    let long = |at: usize| Some(if is_big { (short(at)? as usize) << 16 | short(at + 2)? as usize } else { (short(at + 2)? as usize) << 16 | short(at)? as usize });
    let list = long(4)?;
    (0..short(list)? as usize).map(|i| list + 2 + i * 12).find(|at| short(*at) == Some(0x112)).and_then(|at| short(at + 8))
}

/// The number that PNG wants behind every part.
fn check(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |sum, byte| (0..8).fold(sum ^ *byte as u32, |sum, _| (sum >> 1) ^ (0xEDB8_8320 & (sum & 1).wrapping_neg())))
}

/// An address without what only serves to follow people around.
pub fn plain_address(address: &str) -> String {
    let (page, mark) = address.split_at(address.find('#').unwrap_or(address.len()));
    let Some((path, asks)) = page.split_once('?') else { return address.into() };
    let host = path.split("://").nth(1).unwrap_or_default().split(['/', ':']).next().unwrap_or_default().to_lowercase();
    let at = |homes: &[&str]| homes.iter().any(|home| host == *home || host.strip_suffix(home).is_some_and(|rest| rest.ends_with('.')));
    let follows = |ask: &str| {
        let name = ask.split('=').next().unwrap_or_default().to_lowercase();
        const EVERYWHERE: [&str; 22] = [
            "fbclid", "gclid", "gclsrc", "dclid", "gbraid", "wbraid", "msclkid", "yclid", "twclid", "ttclid", "igshid", "igsh", "mc_cid", "mc_eid", "_hsenc", "_hsmi", "mkt_tok", "vero_id",
            "oly_enc_id", "oly_anon_id", "ref_src", "ref_url",
        ];
        EVERYWHERE.contains(&name.as_str())
            || name.starts_with("utm_")
            || (at(&["youtube.com", "youtu.be", "spotify.com"]) && matches!(name.as_str(), "si" | "feature" | "pp"))
            || (at(&["x.com", "twitter.com"]) && matches!(name.as_str(), "s" | "t"))
            || (at(&["reddit.com"]) && matches!(name.as_str(), "share_id" | "rdt"))
            || (at(&["tiktok.com"]) && matches!(name.as_str(), "_r" | "_t" | "sender_device" | "is_from_webapp" | "web_id"))
            || (host.contains("amazon.") && (name.starts_with("pd_rd_") || name.starts_with("pf_rd_") || matches!(name.as_str(), "ref" | "ref_" | "sprefix" | "crid" | "qid" | "sr")))
    };
    let kept: Vec<&str> = asks.split('&').filter(|ask| !follows(ask)).collect();
    if kept.is_empty() { format!("{path}{mark}") } else { format!("{path}?{}{mark}", kept.join("&")) }
}

/// The same for every address in a message. What is marked as code stays as it was written.
pub fn plain_words(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for (i, piece) in text.split('`').enumerate() {
        if i > 0 {
            plain.push('`');
        }
        if i % 2 == 1 {
            plain.push_str(piece);
            continue;
        }
        let mut rest = piece;
        while let Some(at) = ["https://", "http://"].iter().filter_map(|start| rest.find(start)).min() {
            let end = rest[at..].find(|c: char| c.is_whitespace() || "<>|".contains(c)).map_or(rest.len(), |end| at + end);
            let address = rest[at..end].trim_end_matches([')', ']', '.', ',', '!', '?', ';', ':', '\'', '"', '*', '_']);
            plain.push_str(&rest[..at]);
            plain.push_str(&plain_address(address));
            rest = &rest[at + address.len()..];
        }
        plain.push_str(rest);
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// The file as others get it.
    fn sent(name: &str, bytes: &[u8]) -> Vec<u8> {
        let path = std::env::temp_dir().join(format!("kcord {name} {}", std::process::id()));
        File::create(&path).unwrap().write_all(bytes).unwrap();
        let mut file = File::open(&path).unwrap();
        let veil = Veil::of(&mut file).unwrap();
        let mut whole = Vec::new();
        file.take(veil.len).read_to_end(&mut whole).unwrap();
        // In small pieces, so that some of them end in the middle of a patch.
        whole.chunks_mut(7).enumerate().for_each(|(i, part)| veil.cover(i as u64 * 7, part));
        std::fs::remove_file(path).unwrap();
        whole
    }

    fn has(bytes: &[u8], what: &str) -> bool {
        bytes.windows(what.len()).any(|part| part == what.as_bytes())
    }

    #[test]
    fn photos_keep_only_which_side_is_up() {
        let notes = [b"Exif\0\0II*\0\x08\0\0\0\x02\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\x0F\x01\x02\0\x05\0\0\0\0\0\0\0\0\0\0\0".as_slice(), b"SECRET PLACE"].concat();
        let part = |kind: u8, data: &[u8]| [&[0xFF, kind], &(data.len() as u16 + 2).to_be_bytes()[..], data].concat();
        let photo = [&[0xFF, 0xD8][..], &part(0xE1, &notes), &part(0xFE, b"SECRET NAME"), &part(0xDB, &[1; 65]), &part(0xDA, &[1, 2]), &[9, 0xFF, 0, 0xFF, 0xD1, 7, 0xFF, 0xD9]].concat();
        let seen = sent("photo", &[&photo[..], b"SECRET FILM"].concat());
        assert_eq!(seen.len(), photo.len(), "what is behind the picture stays here");
        assert!(!has(&seen, "SECRET"));
        assert_eq!(turn_of(&seen[12..]), Some(6));
        assert_eq!(seen[seen.len() - 12..], photo[photo.len() - 12..], "the picture itself is the same");
        assert_eq!(sent("broken", &photo[..60]), photo[..60], "nothing is made worse than it was");
    }

    #[test]
    fn png_and_webp_lose_their_notes() {
        let part = |kind: &[u8], data: &[u8]| {
            let words = [kind, data].concat();
            [&(data.len() as u32).to_be_bytes()[..], &words, &check(&words).to_be_bytes()].concat()
        };
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &part(b"IHDR", &[1; 13]), &part(b"tEXt", b"SECRET"), &part(b"IDAT", b"points"), &part(b"IEND", b"")].concat();
        let seen = sent("png", &[&png[..], b"SECRET REST"].concat());
        assert!(!has(&seen, "SECRET") && has(&seen, "points") && seen.len() == png.len());
        assert_eq!(seen[33..51], part(b"zeRo", &[0; 6])[..], "its sum is right again");
        assert_eq!(check(b"IEND"), 0xAE42_6082);

        let part = |kind: &[u8], data: &[u8]| [kind, &(data.len() as u32).to_le_bytes(), data].concat();
        let inner = [b"WEBP".as_slice(), &part(b"VP8X", &[0x1C, 0, 0, 0, 0, 0, 0, 0, 0, 0]), &part(b"VP8 ", b"points"), &part(b"EXIF", b"SECRET")].concat();
        let seen = sent("webp", &part(b"RIFF", &inner));
        assert!(!has(&seen, "SECRET") && has(&seen, "points"));
        assert_eq!(seen[20], 0x10);
    }

    #[test]
    fn films_forget_where_they_were_made() {
        let part = |kind: &[u8], data: &[u8]| [&(data.len() as u32 + 8).to_be_bytes()[..], kind, data].concat();
        let moov = [part(b"mvhd", &[0, 0, 0, 0, 7, 7, 7, 7, 8, 8, 8, 8, 5]), part(b"trak", &part(b"udta", b"SECRET")), part(b"udta", b"SECRET PLACE")].concat();
        let film = [part(b"ftyp", b"isom1234"), part(b"moov", &moov), part(b"mdat", b"points")].concat();
        let seen = sent("film", &film);
        assert!(!has(&seen, "SECRET") && !has(&seen, "udta") && has(&seen, "points") && seen.len() == film.len());
        assert_eq!(seen[36..45], [0, 0, 0, 0, 0, 0, 0, 0, 5], "times are gone, the rest stays");
        assert_eq!(sent("text", b"just some words"), b"just some words");
    }

    #[test]
    fn addresses_lose_what_follows_people() {
        assert_eq!(plain_address("https://youtu.be/abc?si=me&t=10"), "https://youtu.be/abc?t=10");
        assert_eq!(plain_address("https://x.com/a/status/1?s=20&t=me#top"), "https://x.com/a/status/1#top");
        assert_eq!(plain_address("https://example.com/?s=words&utm_source=a&t=1"), "https://example.com/?s=words&t=1");
        assert_eq!(plain_address("https://notx.com/?s=1"), "https://notx.com/?s=1");
        let text = "see (https://youtu.be/abc?si=me), `https://youtu.be/abc?si=me` and <https://a.b/?fbclid=x>. Fine?";
        assert_eq!(plain_words(text), "see (https://youtu.be/abc), `https://youtu.be/abc?si=me` and <https://a.b/>. Fine?");
    }
}
