//! Looks into archives, unpacks and makes them, with what the system has for that.

use crate::folder::{date_of, Entry};
use crate::native::IGNORES_CASE;
use crate::native::library::{self, harmless, Extras, Writer, CANNOT};
use crate::plan;
use crate::progress::Progress;
use kit::Dialog;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Write};
use std::path::{Path, PathBuf, MAIN_SEPARATOR as APART};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

/// Those that Files opens itself.
const ENDINGS: [&str; 8] = ["zip", "7z", "rar", "tar", "tgz", "tbz2", "txz", "cab"];
/// These hold a single file.
const SINGLE: [&str; 5] = ["gz", "bz2", "xz", "zst", "lzma"];
/// These have a program that they are meant for.
const OTHERS: [&str; 4] = ["iso", "jar", "cbz", "cbr"];
pub const PIECE: usize = 256 * 1024;
/// How many archives stay in mind.
const KNOWN: usize = 4;

/// Gives the next piece of a file in an archive, which is nothing at the end.
pub type Flow<'a> = dyn FnMut(&mut [u8]) -> Result<usize, Trouble> + 'a;

pub enum Trouble {
    Password,
    Damaged(String),
    Disk(Error),
    /// The user has seen enough.
    Stopped,
}

impl From<Error> for Trouble {
    fn from(error: Error) -> Self {
        Self::Disk(error)
    }
}

impl From<Trouble> for Error {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Disk(error) => error,
            Trouble::Password => Error::other("The password does not fit"),
            Trouble::Damaged(why) => Error::other(why),
            Trouble::Stopped => ErrorKind::Interrupted.into(),
        }
    }
}

/// One file or folder in an archive, by its whole way from the top.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub name: String,
    pub folder: bool,
    pub size: u64,
    /// As Windows counts.
    pub modified: u64,
    pub locked: bool,
    /// Who may do what with it, as Linux keeps it, if the archive says so.
    pub rights: Option<u32>,
    /// Where it leads if it is a link.
    pub link: Option<String>,
}

pub struct Contents {
    file: PathBuf,
    stamp: (u64, u64),
    items: Vec<Item>,
    password: Mutex<Option<String>>,
}

fn is_among(file: &Path, endings: &[&str]) -> bool {
    file.extension().is_some_and(|ending| endings.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

/// Whether opening it shows what is inside.
pub fn opens(file: &Path) -> bool {
    (is_among(file, &ENDINGS) || is_among(file, &SINGLE)) && !is_among(file, CANNOT)
}

/// Whether it can be looked into.
pub fn knows(file: &Path) -> bool {
    opens(file) || is_among(file, &OTHERS) && !is_among(file, CANNOT)
}

/// Holds one file only, without a name of its own.
fn is_single(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ending = name.rsplit('.').next().unwrap_or_default();
    SINGLE.contains(&ending) && !name.trim_end_matches(ending).ends_with(".tar.")
}

/// The archive that a path leads into, and the way from there, which is empty at its top.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let archive = path.ancestors().find(|part| knows(part) && part.is_file())?;
    Some((archive.into(), path.strip_prefix(archive).ok()?.to_string_lossy().into_owned()))
}

/// As the archive has it, but with a name that stays below the folder it is unpacked to.
fn placed(mut item: Item, file: &Path) -> Option<Item> {
    item.name = if is_single(file) { file.file_stem()?.to_string_lossy().into_owned() } else { harmless(&item.name) };
    Some(item).filter(|item| !item.name.is_empty())
}

/// What a name is looked up by.
fn key(name: &str) -> Cow<'_, str> {
    if IGNORES_CASE { name.to_lowercase().into() } else { name.into() }
}

