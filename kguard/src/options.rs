//! Everything about the guard that can be chosen. Each option is a name and one of a few words, so that the
//! service, the file and the pages of Settings need nothing else.

use std::path::Path;

pub struct Choice {
    pub name: &'static str,
    /// The first one counts until somebody chooses.
    pub words: &'static [&'static str],
}

pub const CHOICES: &[Choice] = &[
    // What is looked at.
    Choice { name: "files", words: &["on", "off"] },
    Choice { name: "programs", words: &["on", "off"] },
    Choice { name: "hold", words: &["on", "off"] },
    Choice { name: "scripts", words: &["on", "off"] },
    Choice { name: "changes", words: &["on", "off"] },
    Choice { name: "locking", words: &["on", "off"] },
    // What happens then.
    Choice { name: "act", words: &["away", "stop", "tell"] },
    Choice { name: "care", words: &["normal", "strict", "calm"] },
    Choice { name: "odd", words: &["tell", "away", "quiet"] },
    // When, and how much of the PC that may take.
    Choice { name: "daily", words: &["quick", "full", "off"] },
    Choice { name: "hour", words: &["12", "0", "3", "6", "9", "15", "18", "21"] },
    Choice { name: "speed", words: &["quiet", "normal", "fast"] },
    Choice { name: "deep", words: &["off", "on"] },
    Choice { name: "fetch", words: &["off", "on"] },
    // The internet.
    Choice { name: "wall", words: &["off", "open", "ask", "closed"] },
    Choice { name: "home", words: &["on", "off"] },
    Choice { name: "signed", words: &["on", "off"] },
    Choice { name: "reporters", words: &["off", "on"] },
];

/// Lists beside the choices: places nobody looks at, and files that are fine whatever the rules say.
pub const LISTS: [&str; 2] = ["skip", "allow"];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Options {
    lines: Vec<(String, String)>,
}

impl Options {
    pub fn read(text: &str) -> Self {
        let mut options = Self::default();
        text.lines().filter_map(|line| line.split_once(' ')).for_each(|(name, value)| _ = options.set(name, value.trim()));
        options
    }

    pub fn text(&self) -> String {
        self.lines.iter().map(|(name, value)| format!("{name} {value}\n")).collect()
    }

    pub fn get(&self, name: &str) -> &str {
        let chosen = self.lines.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str());
        chosen.or_else(|| CHOICES.iter().find(|choice| choice.name == name).map(|choice| choice.words[0])).unwrap_or_default()
    }

    pub fn is(&self, name: &str) -> bool {
        self.get(name) == "on"
    }

    /// False if there is no such option or no such word.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        if LISTS.contains(&name) {
            self.unset(name, value);
            self.lines.push((name.into(), value.into()));
            return true;
        }
        let is_known = CHOICES.iter().any(|choice| choice.name == name && choice.words.contains(&value));
        if is_known {
            self.lines.retain(|(known, _)| known != name);
            self.lines.push((name.into(), value.into()));
        }
        is_known
    }

    /// Takes one entry out of a list.
    pub fn unset(&mut self, name: &str, value: &str) {
        self.lines.retain(|(known, entry)| known != name || !entry.eq_ignore_ascii_case(value));
    }

    pub fn list<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.lines.iter().filter(move |(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    /// Whether nobody should look at this file. An entry is a file, a folder, or `*.ending`.
    pub fn is_skipped(&self, path: &Path) -> bool {
        let path = path.to_string_lossy().to_lowercase();
        self.list("skip").map(str::to_lowercase).any(|entry| match entry.strip_prefix('*') {
            Some(ending) => path.ends_with(ending),
            None => path.strip_prefix(entry.trim_end_matches('\\')).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\')),
        })
    }

    /// From how many points on a file is bad.
    pub fn limit(&self) -> u32 {
        match self.get("care") {
            "strict" => 50,
            "calm" => 85,
            _ => 70,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_survive_the_file() {
        let mut options = Options::default();
        assert_eq!((options.get("act"), options.get("wall"), options.limit()), ("away", "off", 70));
        assert!(options.set("act", "tell") && options.set("care", "strict") && options.set("skip", r"C:\My builds"));
        assert!(!options.set("act", "explode") && !options.set("nothing", "on"));
        let again = Options::read(&options.text());
        assert_eq!(again, options);
        assert_eq!((again.get("act"), again.limit()), ("tell", 50));
    }

    #[test]
    fn places_are_skipped_whole() {
        let options = Options::read("skip C:\\My builds\\\nskip *.log\n");
        for (path, skipped) in [(r"c:\my builds\a\b.exe", true), (r"C:\My builds", true), (r"C:\My buildsX\b.exe", false), (r"D:\x.LOG", true), (r"D:\x.exe", false)] {
            assert_eq!(options.is_skipped(Path::new(path)), skipped, "{path}");
        }
    }
}
