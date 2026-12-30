//! Reads what is written in a picture, with the reader that comes with Windows, and square codes.

use crate::grab::Shot;
use kit::Rect;
use windows::core::Result;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

/// A word and where it stands, in the pixels of the picture.
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub place: Rect,
}

/// All lines with their words, from the top to the bottom.
pub fn words(shot: &Shot) -> Result<Vec<Vec<Word>>> {
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
    // Letters of the usual size are read far better when they are larger.
    let most = OcrEngine::MaxImageDimension()?.min(5000) as f32 / shot.w.max(shot.h) as f32;
    Ok(read_at(&engine, shot, most.min(2.0))?.into_iter().map(joined).collect())
}

/// Puts words together that the reader has cut apart although there is hardly a gap.
fn joined(words: Vec<Word>) -> Vec<Word> {
    let mut all: Vec<Word> = Vec::with_capacity(words.len());
    for word in words {
        match all.last_mut() {
            Some(last) if (word.place.x - last.place.right()).abs() < last.place.h.max(word.place.h) * 0.17 => {
                last.text += &word.text;
                last.place = around(last.place, word.place);
            }
            _ => all.push(word),
        }
    }
    all
}

pub fn around(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.min(b.x), a.y.min(b.y));
    Rect::new(x, y, a.right().max(b.right()) - x, a.bottom().max(b.bottom()) - y)
}

fn read_at(engine: &OcrEngine, shot: &Shot, by: f32) -> Result<Vec<Vec<Word>>> {
    let (w, h) = ((shot.w as f32 * by) as i32, (shot.h as f32 * by) as i32);
    let mut bytes = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        bytes.extend((0..w).flat_map(|x| blend(shot, (x as f32 + 0.5) / by - 0.5, (y as f32 + 0.5) / by - 0.5).to_le_bytes()));
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let picture = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w, h)?;
    let found = engine.RecognizeAsync(&picture)?.join()?;
    let mut lines = Vec::new();
    for line in found.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let at = word.BoundingRect()?;
            words.push(Word { text: word.Text()?.to_string_lossy(), place: Rect::new(at.X / by, at.Y / by, at.Width / by, at.Height / by) });
        }
        lines.push(words);
    }
    Ok(lines)
}

/// The colour at a place between pixels.
fn blend(shot: &Shot, x: f32, y: f32) -> u32 {
    let (left, top) = (x.floor(), y.floor());
    let (right, down) = (((x - left) * 256.0) as u32, ((y - top) * 256.0) as u32);
    let at = |x: f32, y: f32| crate::save::on_white(shot.at((x as i32).clamp(0, shot.w - 1), (y as i32).clamp(0, shot.h - 1)));
    let mix = |a: u32, b: u32, by: u32| {
        let part = |mask: u32| ((a & mask) * (256 - by) + (b & mask) * by >> 8) & mask;
        part(0xFF_00FF) | part(0x00_FF00)
    };
    mix(mix(at(left, top), at(left + 1.0, top), right), mix(at(left, top + 1.0), at(left + 1.0, top + 1.0), right), down) | 0xFF00_0000
}

/// What the picture says, codes first, and how many lines could not be read. This takes a moment.
pub fn all(shot: &Shot) -> (String, usize) {
    let mut texts = codes(shot);
    let lines = words(shot).unwrap_or_default();
    texts.push(written(&lines));
    texts.retain(|text| !text.is_empty());
    (texts.join("\r\n"), crate::unread::lines(shot, &lines).len())
}

/// How that went, in a few words.
pub fn outcome(text: &str, missed: usize) -> String {
    let letters = text.chars().filter(|c| !c.is_whitespace()).count();
    if letters == 0 { "No text found".into() } else { format!("{letters} letters copied{}", missing(missed)) }
}

pub fn missing(lines: usize) -> String {
    match lines {
        0 => String::new(),
        1 => ", 1 line not readable".into(),
        many => format!(", {many} lines not readable"),
    }
}