impl Contents {
    pub fn of(file: &Path) -> Result<Arc<Self>, Trouble> {
        static ALL: Mutex<Vec<Arc<Contents>>> = Mutex::new(Vec::new());
        let about = std::fs::metadata(file)?;
        let stamp = (about.len(), kit::folder::changed(&about));
        if let Some(there) = ALL.lock().unwrap().iter().find(|there| there.file == file && there.stamp == stamp) {
            return Ok(there.clone());
        }
        let mut items: Vec<Item> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        for item in library::list(file, is_single(file))?.into_iter().filter_map(|item| placed(item, file)) {
            // A name that comes twice means the last one.
            match at.get(&*key(&item.name)) {
                Some(at) => items[*at] = item,
                None => {
                    at.insert(key(&item.name).into_owned(), items.len());
                    items.push(item);
                }
            }
        }
        let contents = Arc::new(Self { file: file.into(), stamp, items, password: Mutex::default() });
        let mut all = ALL.lock().unwrap();
        all.retain(|there| there.file != file);
        all.truncate(KNOWN - 1);
        all.insert(0, contents.clone());
        Ok(contents)
    }

    /// Whether the way leads to a file and not a folder.
    fn is_file(&self, inside: &str) -> bool {
        self.items.iter().any(|item| !item.folder && key(&item.name) == key(inside))
    }

    /// What lies in one of its folders.
    fn list(&self, inside: &str) -> Option<Vec<Entry>> {
        let mut all: Vec<Entry> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut is_there = inside.is_empty();
        for item in &self.items {
            let Some(rest) = below(&item.name, inside) else { continue };
            is_there = true;
            let Some(name) = rest.split(APART).next().filter(|name| !name.is_empty()) else { continue };
            let is_itself = name.len() == rest.len();
            let folder = item.folder || !is_itself;
            let entry = Entry {
                path: self.file.join(inside).join(name),
                name: name.into(),
                folder,
                size: if folder { 0 } else { item.size },
                modified: item.modified,
                attributes: 0,
                within: None,
            };
            match at.get(&*key(name)) {
                Some(at) if is_itself || all[*at].modified < entry.modified => all[*at] = entry,
                Some(_) => {}
                None => {
                    at.insert(key(name).into_owned(), all.len());
                    all.push(entry);
                }
            }
        }
        is_there.then_some(all)
    }

    /// Everything below a folder with this in its name.
    fn find(&self, inside: &str, text: &str) -> Vec<Entry> {
        let mut folders = HashSet::new();
        let mut all = Vec::new();
        for item in &self.items {
            let Some(rest) = below(&item.name, inside) else { continue };
            // Folders are often not listed themselves.
            let ends = rest.match_indices(APART).map(|(at, _)| at).chain([rest.len()]);
            for end in ends {
                let (way, is_itself) = (&rest[..end], end == rest.len());
                let Some((within, name)) = way.rsplit_once(APART).filter(|(_, name)| name.to_lowercase().contains(text)) else { continue };
                let folder = item.folder || !is_itself;
                if !folder || folders.insert(key(way).into_owned()) {
                    let size = if folder { 0 } else { item.size };
                    all.push(Entry { name: name.into(), path: self.file.join(inside).join(way), folder, size, modified: item.modified, attributes: 0, within: Some(within.into()) });
                }
            }
        }
        all
    }

    fn is_locked(&self) -> bool {
        self.items.iter().any(|item| item.locked)
    }

    /// Asks for the password if one is needed. Returns false if the user has none.
    fn unlock(&self) -> bool {
        // The smallest is the fastest to try.
        let Some(first) = self.items.iter().filter(|item| item.locked && !item.folder).min_by_key(|item| item.size) else { return true };
        let mut known = self.password.lock().unwrap();
        let mut title = "This archive has a password";
        while known.is_none() {
            let name = self.file.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let answer = Dialog::new(title, name).field("", true).buttons(&["Open", "Cancel"]).ask(None);
            if answer.button != 0 {
                return false;
            }
            if self.fits(&answer.text, first) {
                *known = Some(answer.text);
            }
            title = "That is not the password";
        }
        true
    }

    fn fits(&self, password: &str, item: &Item) -> bool {
        let read = || library::each(&self.file, is_single(&self.file), Some(password), &mut |own, flow| {
            if placed(own, &self.file).is_none_or(|own| own.name != item.name) {
                return Ok(true);
            }
            // Only at the end is it certain.
            let mut piece = vec![0; PIECE];
            while flow(&mut piece)? > 0 {}
            Ok(false)
        });
        !password.is_empty() && read().is_ok()
    }

