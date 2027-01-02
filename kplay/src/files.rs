//! Which files are films and which are songs, and what is meant by a word on the command line.

use std::path::{Path, PathBuf};

const FILMS: [&str; 28] = [
    "mp4", "m4v", "mp4v", "mov", "mkv", "mk3d", "webm", "avi", "divx", "xvid", "wmv", "wm", "asf", "mpg", "mpeg", "mpe", "m1v", "m2v", "m2t", "m2ts", "mts", "vob", "3gp", "3gpp", "3g2", "3gp2", "ogv", "ogm",
];
const SONGS: [&str; 29] =
    ["mp3", "mp2", "mpa", "m4a", "m4b", "m4r", "aac", "adt", "adts", "flac", "wav", "ogg", "oga", "opus", "wma", "aif", "aiff", "aifc", "mka", "amr", "ac3", "ec3", "mid", "midi", "rmi", "kar", "cda", "au", "snd"];
/// What Windows' player cannot play, so that ours does it.
const WRITTEN: [&str; 4] = ["mid", "midi", "rmi", "kar"];
const LISTS: [&str; 9] = ["m3u", "m3u8", "pls", "wpl", "zpl", "asx", "wax", "wvx", "wmx"];
/// How other programs ask for Windows' player.
const LINKS: [&str; 3] = ["ms-media-player:", "mswindowsmusic:", "mswindowsvideo:"];

fn is_of(path: &Path, kinds: &[&str]) -> bool {
    path.extension().is_some_and(|kind| kinds.iter().any(|known| kind.eq_ignore_ascii_case(known)))
}

pub fn is_film(path: &Path) -> bool {
    is_of(path, &FILMS)
}

pub fn is_song(path: &Path) -> bool {
    is_of(path, &SONGS) && (cfg!(windows) || !is_written(path) && !is_on_disc(path))
}

/// Whether it only says which notes there are.
pub fn is_written(path: &Path) -> bool {
    is_of(path, &WRITTEN)
}

pub fn is_from_sun(path: &Path) -> bool {
    is_of(path, &["au", "snd"])
}

/// Whether it is a song on a CD.
pub fn is_on_disc(path: &Path) -> bool {
    is_of(path, &["cda"])
}

pub fn is_ours(path: &Path) -> bool {
    is_film(path) || is_song(path)
}

/// Something on the internet, such as a radio station.
pub fn is_far(path: &Path) -> bool {
    let text = path.to_string_lossy();
    ["http://", "https://"].iter().any(|start| text.get(..start.len()).is_some_and(|text| text.eq_ignore_ascii_case(start)))
}

/// For the window that asks for files.
pub fn readable() -> String {
    let all: Vec<String> = FILMS.iter().chain(SONGS.iter().filter(|kind| is_song(Path::new(&format!("a.{kind}"))))).chain(&LISTS).chain(&["ts"]).map(|kind| format!("*.{kind}")).collect();
    all.join(";")
}

/// Before the letter of a drive with a CD in it, as `kshell` offers it when one is put in.
const DISC: &str = "ms-media-player:?disc=";

