//! What is said in a film, from a file that lies beside it.

use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::Win32::Globalization::{MultiByteToWideChar, CP_ACP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};

#[derive(Clone, PartialEq, Debug)]
pub struct Line {
    pub from: Duration,
    pub to: Duration,
    pub text: String,
}

/// Files with words that belong to this film, such as `film.srt` or `film.en.vtt`.
pub fn beside(film: &Path) -> Vec<PathBuf> {
    let name = |path: &Path| path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let film_name = name(film);
    let belongs = |path: &Path| {
        let is_words = path.extension().is_some_and(|kind| ["srt", "vtt"].iter().any(|known| kind.eq_ignore_ascii_case(known)));
        is_words && name(path).strip_prefix(&film_name).is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', '_', '-', ' ']))
    };
    let mut found: Vec<PathBuf> = std::fs::read_dir(film.parent().unwrap_or(film)).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| belongs(path)).collect();
    found.sort_by_key(|path| (name(path).len(), name(path)));
    found
}

pub fn read(path: &Path) -> Vec<Line> {
    parse(&decode(&std::fs::read(path).unwrap_or_default()))
}

/// Text in whatever way it was written down.
pub fn decode(bytes: &[u8]) -> String {
    let wide = |bytes: &[u8], unit: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes.chunks_exact(2).map(|pair| unit([pair[0], pair[1]])).collect::<Vec<_>>());
    match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => std::str::from_utf8(bytes).map_or_else(|_| of_this_country(bytes), String::from),
    }
}

fn of_this_country(bytes: &[u8]) -> String {
    let usual = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let mut units = vec![0; unsafe { MultiByteToWideChar(CP_ACP, usual, bytes, None) }.max(0) as usize];
    unsafe { MultiByteToWideChar(CP_ACP, usual, bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units)
}

fn parse(text: &str) -> Vec<Line> {
    let text = text.replace('\r', "");
    let mut lines: Vec<Line> = text.split("\n\n").filter_map(|part| {
        let mut rows = part.lines().skip_while(|row| !row.contains("-->"));
        let (from, to) = rows.next()?.split_once("-->")?;
        let text = rows.map(plain).filter(|row| !row.is_empty()).collect::<Vec<_>>().join("\n");
        Some(Line { from: time(from)?, to: time(to)?, text }).filter(|line| line.to > line.from && !line.text.is_empty())
    }).collect();
    lines.sort_by_key(|line| line.from);
    lines
}

/// `00:01:02,345`, `01:02.345` and what may stand behind it.
fn time(text: &str) -> Option<Duration> {
    let word = text.split_whitespace().next()?;
    let (whole, part) = word.split_once([',', '.']).unwrap_or((word, "0"));
    let seconds = whole.split(':').try_fold(0u64, |sum, number| Some(sum.checked_mul(60)? + number.parse::<u64>().ok()?))?;
    let part: u64 = format!("{part:0<3}").get(..3)?.parse().ok()?;
    Some(Duration::from_millis(seconds.checked_mul(1000)? + part))
}

/// Without what says how it should look.
fn plain(row: &str) -> String {
    let mut text = String::with_capacity(row.len());
    let mut rest = row;
    while let Some(at) = rest.find(['<', '{']) {
        let (end, begins): (char, fn(char) -> bool) = match rest.as_bytes()[at] {
            b'<' => ('>', |letter| letter.is_ascii_alphanumeric() || letter == '/'),
            _ => ('}', |letter| letter == '\\'),
        };
        let is_mark = rest[at + 1..].starts_with(begins);
        match rest[at..].find(end).filter(|_| is_mark) {
            Some(long) => {
                text.push_str(&rest[..at]);
                rest = &rest[at + long + 1..];
            }
            None => {
                text.push_str(&rest[..at + 1]);
                rest = &rest[at + 1..];
            }
        }
    }
    text.push_str(rest);
    text.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ").trim().to_string()
}

/// What is said at a moment, and how long that stays so.
pub fn said(lines: &[Line], at: Duration) -> (String, Option<Duration>) {
    let now: Vec<&Line> = lines.iter().take_while(|line| line.from <= at).filter(|line| line.to > at).collect();
    let next = lines.iter().map(|line| line.from).find(|from| *from > at);
    let change = now.iter().map(|line| line.to).chain(next).min();
    (now.iter().map(|line| &*line.text).collect::<Vec<_>>().join("\n"), change.map(|change| change - at))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "WEBVTT\r\n\r\n1\r\n00:00:01,000 --> 00:00:04,000\r\nOne\r\n<i>and</i> {\\an8}more\r\n\r\n00:05.5 --> 00:07.25 align:start\r\n5 < 6 &amp; {so}\r\n\r\nNOTE nothing\r\n\r\n3\r\n00:00:06,000 --> 00:00:08,000\r\nThree\r\n";

    #[test]
    fn words_are_read_and_found() {
        let lines = parse(TEXT);
        let ms = Duration::from_millis;
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], Line { from: ms(1000), to: ms(4000), text: "One\nand more".into() });
        assert_eq!((lines[1].from, lines[1].to, &*lines[1].text), (ms(5500), ms(7250), "5 < 6 & {so}"));
        assert_eq!(said(&lines, ms(0)), (String::new(), Some(ms(1000))));
        assert_eq!(said(&lines, ms(3999)), ("One\nand more".into(), Some(ms(1))));
        assert_eq!(said(&lines, ms(4000)), (String::new(), Some(ms(1500))));
        assert_eq!(said(&lines, ms(6500)), ("5 < 6 & {so}\nThree".into(), Some(ms(750))));
        assert_eq!(said(&lines, ms(9000)), (String::new(), None));
    }

    #[test]
    fn text_is_decoded() {
        assert_eq!(decode("ä".as_bytes()), "ä");
        assert_eq!((decode(&[0xFF, 0xFE, 0xE4, 0]), decode(&[0xFE, 0xFF, 0, 0xE4]), decode(b"\xEF\xBB\xBFa")), ("ä".into(), "ä".into(), "a".into()));
        assert!(decode(b"a\xE4b").starts_with('a'));
    }

    #[test]
    fn only_its_own_words_belong_to_a_film() {
        let folder = std::env::temp_dir().join(format!("kplay words {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["Film.srt", "film.en.vtt", "film2.srt", "film.txt"] {
            std::fs::write(folder.join(name), "").unwrap();
        }
        let names: Vec<String> = beside(&folder.join("Film.mp4")).iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect();
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(names, ["Film.srt", "film.en.vtt"]);
    }
}
