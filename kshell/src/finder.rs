//! Decides what Start shows for the words in its line: programs, settings, files, a sum, and the web as the last resort.

use crate::apps::Library;
use crate::hunt::Found;
use kit::art::Art;
use kit::math::{work_out, Angle, Known};
use kit::number::Number;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The most that is shown for what was typed.
pub const MOST: usize = 10;
/// Room that programs and settings leave for files, if there are some.
const FILES: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Its place in the library.
    App(usize),
    File(Found),
    /// What comes out.
    Sum(String),
    Site(String),
    Web(String),
}

impl What {
    /// Whether both are the same thing, however well they fit. Of sums, websites and the web there is only ever one.
    pub fn is(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(a), Self::File(b)) => a.path == b.path,
            (Self::Sum(_), Self::Sum(_)) | (Self::Site(_), Self::Site(_)) | (Self::Web(_), Self::Web(_)) => true,
            _ => self == other,
        }
    }

    /// How it is called, and what is said about it.
    pub fn words(&self, library: &Library) -> (String, String) {
        match self {
            Self::App(app) => (library.apps[*app].name.clone(), library.place(*app).into()),
            Self::File(found) => {
                let name = if is_link(&found.path) { found.path.file_stem() } else { found.path.file_name() };
                (name.unwrap_or(found.path.as_os_str()).to_string_lossy().into_owned(), within(&found.path))
            }
            Self::Sum(sum) => (format!("= {sum}"), "Enter copies it".into()),
            Self::Site(site) => (site.clone(), "Website".into()),
            Self::Web(words) => (words.clone(), "Search the web".into()),
        }
    }

    /// Opens a website, or what else has an address.
    pub fn address(&self) -> Option<String> {
        match self {
            Self::File(found) => Some(found.path.to_string_lossy().into_owned()),
            Self::Site(site) if site.contains("://") => Some(site.clone()),
            Self::Site(site) => Some(format!("https://{site}")),
            Self::Web(words) => Some(format!("https://www.google.com/search?q={}", encoded(words))),
            _ => None,
        }
    }
}

/// The names of the last folders on the way to a file.
fn within(path: &Path) -> String {
    let folders: Vec<_> = path.parent().into_iter().flat_map(Path::components).collect();
    let names: Vec<String> = folders.iter().rev().take(2).rev().map(|part| part.as_os_str().to_string_lossy().trim_end_matches('\\').to_string()).filter(|name| !name.is_empty()).collect();
    names.join(" \u{203A} ")
}

fn encoded(words: &str) -> String {
    let letter = |byte: u8| match byte {
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (byte as char).to_string(),
        b' ' => "+".into(),
        _ => format!("%{byte:02X}"),
    };
    words.bytes().map(letter).collect()
}

/// Everything for these words, the best first.
pub fn find(library: &Library, files: Vec<Found>, query: &str) -> Vec<What> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    if let Some(found) = written_out(query) {
        return vec![What::File(found)];
    }
    let is_known = |link: &Path| link.file_stem().is_some_and(|name| library.apps.iter().any(|app| name.eq_ignore_ascii_case(&app.name)));
    let files: Vec<Found> = files.into_iter().filter(|found| !is_link(&found.path) || !is_known(&found.path)).collect();
    let (first, last) = (sum(query).map(What::Sum), if is_site(query) { What::Site(query.into()) } else { What::Web(query.into()) });
    let room = MOST - 1 - first.is_some() as usize;
    let apps = library.search(query, room - files.len().min(FILES));
    let left = room - apps.len();
    let mut both: Vec<(i32, What)> = apps.into_iter().map(|(score, app)| (score, What::App(app))).collect();
    // A file that turns up late must not push away a program that somebody is about to open.
    let top = both.first().map_or(i32::MAX, |(score, _)| if *score >= 450 { *score } else { i32::MAX });
    both.extend(files.into_iter().take(left).map(|found| (found.score.min(top - 1), What::File(found))));
    both.sort_by_key(|(score, _)| -score);
    first.into_iter().chain(both.into_iter().map(|(_, what)| what)).chain([last]).collect()
}

/// Whether a file only leads to something else.
fn is_link(path: &Path) -> bool {
    path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("lnk") || ending.eq_ignore_ascii_case("url"))
}

/// A path that is typed in full. Every letter asks for it, and another PC may not answer.
fn written_out(query: &str) -> Option<Found> {
    const PATIENCE: Duration = Duration::from_millis(250);
    let path = Some(PathBuf::from(query.trim_matches('"'))).filter(|path| path.is_absolute())?;
    let about = kit::in_time(PATIENCE, [path.clone()], |path| std::fs::metadata(path).ok()).next().flatten().flatten()?;
    Some(Found { path, is_folder: about.is_dir(), score: 0 })
}

/// `12 * 7`, but not `2026-12-31` or a single number.
fn sum(query: &str) -> Option<String> {
    let has = |signs: &str| query.chars().any(|c| signs.contains(c));
    let is_date = query.matches('-').count() > 1 && !has("+*/^%() ");
    if !query.contains(|c: char| c.is_ascii_digit()) || !has("+-*/^%()\u{D7}\u{F7}\u{2212}") || is_date {
        return None;
    }
    let known = Known { angle: Angle::Degrees, answer: Number::from(0.0), x: None };
    let sum = work_out(query, known).ok()?.text();
    (sum != query).then_some(sum)
}