pub fn written(lines: &[Vec<Word>]) -> String {
    let line = |words: &Vec<Word>| {
        words.iter().fold(String::new(), |mut line, word| {
            // Chinese and Japanese stand without spaces.
            let is_dense = |c: Option<char>| c.is_some_and(|c| ('\u{3000}'..='\u{9FFF}').contains(&c) || ('\u{FF00}'..='\u{FFEF}').contains(&c));
            if !line.is_empty() && !(is_dense(line.chars().last()) && is_dense(word.text.chars().next())) {
                line.push(' ');
            }
            line + &word.text
        })
    };
    lines.iter().map(line).collect::<Vec<_>>().join("\r\n")
}

/// What the square codes in the picture say.
pub fn codes(shot: &Shot) -> Vec<String> {
    let light = |x: usize, y: usize| {
        let p = crate::save::on_white(shot.px[y * shot.w as usize + x]);
        ((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29 >> 8) as u8
    };
    let mut picture = rqrr::PreparedImage::prepare_from_greyscale(shot.w as usize, shot.h as usize, light);
    picture.detect_grids().iter().filter_map(|code| Some(code.decode().ok()?.1)).filter(|text| !text.trim().is_empty()).collect()
}

/// Which words one would rather not show: addresses, long numbers, what looks like a key, and passwords. Rather one
/// too many than one too few.
pub fn private(lines: &[Vec<Word>]) -> Vec<Rect> {
    lines.iter().flat_map(|words| {
        let texts: Vec<&str> = words.iter().map(|word| word.text.as_str()).collect();
        words.iter().zip(is_private(&texts)).filter(|(_, private)| *private).map(|(word, _)| word.place).collect::<Vec<_>>()
    }).collect()
}

fn is_private(words: &[&str]) -> Vec<bool> {
    let bare: Vec<&str> = words.iter().map(|word| word.trim_matches(|c: char| ".,;:!?()[]\"'\u{201C}\u{201D}\u{2018}\u{2019}".contains(c))).collect();
    let mut all: Vec<bool> = bare.iter().map(|word| is_secret(word)).collect();
    // Long numbers are written in groups.
    let mut start = 0;
    while start < bare.len() {
        let length = bare[start..].iter().take_while(|word| is_group(word)).count();
        let digits: usize = bare[start..start + length].iter().map(|word| word.chars().filter(|c| is_digit(*c)).count()).sum();
        if digits >= 7 {
            all[start..start + length].fill(true);
        }
        start += length.max(1);
    }
    for at in 1..bare.len() {
        // The reader sometimes sees a gap before the sign.
        all[at - 1] |= words[at].starts_with('@') && words[at].contains('.') || words[at] == "@";
        all[at] |= words[at - 1].ends_with([':', '=']) && PASSWORDS.contains(&bare[at - 1].trim_end_matches('=').to_lowercase().as_str()) || words[at - 1] == "@";
    }
    all
}

const PASSWORDS: [&str; 8] = ["password", "passwort", "kennwort", "passcode", "passphrase", "pin", "cvv", "cvc"];

/// Ones and noughts are often read as letters.
fn is_digit(c: char) -> bool {
    c.is_ascii_digit() || "lI|Oo".contains(c)
}

/// A part of a longer number or code: `+44`, `(020)`, `DE89`.
fn is_group(word: &str) -> bool {
    let has_digit = word.chars().any(|c| c.is_ascii_digit());
    let is_number = word.chars().all(|c| is_digit(c) || "+-()./\u{2013}".contains(c));
    is_number && (has_digit || word.len() > 2) || has_digit && word.chars().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase() || c == '-')
}