/// The file that a word on the command line means. A link to Windows' player means none.
pub fn linked(word: &str) -> Option<PathBuf> {
    let small = word.to_lowercase();
    if let Some([letter @ b'a'..=b'z']) = small.strip_prefix(DISC).map(str::as_bytes) {
        return Some(format!(r"{}:\", letter.to_ascii_uppercase() as char).into());
    }
    match () {
        _ if LINKS.iter().any(|link| small.starts_with(link)) => None,
        _ if is_far(Path::new(word)) => Some(word.into()),
        _ => std::path::absolute(word).ok(),
    }
}

/// Puts what a list names in its place, and leaves out what is no longer there.
pub fn unrolled(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().flat_map(|path| if is_of(&path, &LISTS) { listed(&path) } else { vec![path] }).collect()
}

fn listed(list: &Path) -> Vec<PathBuf> {
    let text = crate::words::decode(&std::fs::read(list).unwrap_or_default());
    let folder = list.parent().unwrap_or(list);
    entries(&text).into_iter().map(|entry| if is_far(Path::new(&entry)) { entry.into() } else { folder.join(entry) }).filter(|path| is_far(path) || path.is_file()).collect()
}

fn entries(text: &str) -> Vec<String> {
    let start = text.trim_start();
    if start.starts_with('<') {
        let plain = |text: &str| text.replace("&apos;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        return named(text).into_iter().map(plain).collect();
    }
    if ["[playlist]", "[reference]"].iter().any(|head| start.get(..head.len()).is_some_and(|start| start.eq_ignore_ascii_case(head))) {
        let is_file = |name: &str| ["file", "ref"].iter().any(|start| name.trim().to_lowercase().starts_with(start));
        let file = |line: &str| line.split_once('=').filter(|(name, _)| is_file(name)).map(|(_, file)| file.trim().to_string());
        return text.lines().filter_map(file).collect();
    }
    text.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#')).map(String::from).collect()
}

/// What lists of Windows' players name: each entry as `<media src="…">` or, in the oldest ones and in any letters, `<ref href = "…">`.
fn named(text: &str) -> Vec<&str> {
    let small = text.to_ascii_lowercase();
    let mark = |tag: &str, field: &str| {
        let starts = small.match_indices(tag).map(|(at, _)| at + tag.len()).filter(|at| small[*at..].starts_with(char::is_whitespace));
        let inside = starts.filter_map(|at| Some((at, at + small[at..].find('>')?)));
        inside.filter_map(|(from, to)| {
            let after = text[from + small[from..to].find(field)? + field.len()..to].trim_start().strip_prefix('=')?.trim_start();
            let quote = after.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            after[1..].split(quote).next()
        }).collect::<Vec<_>>()
    };
    let media = mark("<media", "src");
    if media.is_empty() { mark("<ref", "href") } else { media }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_told_apart() {
        assert!(is_film(Path::new(r"C:\a.MKV")) && !is_film(Path::new(r"C:\a.mp3")) && is_song(Path::new("a.Flac")) && !is_ours(Path::new("a.ts")));
        assert!(is_far(Path::new("HTTPS://radio.example/live")) && !is_far(Path::new(r"C:\http.mp3")));
    }

    #[cfg(not(windows))]
    #[test]
    fn words_name_their_file() {
        assert_eq!((linked("/a b.mp3"), linked("http://a/b.mp3")), (Some("/a b.mp3".into()), Some("http://a/b.mp3".into())));
        assert!(!is_song(Path::new("a.mid")) && !readable().contains("*.mid;") && readable().contains("*.flac"));
    }

    #[cfg(windows)]
    #[test]
    fn words_name_their_file() {
        assert_eq!((linked("mswindowsmusic:"), linked("ms-media-player:?x")), (None, None));
        assert_eq!((linked("ms-media-player:?disc=D"), linked(r"ms-media-player:?disc=D:\x")), (Some(r"D:\".into()), None));
        assert_eq!((crate::tags::name_of(Path::new(r"D:\Track02.cda")), crate::tags::name_of(Path::new(r"D:\Track02.mp3"))), ("Track 2".into(), "Track02".into()));
        assert_eq!(linked(r"C:\a b.mp3"), Some(r"C:\a b.mp3".into()));
        assert_eq!(linked("http://a/b.mp3"), Some("http://a/b.mp3".into()));
    }

    #[test]
    fn lists_are_read() {
        assert_eq!(entries("#EXTM3U\r\n#EXTINF:3,A\r\na b.mp3\r\n\r\nhttp://x/y\r\n"), ["a b.mp3", "http://x/y"]);
        assert_eq!(entries("[playlist]\nNumberOfEntries=2\nFile1=one.mp3\nTitle1=One\nFile2=two.mp3"), ["one.mp3", "two.mp3"]);
        assert_eq!(entries(r#"<?wpl?><smil><seq><media src="..\M &amp; N.mp3" cid="{1}"/><media tid="2" src="b.mp3"/></seq></smil>"#), [r"..\M & N.mp3", "b.mp3"]);
        assert_eq!(entries("<ASX version = \"3.0\">\n<Title>T</Title><Entry><Ref HREF = \"http://a/b?c&amp;d\" /></Entry><entry><ref\nhref='e f.wma'/></entry><reference href=\"no\"/></ASX>"), ["http://a/b?c&d", "e f.wma"]);
        assert_eq!(entries("[Reference]\r\nRef1=http://a/b\r\nRef2=http://c/d"), ["http://a/b", "http://c/d"]);
    }
}
