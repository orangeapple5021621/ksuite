//! Reads with the program Tesseract, where somebody has installed it.

use crate::grab::Shot;
use crate::read::{joined, resized, Word};
use kit::Rect;
use std::io::Write;
use std::process::{Command, Stdio};
use windows::core::Result;

const READER: &str = "tesseract";
/// How sure it has to be, out of 100.
const SURE: f32 = 30.0;

pub fn nothing() -> &'static str {
    if languages().is_empty() { "Reading text needs the program Tesseract" } else { "No text found there" }
}

/// All lines with their words, from the top to the bottom.
pub fn words(shot: &Shot) -> Result<Vec<Vec<Word>>> {
    const LARGEST: f32 = 5000.0;
    let languages = languages();
    if languages.is_empty() {
        return Err("there is no reader".into());
    }
    let by = (LARGEST / shot.w.max(shot.h).max(1) as f32).min(2.0);
    let bytes = crate::save::encoded(&resized(shot, by), false)?;
    let mut reader = Command::new(READER).args(["stdin", "stdout", "-l", &languages.join("+"), "tsv"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut line = reader.stdin.take().ok_or("the reader does not listen")?;
    let writes = std::thread::spawn(move || line.write_all(&bytes));
    let told = reader.wait_with_output()?;
    let _ = writes.join();
    Ok(understood(&String::from_utf8_lossy(&told.stdout), by).into_iter().map(joined).collect())
}

/// Those that it has learned and that the user speaks, English always among them.
fn languages() -> Vec<String> {
    let told = Command::new(READER).arg("--list-langs").stderr(Stdio::null()).output().map(|told| String::from_utf8_lossy(&told.stdout).into_owned()).unwrap_or_default();
    let known: Vec<&str> = told.lines().skip(1).map(str::trim).collect();
    let spoken = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|name| std::env::var(name).ok()).find(|value| !value.is_empty()).unwrap_or_default();
    let own = SPOKEN.iter().find(|(short, _)| spoken.starts_with(short)).map(|(_, long)| *long);
    [own, Some("eng")].into_iter().flatten().filter(|one| known.contains(one)).map(String::from).collect()
}

/// It names languages with three letters.
const SPOKEN: [(&str, &str); 24] = [
    ("ar", "ara"), ("cs", "ces"), ("da", "dan"), ("de", "deu"), ("el", "ell"), ("es", "spa"), ("fi", "fin"), ("fr", "fra"), ("he", "heb"), ("hi", "hin"), ("hu", "hun"), ("it", "ita"),
    ("ja", "jpn"), ("ko", "kor"), ("nb", "nor"), ("nl", "nld"), ("pl", "pol"), ("pt", "por"), ("ro", "ron"), ("ru", "rus"), ("sv", "swe"), ("tr", "tur"), ("uk", "ukr"), ("zh", "chi_sim"),
];

/// A table with a line for each word: where it belongs, where it is, how sure the reader is, and the word.
fn understood(table: &str, by: f32) -> Vec<Vec<Word>> {
    const WORD: &str = "5";
    let mut lines: Vec<Vec<Word>> = Vec::new();
    let mut last = Vec::new();
    for row in table.lines() {
        let parts: Vec<&str> = row.splitn(12, '\t').collect();
        let [level, _, block, paragraph, line, _, x, y, w, h, sure, text] = parts[..] else { continue };
        let places: Vec<f32> = [x, y, w, h, sure].iter().filter_map(|number| number.parse().ok()).collect();
        let [x, y, w, h, sure] = places[..] else { continue };
        if level != WORD || sure < SURE || text.trim().is_empty() {
            continue;
        }
        let here = vec![block, paragraph, line];
        if here != last {
            (last, _) = (here, lines.push(Vec::new()));
        }
        lines.last_mut().into_iter().for_each(|line| line.push(Word { text: text.trim().into(), place: Rect::new(x / by, y / by, w / by, h / by) }));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_of_the_reader_is_understood() {
        let table = "level\tpage_num\tblock_num\tpar_num\tline_num\tword_num\tleft\ttop\twidth\theight\tconf\ttext\n4\t1\t1\t1\t1\t0\t20\t10\t200\t30\t-1\t\n5\t1\t1\t1\t1\t1\t20\t10\t80\t30\t96.5\tTwo\n5\t1\t1\t1\t1\t2\t140\t10\t80\t30\t91\twords\n5\t1\t1\t1\t2\t1\t20\t60\t80\t30\t12\t~~\n5\t1\t2\t1\t1\t1\t20\t90\t80\t30\t88\tbelow\n";
        let lines = understood(table, 2.0);
        assert_eq!(lines.iter().map(|line| line.iter().map(|word| word.text.as_str()).collect::<Vec<_>>()).collect::<Vec<_>>(), [vec!["Two", "words"], vec!["below"]]);
        assert_eq!(lines[0][1].place, Rect::new(70.0, 5.0, 40.0, 15.0));
    }
}
