//! Asks `kscan` about files. It is there only while there is something to ask.

use crate::cage::Caged;
use std::io::{BufRead, BufReader, Error, Read, Result, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::System::Threading::PROCESS_CREATION_FLAGS;

/// Starting it costs half a second, keeping it a hundred megabytes.
const REST_AFTER: Duration = Duration::from_secs(40);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Fine,
    Odd,
    Bad,
    /// Could not be read.
    Closed,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Answer {
    pub verdict: Verdict,
    pub points: u32,
    pub signer: String,
    pub reasons: Vec<(u32, String)>,
    pub facts: Vec<(String, String)>,
}

struct Running {
    child: Caged,
    from: BufReader<std::fs::File>,
    last: Instant,
}

pub struct Scanner {
    program: PathBuf,
    rules: PathBuf,
    priority: PROCESS_CREATION_FLAGS,
    running: Mutex<Option<Running>>,
}

impl Scanner {
    pub fn new(program: PathBuf, rules: PathBuf, priority: PROCESS_CREATION_FLAGS) -> Self {
        Self { program, rules, priority, running: Mutex::new(None) }
    }

    /// Where the other program and its rules are, for one more of the same.
    pub fn parts(&self) -> (PathBuf, PathBuf) {
        (self.program.clone(), self.rules.clone())
    }

    pub fn file(&self, path: &Path) -> Answer {
        self.judge(&format!("file\t{}", path.display()), None)
    }

    pub fn look(&self, path: &Path) -> Answer {
        self.judge(&format!("look\t{}", path.display()), None)
    }

    pub fn text(&self, title: &str, content: &[u8]) -> Answer {
        self.judge(&format!("text\t{}\t{}", title.replace(['\t', '\r', '\n'], " "), content.len()), Some(content))
    }

    /// None if nobody signed it, and an error if that could not be found out.
    pub fn signature(&self, path: &Path) -> Result<Option<String>> {
        Ok(self.ask(&format!("who\t{}", path.display()), None)?.into_iter().next())
    }

    pub fn signer(&self, path: &Path) -> Option<String> {
        self.signature(path).ok().flatten()
    }

    fn judge(&self, line: &str, content: Option<&[u8]>) -> Answer {
        self.ask(line, content).ok().and_then(|lines| read(&lines)).unwrap_or(Answer { verdict: Verdict::Closed, points: 0, signer: String::new(), reasons: Vec::new(), facts: Vec::new() })
    }

    /// A file that makes the other program fall over is asked about once more, in case it was not the file.
    fn ask(&self, line: &str, content: Option<&[u8]>) -> Result<Vec<String>> {
        let mut running = self.running.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for _ in 0..2 {
            if running.is_none() {
                *running = Some(self.start()?);
            }
            match running.as_mut().map(|running| running.ask(line, content)) {
                Some(Ok(answer)) => return Ok(answer),
                _ => _ = running.take().map(|running| running.child.end()),
            }
        }
        Err(Error::other("no answer"))
    }

    fn start(&self) -> Result<Running> {
        let mut child = Caged::start(&self.program, &["--serve", &self.rules.to_string_lossy()], self.priority)?;
        let from = BufReader::new(child.from.try_clone()?);
        child.to.flush()?;
        Ok(Running { child, from, last: Instant::now() })
    }

    /// Makes one collection of rules from several files.
    pub fn pack(&self, sources: &[PathBuf]) -> Result<Vec<u8>> {
        let sources: Vec<_> = sources.iter().map(|source| source.to_string_lossy()).collect();
        let words: Vec<&str> = std::iter::once("--pack").chain(sources.iter().map(|source| source.as_ref())).collect();
        let mut child = Caged::start(&self.program, &words, self.priority)?;
        let mut rules = Vec::new();
        child.from.read_to_end(&mut rules)?;
        if rules.is_empty() { Err(Error::other("There are no usable rules in it.")) } else { Ok(rules) }
    }

    /// Ends the other program if nobody needed it for a while.
    pub fn rest(&self) {
        if let Ok(mut running) = self.running.try_lock() {
            running.take_if(|running| running.last.elapsed() > REST_AFTER);
        }
    }

    /// After new rules arrived.
    pub fn forget(&self) {
        self.running.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    }
}

impl Running {
    fn ask(&mut self, line: &str, content: Option<&[u8]>) -> Result<Vec<String>> {
        self.child.to.write_all(format!("{line}\n").as_bytes())?;
        if let Some(content) = content {
            self.child.to.write_all(content)?;
        }
        let mut answer = Vec::new();
        loop {
            let mut line = String::new();
            if self.from.read_line(&mut line)? == 0 {
                return Err(Error::other("it ended"));
            }
            self.last = Instant::now();
            match line.trim_end_matches(['\r', '\n']) {
                "" => return Ok(answer),
                line => answer.push(line.to_string()),
            }
        }
    }
}

fn read(lines: &[String]) -> Option<Answer> {
    let mut first = lines.first()?.splitn(3, '\t');
    let verdict = match first.next()? {
        "fine" => Verdict::Fine,
        "odd" => Verdict::Odd,
        "bad" => Verdict::Bad,
        _ => Verdict::Closed,
    };
    let (points, signer) = (first.next()?.parse().ok()?, first.next()?.to_string());
    let (facts, reasons): (Vec<_>, Vec<_>) = lines[1..].iter().partition(|line| line.starts_with("=\t"));
    let facts = facts.iter().filter_map(|line| line[2..].split_once('\t')).map(|(title, value)| (title.into(), value.into())).collect();
    let reasons = reasons.iter().filter_map(|line| line.split_once('\t')).filter_map(|(points, text)| Some((points.parse().ok()?, text.into()))).collect();
    Some(Answer { verdict, points, signer, reasons, facts })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read() {
        let lines = ["bad\t85\tSomebody", "85\tTakes accounts", "10\tPacked", "=\tKind\tProgram"].map(String::from);
        let answer = read(&lines).unwrap();
        assert_eq!((answer.verdict, answer.points, answer.signer.as_str()), (Verdict::Bad, 85, "Somebody"));
        assert_eq!((answer.reasons.len(), answer.facts[0].1.as_str()), (2, "Program"));
        assert!(read(&[]).is_none());
    }

    #[test]
    #[ignore = "needs a built kscan beside the tests"]
    fn the_caged_one_answers() {
        let program = std::env::current_exe().unwrap().parent().unwrap().with_file_name("kscan.exe");
        let scanner = Scanner::new(program, "nothing".into(), Default::default());
        let start = Instant::now();
        let answer = scanner.file(Path::new(r"C:\Windows\System32\hostname.exe"));
        println!("{answer:?} {:?}", start.elapsed());
        assert_eq!(answer.verdict, Verdict::Fine);
        assert!(answer.signer.contains("Microsoft"));
        let answer = scanner.text("a.ps1", b"[Ref].Assembly.GetType('System.Management.Automation.AmsiUtils').GetField('amsiInitFailed')");
        assert_eq!(answer.verdict, Verdict::Bad, "{answer:?}");
    }
}