fn is_site(query: &str) -> bool {
    if query.contains("://") {
        return true;
    }
    let host = query.split(['/', '?', ':']).next().unwrap_or_default();
    let ending = host.rsplit('.').next().unwrap_or_default();
    !query.contains([' ', '\\']) && host.len() > ending.len() + 1 && ending.len() > 1 && ending.chars().all(|c| c.is_ascii_alphabetic()) && !is_file_ending(ending)
}

/// Few of these are also the ending of a website.
fn is_file_ending(ending: &str) -> bool {
    picture(Path::new(&format!("a.{ending}")), false) != PAPER || ["json", "js", "html", "css", "lua", "rs", "cpp", "cs", "dll", "ini", "log"].contains(&ending)
}

const PAPER: Art = ("imageres.dll", 2);
/// For everything on the web.
pub const GLOBE: Art = ("shell32.dll", 14);

/// Windows' picture for this kind of file.
pub fn picture(path: &Path, is_folder: bool) -> Art {
    const KINDS: [(u16, &[&str]); 7] = [
        (15, &["exe", "msi", "lnk", "url", "bat", "cmd", "ps1", "msc", "cpl"]),
        (21, &["png", "jpg", "jpeg", "gif", "bmp", "webp", "heic", "avif", "svg", "psd", "ico", "tif", "tiff", "kra"]),
        (22, &["mp3", "wav", "flac", "ogg", "m4a", "aac", "wma", "opus", "mid"]),
        (23, &["mp4", "mkv", "mov", "avi", "webm", "wmv", "m4v"]),
        (174, &["zip", "rar", "7z", "tar", "gz", "xz", "cab"]),
        (90, &["doc", "docx", "odt", "rtf", "pdf", "pptx", "ppt", "xlsx", "xls", "csv"]),
        (19, &["txt", "md"]),
    ];
    if is_folder {
        return ("imageres.dll", 3);
    }
    let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    KINDS.iter().find(|(_, endings)| endings.contains(&ending.as_str())).map_or(PAPER, |(number, _)| ("imageres.dll", *number))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, score: i32) -> Found {
        Found { path: path.into(), is_folder: false, score }
    }

    #[test]
    fn sums_are_told_from_dates_and_names() {
        assert_eq!([sum("12*7"), sum("2 + 2"), sum("(3+4)^2"), sum("200 - 10%")].map(Option::unwrap), ["84", "4", "49", "180"]);
        assert!(["2026-12-31", "42", "c++", "7-zip", "notepad", "1/"].iter().all(|text| sum(text).is_none()));
    }

    #[test]
    fn websites_are_told_from_files() {
        assert!(["youtube.com", "a.b.co.uk/x?y", "https://x.y", "roblox.com"].iter().all(|text| is_site(text)));
        assert!(["youtube", "notes.txt", "a b.com", "song.mp3", ".com", "3.14", "regedit.exe"].iter().all(|text| !is_site(text)));
        assert_eq!(What::Web("a&b c\u{fc}".into()).address().unwrap(), "https://www.google.com/search?q=a%26b+c%C3%BC");
    }

    #[test]
    fn files_have_their_place_among_the_rest() {
        let library = Library::load();
        let files = || vec![file(r"C:\Users\me\Documents\night light.txt", 900), file(r"D:\b\night.png", 600)];
        let found = find(&library, files(), "night light");
        assert!(matches!(found[0], What::App(app) if library.apps[app].name == "Night light"), "{found:?}");
        assert_eq!(found.iter().filter(|what| matches!(what, What::File(_))).count(), 2);
        assert!(found.len() <= MOST && matches!(found.last(), Some(What::Web(_))));
        assert_eq!(find(&library, files(), "zzqq").first().map(|what| what.words(&library)), Some(("night light.txt".into(), "me \u{203A} Documents".into())));
        assert!(find(&library, Vec::new(), " ").is_empty());
        let links = || vec![file(r"C:\Users\me\Desktop\Night light.lnk", 880), file(r"C:\Users\me\Desktop\night game.url", 500)];
        let found = find(&library, links(), "night");
        let names: Vec<_> = found.iter().filter(|what| matches!(what, What::File(_))).map(|what| what.words(&library).0).collect();
        assert_eq!(names, ["night game"], "what Start lists already needs no link");
        assert!(matches!(&find(&library, Vec::new(), r"C:\Windows")[..], [What::File(found)] if found.is_folder));
    }

    #[test]
    fn every_kind_has_a_picture() {
        for file in ["a.exe", "a.png", "a.mp3", "a.mkv", "a.zip", "a.docx", "a.txt", "a.xyz"] {
            assert!(kit::art::drawn(picture(Path::new(file), false), 48, 0xFF7A1F).is_some(), "{file}");
        }
        assert!(kit::art::drawn(picture(Path::new("a"), true), 48, 0xFF7A1F).is_some());
    }
}