    /// Unpacks what `picks` names, or everything, without the way that leads to `base`.
    fn unpack(&self, picks: &[String], base: &str, into: &Path, progress: &Progress) -> Result<(), Trouble> {
        let is_picked = |name: &str| picks.is_empty() || picks.iter().any(|pick| below(name, pick).is_some());
        progress.expect(self.items.iter().filter(|item| is_picked(&item.name)).map(|item| item.size).sum());
        let mut extras = Extras::of(&self.file);
        let mut piece = vec![0; PIECE];
        let password = self.password.lock().unwrap().clone();
        library::each(&self.file, is_single(&self.file), password.as_deref(), &mut |item, flow| {
            let Some(item) = placed(item, &self.file).filter(|item| is_picked(&item.name)) else { return Ok(true) };
            let Some(way) = below(&item.name, base).filter(|way| !way.is_empty()) else { return Ok(true) };
            let to = into.join(way);
            if item.folder {
                std::fs::create_dir_all(&to)?;
                return Ok(true);
            }
            progress.name(way);
            std::fs::create_dir_all(to.parent().unwrap_or(into))?;
            if extras.is_link(&to, &item) {
                return Ok(true);
            }
            let mut file = File::create(&to)?;
            loop {
                let came = flow(&mut piece)?;
                if came == 0 {
                    break;
                }
                file.write_all(&piece[..came])?;
                if !progress.add(came as u64) {
                    drop(file);
                    let _ = std::fs::remove_file(&to);
                    return Err(Trouble::Stopped);
                }
            }
            if let Some(when) = date_of(item.modified) {
                let _ = file.set_modified(when);
            }
            drop(file);
            extras.done(&to, &item);
            Ok(true)
        })?;
        extras.end(into);
        Ok(())
    }
}

/// The rest of the way from a folder in the archive; empty for the folder itself.
fn below<'a>(name: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(name);
    }
    let start = name.get(..folder.len()).filter(|start| key(start) == key(folder))?;
    let rest = &name[start.len()..];
    if rest.is_empty() { Some(rest) } else { rest.strip_prefix(APART) }
}

/// The entries of a folder in an archive, or of the archive itself.
pub fn read(archive: &Path, inside: &str) -> std::io::Result<Vec<Entry>> {
    let contents = Contents::of(archive)?;
    contents.list(inside).filter(|_| !contents.is_file(inside)).ok_or_else(|| ErrorKind::NotFound.into())
}

pub fn find(archive: &Path, inside: &str, text: &str) -> Vec<Entry> {
    Contents::of(archive).map(|contents| contents.find(inside, &text.to_lowercase())).unwrap_or_default()
}

/// The name of the folder that is all there is at this place in an archive.
pub fn only_folder(archive: &Path, inside: &str) -> Option<String> {
    let mut all = Contents::of(archive).ok()?.list(inside)?;
    all.pop().filter(|only| all.is_empty() && only.folder).map(|only| only.name)
}

/// Unpacks some of what lies in the folder `inside`, or everything there, into another one. Shows how far it is, asks
/// for a password if there is one, and says what went wrong.
pub fn unpack(archive: &Path, inside: &str, names: &[String], into: &Path) -> bool {
    let name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let work = || {
        let contents = Contents::of(archive)?;
        if contents.is_locked() && !contents.unlock() {
            return Err(Trouble::Stopped);
        }
        let way = |name: &String| if inside.is_empty() { name.clone() } else { format!("{inside}{APART}{name}") };
        let picks: Vec<String> = match (names, inside) {
            ([], "") => Vec::new(),
            ([], _) => vec![inside.into()],
            _ => names.iter().map(way).collect(),
        };
        contents.unpack(&picks, inside, into, &Progress::start(format!("Unpacking {name}")))
    };
    match work() {
        Ok(()) => return true,
        Err(Trouble::Stopped) => {}
        Err(trouble) => _ = Dialog::new("This archive cannot be unpacked", name).note(Error::from(trouble).to_string()).ask(None),
    }
    false
}

