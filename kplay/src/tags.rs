//! What a song or film says about itself. Reading that takes a moment for each, so it is kept.

use kit::Win;
use std::collections::HashMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{HWND, PROPERTYKEY};
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PropVariantToUInt64};
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreFromParsingName, GPS_DEFAULT};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Something was read.
pub const TOLD: u32 = WM_APP + 32;

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub number: u32,
    pub length: Duration,
}

pub fn name_of(path: &Path) -> String {
    let text = path.to_string_lossy();
    if crate::files::is_far(path) {
        return text.into_owned();
    }
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    // Windows calls them `Track02.cda`.
    let number = name.strip_prefix("Track").filter(|_| crate::files::is_on_disc(path)).and_then(|number| number.parse::<u32>().ok());
    number.map_or(name.into_owned(), |number| format!("Track {number}"))
}

pub fn read(path: &Path) -> Tags {
    let store: Result<IPropertyStore> = unsafe { SHGetPropertyStoreFromParsingName(&HSTRING::from(path), None, GPS_DEFAULT) };
    let Ok(store) = store else { return Tags::default() };
    let text = |key: &PROPERTYKEY| unsafe {
        let text = store.GetValue(key).and_then(|value| PropVariantToStringAlloc(&value)).ok()?;
        let owned = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        owned.map(|text| text.trim().replace(['\t', '\n', '\r'], " "))
    };
    let number = |key: &PROPERTYKEY| unsafe { store.GetValue(key).and_then(|value| PropVariantToUInt64(&value)) }.unwrap_or(0);
    Tags {
        title: text(&PKEY_Title).unwrap_or_default(),
        artist: text(&PKEY_Music_DisplayArtist).filter(|artist| !artist.is_empty()).or_else(|| text(&PKEY_Music_AlbumArtist)).unwrap_or_default(),
        album: text(&PKEY_Music_AlbumTitle).unwrap_or_default(),
        number: number(&PKEY_Music_TrackNumber) as u32,
        length: Duration::from_nanos(number(&PKEY_Media_Duration).saturating_mul(100)),
    }
}

fn stamp(path: &Path) -> Option<u64> {
    std::fs::metadata(path).ok().map(|about| about.last_write_time() ^ about.file_size().rotate_left(40))
}

type Known = HashMap<PathBuf, (u64, Tags)>;

fn note() -> PathBuf {
    kit::settings::folder().join("player tags.txt")
}

fn parse(text: &str) -> Known {
    text.lines().filter_map(|line| {
        let mut parts = line.split('\t');
        let mut next = || parts.next();
        let (path, stamp) = (next()?.into(), next()?.parse().ok()?);
        let (number, ms) = (next()?.parse().ok()?, next()?.parse().ok()?);
        Some((path, (stamp, Tags { number, length: Duration::from_millis(ms), title: next()?.into(), artist: next()?.into(), album: next()?.into() })))
    }).collect()
}

fn write(known: &Known) -> String {
    let line = |(path, (stamp, tags)): (&PathBuf, &(u64, Tags))| format!("{}\t{stamp}\t{}\t{}\t{}\t{}\t{}\n", path.display(), tags.number, tags.length.as_millis(), tags.title, tags.artist, tags.album);
    known.iter().map(line).collect()
}

/// Reads on a thread of its own, and first what was asked for last.
pub struct Reader {
    asks: Sender<Vec<PathBuf>>,
    found: Receiver<(PathBuf, Tags)>,
}

impl Reader {
    pub fn start(win: Win) -> Self {
        let ((asks, asked), (tell, found)) = (channel::<Vec<PathBuf>>(), channel());
        let window = win.hwnd.0 as isize;
        std::thread::spawn(move || {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            let news = || Win { hwnd: HWND(window as *mut _) }.post(TOLD, 0, 0);
            let mut known: Known = parse(&std::fs::read_to_string(note()).unwrap_or_default());
            while let Ok(mut wanted) = asked.recv() {
                let (mut last, mut has_new) = (Instant::now(), false);
                wanted.reverse();
                while let Some(path) = wanted.pop() {
                    if let Ok(more) = asked.try_recv() {
                        wanted.push(path);
                        wanted.extend(more.into_iter().rev());
                        continue;
                    }
                    let Some(stamp) = stamp(&path) else { continue };
                    let tags = match known.get(&path) {
                        Some((then, tags)) if *then == stamp => tags.clone(),
                        _ => {
                            let tags = read(&path);
                            known.insert(path.clone(), (stamp, tags.clone()));
                            has_new = true;
                            tags
                        }
                    };
                    if tell.send((path, tags)).is_err() {
                        return;
                    }
                    if last.elapsed() > Duration::from_millis(150) {
                        last = Instant::now();
                        news();
                    }
                }
                news();
                if has_new {
                    known.retain(|path, _| path.exists());
                    let _ = std::fs::write(note(), write(&known));
                }
            }
        });
        Self { asks, found }
    }

    pub fn want(&self, paths: Vec<PathBuf>) {
        let _ = self.asks.send(paths);
    }

    pub fn told(&self) -> impl Iterator<Item = (PathBuf, Tags)> + '_ {
        self.found.try_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_read_is_kept() {
        let tags = Tags { title: "A".into(), artist: String::new(), album: "ä".into(), number: 3, length: Duration::from_millis(61_500) };
        let known: Known = [(r"C:\a b.mp3".into(), (77, tags))].into();
        assert_eq!(parse(&write(&known)), known);
        assert!(parse("nonsense\n\t\t\t").is_empty());
    }

    #[test]
    fn a_name_stands_in_for_a_title() {
        assert_eq!((name_of(Path::new(r"C:\Songs\01 One.mp3")), name_of(Path::new("http://a/b"))), ("01 One".into(), "http://a/b".into()));
    }
}
