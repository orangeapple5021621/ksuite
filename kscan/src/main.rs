#![cfg_attr(not(test), windows_subsystem = "windows")]
//! Looks into files and says what is wrong with them. The guard starts it when there is something to look at
//! and speaks with it in lines, so that all this only takes memory while it is needed.

mod archive;
mod hidden;
mod inspect;
mod kind;
mod name;
mod program;
mod python;
mod report;
mod rules;
mod trust;

use report::Report;
use rules::Shelf;
use std::io::{stdin, stdout, BufRead, Read, Result, Write};
use std::path::Path;

/// More of what a program hands over before it runs it is not read.
const MOST: usize = 32 << 20;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--serve", rules] => {
            let _ = serve(Path::new(rules));
        }
        // Whoever asks writes them down. This program may not write anywhere.
        ["--pack", ref sources @ ..] => {
            let _ = rules::pack(sources).map(|rules| stdout().write_all(&rules));
        }
        _ => {}
    }
}

/// One line asks, some lines and an empty one answer.
fn serve(rules: &Path) -> Result<()> {
    let (mut asked, mut answer) = (stdin().lock(), stdout().lock());
    let mut shelf = Shelf::open(rules);
    let mut line = String::new();
    while { line.clear(); asked.read_line(&mut line)? > 0 } {
        let words: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        match words[..] {
            ["file", path] => write(&mut answer, inspect::file(Path::new(path), &shelf, false), false)?,
            ["look", path] => write(&mut answer, inspect::file(Path::new(path), &shelf, true), true)?,
            ["text", title, size] => {
                let mut data = vec![0; size.parse().unwrap_or(0).min(MOST)];
                asked.read_exact(&mut data)?;
                let mut report = Report::default();
                inspect::content(title, &data, &shelf, 0, &mut report);
                write(&mut answer, Ok(report), false)?;
            }
            ["who", path] => match trust::of(Path::new(path)) {
                trust::Trust::Signed(who) => writeln!(answer, "{who}")?,
                _ => {}
            },
            ["rules"] => {
                shelf = Shelf::open(rules);
                writeln!(answer, "{}", shelf.has_fetched() as u8)?;
            }
            _ => {}
        }
        writeln!(answer)?;
        answer.flush()?;
    }
    Ok(())
}

/// The verdict, its points and who signed it; then every reason; then what else is known.
fn write(answer: &mut impl Write, report: Result<Report>, is_long: bool) -> Result<()> {
    let clean = |text: &str| text.replace(['\t', '\r', '\n'], " ");
    let report = match report {
        Ok(report) => report,
        Err(error) => return writeln!(answer, "closed\t0\t{}", clean(&error.to_string())),
    };
    let verdict = format!("{:?}", report.verdict()).to_lowercase();
    writeln!(answer, "{verdict}\t{}\t{}", report.points(), clean(report.signer.as_deref().unwrap_or_default()))?;
    let mut reasons = report.reasons.clone();
    reasons.sort_by_key(|reason| std::cmp::Reverse(reason.points));
    for reason in reasons.iter().take(20) {
        writeln!(answer, "{}\t{}", reason.points, clean(&reason.text))?;
    }
    for (title, value) in report.facts.iter().filter(|_| is_long) {
        writeln!(answer, "=\t{title}\t{}", clean(value))?;
    }
    Ok(())
}