/// A folder among the temporary files for what is only looked at. Those of other days go.
pub fn aside(archive: &Path) -> std::io::Result<PathBuf> {
    const DAY: Duration = Duration::from_secs(24 * 3600);
    let all = std::env::temp_dir().join("K Suite archives");
    for old in std::fs::read_dir(&all).into_iter().flatten().flatten() {
        let is_old = old.metadata().and_then(|about| about.modified()).is_ok_and(|made| SystemTime::now().duration_since(made).is_ok_and(|age| age > DAY));
        if is_old {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    let name = archive.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let folder = (1..).map(|at| all.join(at.to_string()).join(&name)).find(|folder| !folder.exists()).unwrap();
    std::fs::create_dir_all(&folder)?;
    Ok(folder)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Zip,
    Seven,
    Tar,
}

impl Kind {
    pub fn ending(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Seven => "7z",
            Self::Tar => "tar.gz",
        }
    }
}

/// Every file and folder below these, with the name it gets in the archive. Links stay links and are not followed, as
/// they can lead round in circles.
fn gathered(files: &[PathBuf]) -> Vec<(PathBuf, String, std::fs::Metadata)> {
    let mut all = Vec::new();
    let mut left: Vec<(PathBuf, String)> = files.iter().rev().filter_map(|file| Some((file.clone(), file.file_name()?.to_string_lossy().into_owned()))).collect();
    while let Some((path, name)) = left.pop() {
        let Ok(about) = std::fs::symlink_metadata(&path) else { continue };
        if about.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(inside.map(|file| (file.path(), format!("{name}/{}", file.file_name().to_string_lossy()))));
        }
        all.push((path, name, about));
    }
    all
}

/// A file on its way into an archive.
struct Counted<'a> {
    file: File,
    progress: &'a Progress,
}

impl Read for Counted<'_> {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        let came = self.file.read(into)?;
        if self.progress.add(came as u64) { Ok(came) } else { Err(Error::other("stopped")) }
    }
}

fn fill(archive: &Path, files: &[PathBuf], kind: Kind, password: Option<&str>, progress: &Progress) -> Result<(), Trouble> {
    let all = gathered(files);
    progress.expect(all.iter().filter(|(.., about)| about.is_file()).map(|(.., about)| about.len()).sum());
    let mut writer = Writer::create(archive, kind, password)?;
    for (path, name, about) in &all {
        if about.is_dir() {
            writer.folder(name, about)?;
        } else if about.is_symlink() {
            writer.link(path, name, about)?;
        } else if about.is_file() {
            progress.name(name);
            let file = File::open(path)?;
            let about = file.metadata()?;
            let went = writer.file(name, &about, &mut Counted { file, progress });
            if progress.is_stopped() {
                return Err(Trouble::Stopped);
            }
            went?;
        }
    }
    writer.end()
}

