//! What happened, so that the bar can tell and the user can read it later.

use std::collections::VecDeque;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MOST: usize = 400;

#[derive(Clone, PartialEq, Debug)]
pub struct Event {
    pub number: u64,
    /// Seconds since 1970.
    pub time: u64,
    /// `bad`, `odd`, `script`, `change`, `ask`, `scan`, `off` ...
    pub kind: String,
    pub title: String,
    pub detail: String,
    /// The file, or what else it is about.
    pub about: String,
}

pub struct Events {
    file: PathBuf,
    all: Mutex<VecDeque<Event>>,
    news: Condvar,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs())
}

fn clean(text: &str) -> String {
    text.replace(['\t', '\r', '\n'], " ")
}

impl Event {
    pub fn line(&self) -> String {
        [&self.number.to_string(), &self.time.to_string(), &self.kind, &self.title, &self.detail, &self.about].map(|field| clean(field)).join("\t")
    }

    fn read(line: &str) -> Option<Self> {
        let mut fields = line.split('\t');
        let mut next = || fields.next().map(str::to_string);
        Some(Self { number: next()?.parse().ok()?, time: next()?.parse().ok()?, kind: next()?, title: next()?, detail: next()?, about: next()? })
    }
}

impl Events {
    pub fn open(file: PathBuf) -> Self {
        let text = std::fs::read_to_string(&file).unwrap_or_default();
        let mut all: VecDeque<Event> = text.lines().filter_map(Event::read).collect();
        if all.len() > MOST {
            all.drain(..all.len() - MOST);
            let _ = std::fs::write(&file, all.iter().map(|event| event.line() + "\n").collect::<String>());
        }
        Self { file, all: Mutex::new(all), news: Condvar::new() }
    }

    pub fn add(&self, kind: &str, title: impl Into<String>, detail: impl Into<String>, about: impl Into<String>) {
        let mut all = self.all.lock().unwrap();
        let event = Event { number: all.back().map_or(1, |last| last.number + 1), time: now(), kind: kind.into(), title: title.into(), detail: detail.into(), about: about.into() };
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&self.file) {
            let _ = writeln!(file, "{}", event.line());
        }
        if all.len() == MOST {
            all.pop_front();
        }
        all.push_back(event);
        self.news.notify_all();
    }

    pub fn last(&self) -> u64 {
        self.all.lock().unwrap().back().map_or(0, |event| event.number)
    }

    pub fn after(&self, number: u64) -> Vec<Event> {
        self.all.lock().unwrap().iter().filter(|event| event.number > number).cloned().collect()
    }

    /// Waits for something new, but not forever, so that a line whose other end is gone gets noticed.
    pub fn wait(&self, number: u64, patience: Duration) -> Vec<Event> {
        let all = self.all.lock().unwrap();
        let is_old = |all: &mut VecDeque<Event>| all.back().is_none_or(|last| last.number <= number);
        let (all, _) = self.news.wait_timeout_while(all, patience, is_old).unwrap();
        all.iter().filter(|event| event.number > number).cloned().collect()
    }

    pub fn clear(&self) {
        // The numbers go on, or the bar would wait for ones that were there before.
        let mut all = self.all.lock().unwrap();
        let last = all.back().cloned();
        all.clear();
        all.extend(last.map(|last| Event { kind: "cleared".into(), title: String::new(), detail: String::new(), about: String::new(), ..last }));
        let _ = std::fs::write(&self.file, all.iter().map(|event| event.line() + "\n").collect::<String>());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_kept_and_counted_on() {
        let file = std::env::temp_dir().join(format!("kguard events {}", std::process::id()));
        let _ = std::fs::remove_file(&file);
        let events = Events::open(file.clone());
        events.add("bad", "A\tthief", "line\nbreak", r"C:\a.exe");
        events.add("scan", "Done", "", "");
        assert_eq!((events.last(), events.after(1).len()), (2, 1));
        let again = Events::open(file.clone());
        assert_eq!(again.after(0)[0].title, "A thief");
        again.clear();
        assert!(again.wait(2, Duration::from_millis(5)).is_empty());
        again.add("odd", "x", "", "");
        assert_eq!(again.wait(2, Duration::from_secs(5))[0].number, 3);
        std::fs::remove_file(file).unwrap();
    }
}