fn is_secret(word: &str) -> bool {
    let count = |text: &str, is: fn(&char) -> bool| text.chars().filter(is).count();
    let mixed = |text: &str, length: usize, digits: usize| text.len() >= length && count(text, char::is_ascii_alphabetic) > 0 && count(text, char::is_ascii_digit) >= digits;
    let is_address = word.contains('@') && word.len() > 2;
    let four: Vec<&str> = word.split('.').collect();
    let is_place = four.len() == 4 && four.iter().all(|part| part.parse::<u8>().is_ok());
    let pairs: Vec<&str> = word.split([':', '-']).collect();
    let is_card = pairs.len() >= 5 && pairs.iter().all(|part| part.len() <= 4 && part.chars().all(|c| c.is_ascii_hexdigit()));
    let is_key = word.contains('-') && !word.contains(['/', '\\']) && word.split('-').filter(|part| mixed(part, 4, 1)).count() > 1;
    let has_key = word.split(['/', '\\', '?', '&', '=', '#']).any(|part| mixed(part, 16, 3));
    is_address || is_place || is_card || is_key || has_key
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Vec<Word> {
        text.split(' ').enumerate().map(|(i, word)| Word { text: word.into(), place: Rect::new(i as f32, 0.0, 1.0, 1.0) }).collect()
    }

    fn hidden(text: &str) -> Vec<usize> {
        private(&[line(text)]).iter().map(|place| place.x as usize).collect()
    }

    #[test]
    fn private_things_are_found() {
        assert_eq!(hidden("Write to baker@example.com for more"), [2]);
        assert_eq!(hidden("Write to baker @example.com, please"), [2, 3]);
        assert_eq!(hidden("or call 555 0142 7788 today"), [2, 3, 4]);
        assert_eq!(hidden("or (020) 7946 0958."), [1, 2, 3]);
        assert_eq!(hidden("Card 4111 1111 1111 1111, paid on 12 March."), [1, 2, 3, 4]);
        assert_eq!(hidden("Card 4111 llll 1l11 Il11; paid"), [1, 2, 3, 4]);
        assert_eq!(hidden("to DE89 3704 0044 0532 0130 00."), [1, 2, 3, 4, 5, 6]);
        assert_eq!(hidden("Server 192.168.10.25, or 10.0.0.1"), [1, 3]);
        assert_eq!(hidden("card 00:1A:2B:3C:4D:5E is on"), [1]);
        assert_eq!(hidden("key AB12-CD34-EF56."), [1]);
        assert_eq!(hidden("key: sk4f9a8b7c6d5e4f3a2b1c here"), [1]);
        assert_eq!(hidden("see https://example.com/new?code=9f8e7d6c5b4a39281706"), [1]);
        assert_eq!(hidden("Password: hunter2 and PIN: 1234"), [1, 4]);
    }

    #[test]
    fn everyday_words_stay() {
        for text in [
            "Bake it for 40 minutes at 180 degrees",
            "in 2026 there were 365 days",
            "The meeting is at 15:30 in room 204.",
            "C:/Windows/System32/drivers123456/etc",
            "Ill or not, I will be there, O too",
            "a well-known, twenty-first-century COVID-19 test",
            "Windows 11 and version 1.2.3",
            "the password is not here",
        ] {
            assert!(hidden(text).is_empty(), "{text}: {:?}", hidden(text));
        }
    }

    #[test]
    #[ignore = "needs a picture in KSNIP_PICTURE"]
    fn sizes_compared() {
        crate::with_com(|| {
            let shot = crate::save::open(std::path::Path::new(&std::env::var("KSNIP_PICTURE").unwrap())).unwrap();
            let engine = OcrEngine::TryCreateFromUserProfileLanguages().unwrap();
            for by in [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0] {
                let start = std::time::Instant::now();
                let lines = read_at(&engine, &shot, by).unwrap();
                println!("== {by} in {} ms\n{}", start.elapsed().as_millis(), written(&lines));
            }
            let lines = words(&shot).unwrap();
            println!("== joined\n{}\nunread {:?}\nprivate {:?}", written(&lines), crate::unread::lines(&shot, &lines), private(&lines));
        });
    }

    #[test]
    fn lines_are_put_together() {
        assert_eq!(written(&[line("two oranges"), line("one")]), "two oranges\r\none");
        assert_eq!(written(&[line("日 本 語 ok")]), "日本語 ok");
    }

    #[test]
    fn what_is_written_is_read() {
        crate::with_com(|| {
            let mut canvas = kit::Canvas::exact(1280, 720);
            crate::sample::desk(&mut canvas);
            let shot = Shot { w: 1280, h: 720, px: canvas.pixels().to_vec() }.cut(windows::Win32::Foundation::RECT { left: 520, top: 170, right: 900, bottom: 400 });
            let Ok(lines) = words(&shot) else { return println!("Windows has no reader for the languages here") };
            let text = written(&lines);
            assert!(text.contains("200 grams of flour, 3 eggs") && text.contains("baker@example.com"), "{text}");
            assert_eq!(private(&lines).len(), 4, "{text}");
        });
    }
}