/// Packs files into a new archive beside them, and returns where it is.
pub fn pack(files: &[PathBuf], kind: Kind, password: Option<&str>) -> Option<PathBuf> {
    let first = files.first()?;
    let folder = first.parent()?;
    let name = match files {
        [one] if one.is_dir() => one.file_name()?,
        [one] => one.file_stem()?,
        _ => folder.file_name().unwrap_or(first.file_stem()?),
    };
    let archive = plan::free(&folder.join(format!("{}.{}", name.to_string_lossy(), kind.ending())), kind.ending(), &[]);
    let done = fill(&archive, files, kind, password, &Progress::start(format!("Packing {}", archive.file_name()?.to_string_lossy())));
    let Err(trouble) = done else { return Some(archive) };
    let _ = std::fs::remove_file(&archive);
    if !matches!(trouble, Trouble::Stopped) {
        Dialog::new("These files could not be packed", "Nothing was changed.").note(Error::from(trouble).to_string()).ask(None);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!("kfiles archive {name} {}", std::process::id()));
            std::fs::create_dir_all(folder.join("in/deep/er")).unwrap();
            for (file, text) in [("in/a.txt", "first"), ("in/deep/Zoë ☂.txt", "second"), ("in/deep/er/b.txt", "third")] {
                std::fs::write(folder.join(file), text).unwrap();
            }
            Self(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// With the separator of this system.
    fn way(path: &str) -> String {
        path.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    fn names(entries: &[Entry]) -> Vec<(String, bool)> {
        let mut all: Vec<_> = entries.iter().map(|entry| (entry.name.clone(), entry.folder)).collect();
        all.sort();
        all
    }

    #[test]
    fn every_kind_is_made_read_and_unpacked() {
        let place = Folder::new("kinds");
        for kind in [Kind::Zip, Kind::Seven, Kind::Tar] {
            let made = pack(&[place.0.join("in")], kind, None).unwrap();
            assert!(opens(&made) && made.ends_with(format!("in.{}", kind.ending())));
            assert_eq!(names(&read(&made, "").unwrap()), [("in".into(), true)]);
            assert_eq!(names(&read(&made, &way("in/deep")).unwrap()), [("Zoë ☂.txt".into(), false), ("er".into(), true)], "{kind:?}");
            assert_eq!(read(&made, &way("in/a.txt")).unwrap_err().kind(), ErrorKind::NotFound);
            assert_eq!(names(&find(&made, "", "B.t")), [("b.txt".into(), false)]);
            assert_eq!(only_folder(&made, ""), Some("in".into()));
            assert_eq!(split(&made.join("in").join("deep")), Some((made.clone(), way("in/deep"))));
            let to = place.0.join(kind.ending());
            assert!(unpack(&made, &way("in/deep"), &["er".into()], &to) && unpack(&made, "in", &[way("deep/Zoë ☂.txt")], &to));
            assert_eq!(std::fs::read_to_string(to.join("er/b.txt")).unwrap(), "third");
            assert_eq!(std::fs::read_to_string(to.join("deep/Zoë ☂.txt")).unwrap(), "second");
            assert!(!to.join("a.txt").exists() && !to.join("er/a.txt").exists());
            let age = |file: PathBuf| file.metadata().unwrap().modified().unwrap();
            assert!(age(place.0.join("in/deep/er/b.txt")).duration_since(age(to.join("er/b.txt"))).unwrap_or_default() < Duration::from_secs(3));
        }
    }

    #[test]
    fn a_password_is_needed_and_tried() {
        let place = Folder::new("password");
        let made = pack(&[place.0.join("in")], Kind::Zip, Some("open sesame")).unwrap();
        let contents = Contents::of(&made).unwrap_or_else(|_| panic!());
        assert!(contents.is_locked());
        let item = contents.items.iter().find(|item| item.name.ends_with("a.txt")).unwrap();
        assert!(!contents.fits("open", item) && !contents.fits("", item) && contents.fits("open sesame", item));
        assert!(matches!(contents.unpack(&[], "", &place.0.join("out"), &Progress::start("")), Err(Trouble::Password)));
        *contents.password.lock().unwrap() = Some("open sesame".into());
        assert!(unpack(&made, "", &[], &place.0.join("out")));
        assert_eq!(std::fs::read_to_string(place.0.join("out/in/a.txt")).unwrap(), "first");
    }

    #[test]
    fn a_single_file_gets_its_name_from_outside() {
        assert!(is_single(Path::new("log.txt.gz")) && !is_single(Path::new("all.tar.gz")) && !is_single(Path::new("all.zip")));
    }

    #[test]
    fn a_way_goes_on_below_a_folder() {
        assert_eq!(below(&way("a/b/c"), &way("a/b")), Some("c"));
        assert_eq!((below("ab", "a"), below("a", "a"), below("a", "")), (None, Some(""), Some("a")));
        assert_eq!(below(&way("a/b"), "A").is_some(), IGNORES_CASE);
    }

    #[test]
    fn what_is_no_archive_says_so() {
        let place = Folder::new("broken");
        let file = place.0.join("broken.zip");
        std::fs::write(&file, "this is no archive at all").unwrap();
        assert!(read(&file, "").is_err());
    }
}
