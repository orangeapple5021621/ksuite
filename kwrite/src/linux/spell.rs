//! What a word may have been meant to be, by the spelling program that is installed, if there is one.

use std::io::Write;
use std::process::{Command, Stdio};

const MOST: usize = 5;
const USUAL: &str = "en_US";

/// Nothing if the word is right, or its language has no dictionary here.
pub fn meant(word: &str) -> Vec<String> {
    let own = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|name| std::env::var(name).ok()).find(|name| !name.is_empty()).unwrap_or_default();
    let own = own.split(['.', '@']).next().filter(|name| name.contains('_')).unwrap_or(USUAL).to_string();
    let words = |program, language: &str| ask(program, language, word);
    words("hunspell", &own).or_else(|| words("aspell", &own)).or_else(|| words("hunspell", USUAL)).or_else(|| words("aspell", USUAL)).unwrap_or_default()
}

/// None if this program is not there, or does not know the language.
fn ask(program: &str, language: &str, word: &str) -> Option<Vec<String>> {
    let mut job = Command::new(program);
    if program == "aspell" {
        job.args(["-a", "--encoding=utf-8", "-l", language]);
    } else {
        job.args(["-a", "-i", "utf-8", "-d", language]);
    }
    let mut job = job.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let written = job.stdin.take()?.write_all(format!("^{word}\n").as_bytes());
    let said = job.wait_with_output().ok()?;
    written.ok()?;
    understood(&String::from_utf8_lossy(&said.stdout))
}

/// The first line says who speaks. Then there is one for each word, and only that with an ampersand has others to offer.
fn understood(said: &str) -> Option<Vec<String>> {
    let (_, answer) = said.split_once('\n').filter(|(name, _)| name.starts_with('@'))?;
    let others = answer.lines().find(|line| line.starts_with('&')).and_then(|line| line.split_once(": "));
    Some(others.map(|(_, words)| words.split(", ").take(MOST).map(Into::into).collect()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_words_have_a_right_one() {
        let name = "@(#) International Ispell Version 3.2.06 (but really Hunspell 1.7.2)\n";
        assert_eq!(understood(&format!("{name}& lettre 3 1: letter, let tre, letters\n\n")), Some(vec!["letter".into(), "let tre".into(), "letters".into()]));
        assert_eq!(understood(&format!("{name}*\n\n")), Some(Vec::new()));
        assert_eq!(understood(&format!("{name}# xqzt 1\n\n")), Some(Vec::new()));
        assert_eq!(understood(""), None);
        println!("{:?}", meant("lettre"));
    }
}
