//! Reads and writes archives of every kind that a library in Rust knows.

use super::helper;
use crate::archive::{Flow, Item, Kind, Trouble, PIECE};
use crate::folder::EPOCH;
use flate2::write::GzEncoder;
use kit::folder::changed;
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, EntryDecision, NtTime, Password, SourceReader};
use std::fs::{File, Metadata, Permissions};
use std::io::{BufRead, BufReader, BufWriter, Cursor, Error, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use windows::Win32::Foundation::SYSTEMTIME;
use zip::write::FullFileOptions;
use zip::{AesMode, CompressionMethod, ExtraField, ZipArchive, ZipReadOptions, ZipWriter};

/// What only programs of others can open.
const FOREIGN: [&str; 3] = ["rar", "cbr", "iso"];

fn is_foreign(file: &Path) -> bool {
    file.extension().is_some_and(|ending| FOREIGN.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

/// Whether an archive of this kind can be opened here.
pub fn can(file: &Path) -> bool {
    !is_foreign(file) || helper::reads(file)
}

const KIND: u32 = 0o170_000;
const LINK: u32 = 0o120_000;
/// How long a path may be.
const LONGEST: u64 = 4096;

fn ticks(seconds: i64) -> u64 {
    if seconds > 0 { (seconds as u64 + EPOCH) * 10_000_000 } else { 0 }
}

pub fn damaged(why: impl ToString) -> Trouble {
    Trouble::Damaged(why.to_string())
}

/// What somebody hears about each item, and how its bytes are had.
pub type Visit<'a> = dyn FnMut(Item, &mut Flow) -> Result<bool, Trouble> + 'a;

pub fn flow(from: &mut dyn Read, visit: &mut Visit, item: Item) -> Result<bool, Trouble> {
    visit(item, &mut |into| from.read(into).map_err(damaged))
}

/// Goes through an archive. `visit` may read each file, and says whether it goes on.
pub fn each(file: &Path, is_single: bool, password: Option<&str>, visit: &mut Visit) -> Result<(), Trouble> {
    let (mut open, mut head) = (File::open(file)?, [0; 8]);
    let long = open.read(&mut head)?;
    open.seek(SeekFrom::Start(0))?;
    match &head[..long] {
        [b'P', b'K', ..] => each_in_zip(open, password, visit),
        [b'7', b'z', 0xBC, 0xAF, ..] => each_in_seven(open, password, visit),
        [b'M', b'S', b'C', b'F', ..] => each_in_cabinet(open, visit),
        [b'R', b'a', b'r', b'!', ..] => helper::each(file, password, visit),
        _ if is_foreign(file) => helper::each(file, password, visit),
        _ if is_single => {
            let item = Item { modified: changed(&open.metadata()?), ..Item::default() };
            let mut plain = unpacked(open, &head[..long], file)?;
            flow(&mut plain, visit, item).map(drop)
        }
        _ => each_in_tar(unpacked(open, &head[..long], file)?, visit),
    }
}

/// What is in an archive, without unpacking any of it where that can be.
pub fn list(file: &Path, is_single: bool) -> Result<Vec<Item>, Trouble> {
    let mut all = Vec::new();
    let mut open = File::open(file)?;
    let mut head = [0; 2];
    let _ = open.read(&mut head)?;
    open.seek(SeekFrom::Start(0))?;
    match &head {
        b"PK" => {
            let mut zip = ZipArchive::new(BufReader::new(open)).map_err(damaged)?;
            for number in 0..zip.len() {
                all.extend(zip.by_index_raw(number).map(|entry| in_zip(&entry)));
            }
        }
        b"7z" => {
            let seven = ArchiveReader::new(open, Password::empty()).map_err(from_seven)?;
            let archive = seven.archive();
            all.extend(archive.files.iter().enumerate().map(|(number, entry)| Item { locked: archive.is_file_encrypted(number), ..in_seven(entry) }));
        }
        b"Ra" => return helper::list(file),
        _ if is_foreign(file) => return helper::list(file),
        _ => each(file, is_single, None, &mut |item, _| {
            all.push(item);
            Ok(true)
        })?,
    }
    Ok(all)
}

/// Takes away what a file was made smaller with, by what it begins with.
fn unpacked(file: File, head: &[u8], path: &Path) -> Result<Box<dyn Read>, Trouble> {
    /// For those who would have a small file fill the memory, in kilobytes.
    const MOST: u32 = 1 << 20;
    let file = BufReader::with_capacity(PIECE, file);
    Ok(match head {
        [0x1F, 0x8B, ..] => Box::new(flate2::bufread::MultiGzDecoder::new(file)),
        [b'B', b'Z', b'h', ..] => Box::new(bzip2::bufread::MultiBzDecoder::new(file)),
        [0xFD, b'7', b'z', b'X', b'Z', ..] => Box::new(lzma_rust2::XzReader::new(file, true)),
        [0x28, 0xB5, 0x2F, 0xFD, ..] | [0x50..=0x5F, 0x2A, 0x4D, 0x18, ..] => Box::new(Frames::Between(file)),
        _ if path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("lzma")) => Box::new(lzma_rust2::LzmaReader::new_mem_limit(file, MOST, None).map_err(damaged)?),
        _ => Box::new(file),
    })
}

/// A file with Zstandard, which may be several in a row.
enum Frames {
    Between(BufReader<File>),
    In(Box<ruzstd::decoding::StreamingDecoder<BufReader<File>, ruzstd::decoding::FrameDecoder>>),
    /// Nothing readable comes any more.
    Over,
}

impl Read for Frames {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        /// Notes of other programs lie between them.
        const NOTE: [u8; 3] = [0x2A, 0x4D, 0x18];
        loop {
            match std::mem::replace(self, Self::Over) {
                Self::Over => return Ok(0),
                Self::In(mut frame) => {
                    let came = frame.read(into)?;
                    if came > 0 || into.is_empty() {
                        *self = Self::In(frame);
                        return Ok(came);
                    }
                    *self = Self::Between(frame.into_inner());
                }
                Self::Between(mut file) => *self = match file.fill_buf()? {
                    [] => Self::Over,
                    head if head.len() >= 8 && head[1..4] == NOTE => {
                        let long = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
                        std::io::copy(&mut (&mut file).take(long as u64 + 8), &mut std::io::sink())?;
                        Self::Between(file)
                    }
                    _ => Self::In(Box::new(ruzstd::decoding::StreamingDecoder::new(file).map_err(Error::other)?)),
                },
            }
        }
    }
}

pub fn each_in_tar(file: Box<dyn Read>, visit: &mut Visit) -> Result<(), Trouble> {
    let mut tar = tar::Archive::new(file);
    for entry in tar.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let (kind, head) = (entry.header().entry_type(), entry.header());
        let (rights, modified) = (head.mode().ok(), head.mtime().unwrap_or(0));
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let goal = entry.link_name_bytes().map(|goal| String::from_utf8_lossy(&goal).into_owned());
        let link = match goal {
            Some(goal) if kind.is_symlink() => Some(goal),
            // A second name for a file that comes earlier. A link to that does the same.
            Some(goal) if kind.is_hard_link() => Some(from_to(&harmless(&name), &harmless(&goal))),
            _ => None,
        };
        if !kind.is_dir() && !kind.is_file() && !kind.is_contiguous() && !kind.is_gnu_sparse() && link.is_none() {
            continue;
        }
        let size = if kind.is_dir() || link.is_some() { 0 } else { entry.size() };
        let item = Item { name, folder: kind.is_dir(), size, modified: ticks(modified as i64), locked: false, rights, link };
        if !flow(&mut entry, visit, item)? {
            break;
        }
    }
    Ok(())
}

/// The way from one file in an archive to another.
fn from_to(from: &str, to: &str) -> String {
    let (from, to): (Vec<&str>, Vec<&str>) = (from.split('/').collect(), to.split('/').collect());
    let same = from.iter().zip(&to).take_while(|(one, other)| one == other).count().min(from.len() - 1);
    std::iter::repeat_n("..", from.len() - 1 - same).chain(to[same..].iter().copied()).collect::<Vec<_>>().join("/")
}

fn in_zip<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> Item {
    let raw = entry.name_raw();
    // Most programs here write names as they are and forget to say so.
    let mut name = std::str::from_utf8(raw).map(String::from).or_else(|_| entry.name().map(|name| name.into_owned())).unwrap_or_else(|_| String::from_utf8_lossy(raw).into_owned());
    if !name.contains('/') {
        name = name.replace('\\', "/");
    }
    let exact = entry.extra_data_fields().find_map(|field| match field {
        ExtraField::ExtendedTimestamp(times) => times.mod_time().map(|at| ticks(at as i64)),
        ExtraField::Ntfs(times) => Some(times.mtime()),
        _ => None,
    });
    let shown = || entry.last_modified().and_then(|at| here(at.year(), at.month(), at.day(), at.hour(), at.minute(), at.second()));
    let (folder, rights) = (entry.is_dir(), entry.unix_mode());
    Item { name, folder, size: if folder { 0 } else { entry.size() }, modified: exact.or_else(shown).unwrap_or(0), locked: entry.encrypted(), rights, link: None }
}

/// A moment as the clocks here show it.
pub fn here(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> Option<u64> {
    let time = SYSTEMTIME { wYear: year, wMonth: month as u16, wDay: day as u16, wHour: hour as u16, wMinute: minute as u16, wSecond: second as u16, ..Default::default() };
    kit::hours::at(&time).map(|at| ticks(at as i64 / 1000))
}

fn from_zip(error: zip::result::ZipError) -> Trouble {
    use zip::result::ZipError;
    match error {
        ZipError::InvalidPassword | ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Trouble::Password,
        error => damaged(error),
    }
}

fn each_in_zip(file: File, password: Option<&str>, visit: &mut Visit) -> Result<(), Trouble> {
    let mut zip = ZipArchive::new(BufReader::new(file)).map_err(damaged)?;
    for number in 0..zip.len() {
        let mut item = zip.by_index_raw(number).map(|entry| in_zip(&entry)).map_err(from_zip)?;
        let is_link = item.rights.is_some_and(|rights| rights & KIND == LINK);
        if item.folder {
            if !visit(item, &mut |_| Ok(0))? {
                break;
            }
            continue;
        }
        let secret = password.filter(|_| item.locked).map(str::as_bytes);
        // Whoever only wants to know what there is needs no password for that.
        let mut entry = zip.by_index_with_options(number, ZipReadOptions::new().password(secret)).map_err(from_zip);
        if let (true, Ok(entry)) = (is_link, &mut entry) {
            let mut goal = String::new();
            entry.take(LONGEST).read_to_string(&mut goal).map_err(damaged)?;
            (item.link, item.size) = (Some(goal), 0);
        }
        let mut trouble = entry.as_mut().err().map(|trouble| std::mem::replace(trouble, Trouble::Stopped));
        let goes_on = visit(item, &mut |into| match (&mut entry, trouble.take()) {
            (_, Some(trouble)) => Err(trouble),
            (Ok(entry), _) => entry.read(into).map_err(damaged),
            _ => Err(Trouble::Stopped),
        })?;
        if !goes_on {
            break;
        }
    }
    Ok(())
}

fn in_seven(entry: &ArchiveEntry) -> Item {
    /// Says that the upper half has the rights as Linux keeps them.
    const HAS_RIGHTS: u32 = 0x8000;
    Item {
        name: if entry.name.contains('/') { entry.name.clone() } else { entry.name.replace('\\', "/") },
        folder: entry.is_directory,
        size: entry.size,
        modified: if entry.has_last_modified_date { entry.last_modified_date.into() } else { 0 },
        locked: false,
        rights: (entry.windows_attributes & HAS_RIGHTS != 0).then_some(entry.windows_attributes >> 16),
        link: None,
    }
}

fn from_seven(error: sevenz_rust2::Error) -> Trouble {
    use sevenz_rust2::Error;
    match error {
        Error::PasswordRequired => damaged("Even the names in this archive are locked. Files cannot open such archives yet."),
        Error::MaybeBadPassword(_) => Trouble::Password,
        Error::Io(error, _) | Error::FileOpen(error, _) => Trouble::Disk(error),
        error => damaged(error),
    }
}

fn each_in_seven(file: File, password: Option<&str>, visit: &mut Visit) -> Result<(), Trouble> {
    let mut seven = ArchiveReader::new(file, password.map_or_else(Password::empty, Password::from)).map_err(from_seven)?;
    let locked: std::collections::HashSet<String> = {
        let archive = seven.archive();
        archive.files.iter().enumerate().filter(|(number, _)| archive.is_file_encrypted(*number)).map(|(_, entry)| entry.name.clone()).collect()
    };
    let mut trouble = None;
    let done = seven.for_each_entries_with_decision(|entry, from| {
        let mut item = Item { locked: locked.contains(&entry.name), ..in_seven(entry) };
        let mut look = || {
            if item.rights.is_some_and(|rights| rights & KIND == LINK) {
                let mut goal = String::new();
                from.take(LONGEST).read_to_string(&mut goal).map_err(damaged)?;
                (item.link, item.size) = (Some(goal), 0);
            }
            flow(from, visit, item.clone())
        };
        Ok(match look() {
            Ok(true) => EntryDecision::Continue,
            Ok(false) => EntryDecision::Stop,
            Err(why) => {
                trouble = Some(why);
                EntryDecision::Stop
            }
        })
    });
    let is_locked = !locked.is_empty();
    match trouble {
        // With the wrong password what comes out is only noise.
        Some(Trouble::Damaged(_)) if is_locked => Err(Trouble::Password),
        Some(trouble) => Err(trouble),
        None => done.map_err(|error| if is_locked { Trouble::Password } else { from_seven(error) }),
    }
}

fn each_in_cabinet(file: File, visit: &mut Visit) -> Result<(), Trouble> {
    let mut cabinet = cab::Cabinet::new(file).map_err(damaged)?;
    let all: Vec<(String, Item)> = cabinet.folder_entries().flat_map(|folder| folder.file_entries().map(|entry| {
        let at = entry.datetime().and_then(|at| here(at.year() as u16, at.month() as u8, at.day(), at.hour(), at.minute(), at.second()));
        (entry.name().to_string(), Item { name: entry.name().replace('\\', "/"), size: entry.uncompressed_size() as u64, modified: at.unwrap_or(0), ..Item::default() })
    }).collect::<Vec<_>>()).collect();
    for (name, item) in all {
        if !flow(&mut cabinet.read_file(&name).map_err(damaged)?, visit, item)? {
            break;
        }
    }
    Ok(())
}

/// A name from an archive that stays below the folder it is unpacked to.
pub fn harmless(name: &str) -> String {
    name.split('/').filter(|part| !matches!(*part, "" | "." | "..")).map(|part| part.replace('\0', "_")).collect::<Vec<_>>().join("/")
}

/// What comes with the files of an archive besides what is in them.
#[derive(Default)]
pub struct Extras {
    links: Vec<(PathBuf, String)>,
}

impl Extras {
    pub fn of(_: &Path) -> Self {
        Self::default()
    }

    /// Links are only made at the end, so that nothing is ever written through one.
    pub fn is_link(&mut self, file: &Path, item: &Item) -> bool {
        self.links.extend(item.link.clone().map(|goal| (file.to_path_buf(), goal)));
        item.link.is_some()
    }

    pub fn done(&mut self, file: &Path, item: &Item) {
        if let Some(rights) = item.rights.filter(|rights| rights & 0o777 != 0) {
            // Whoever unpacks something can always read and change it.
            let _ = std::fs::set_permissions(file, Permissions::from_mode(rights & 0o777 | 0o600));
        }
    }

    pub fn end(self, into: &Path) {
        for (place, goal) in self.links.into_iter().filter(|(place, goal)| stays_inside(into, place, goal)) {
            let _ = std::fs::remove_file(&place);
            let _ = std::os::unix::fs::symlink(goal, place);
        }
    }
}

/// Whether a link leads to something below the folder. It may only go up at its beginning: once it has gone through
/// another link nobody knows where up is.
fn stays_inside(folder: &Path, link: &Path, goal: &str) -> bool {
    let Some(mut room) = link.parent().and_then(|above| above.strip_prefix(folder).ok()).map(|way| way.components().count()) else { return false };
    let mut has_gone_down = false;
    !goal.is_empty() && Path::new(goal).components().all(|part| match part {
        Component::CurDir => true,
        Component::Normal(_) => {
            has_gone_down = true;
            true
        }
        Component::ParentDir if room > 0 && !has_gone_down => {
            room -= 1;
            true
        }
        _ => false,
    })
}

pub enum Writer {
    Zip(Box<ZipWriter<BufWriter<File>>>, Option<String>),
    Seven(Box<ArchiveWriter<File>>, Vec<(ArchiveEntry, Vec<u8>)>),
    Tar(Box<tar::Builder<GzEncoder<BufWriter<File>>>>),
}

/// Files up to this size are made smaller together, which works far better than one by one.
const SMALL: u64 = 4 << 20;
/// How much of them is kept in memory until then.
const TOGETHER: usize = 48 << 20;

fn rights_of(about: &Metadata) -> u32 {
    about.mode() & 0o777
}

/// How a zip keeps what there is to know about a file.
fn kept<'a>(about: &Metadata, password: Option<&'a str>) -> Result<FullFileOptions<'a, 'static>, Trouble> {
    const LARGE: u64 = u32::MAX as u64 - (64 << 20);
    let shown = kit::hours::local(about.mtime().max(0) as u64 * 1000);
    let shown = zip::DateTime::from_date_and_time(shown.wYear, shown.wMonth as u8, shown.wDay as u8, shown.wHour as u8, shown.wMinute as u8, shown.wSecond as u8).unwrap_or_default();
    let options = FullFileOptions::default().compression_method(CompressionMethod::Deflated).unix_permissions(rights_of(about)).last_modified_time(shown).large_file(about.len() > LARGE);
    let options = options.with_extended_timestamp(u32::try_from(about.mtime()).ok(), None, None).map_err(damaged)?;
    Ok(match password {
        Some(password) => options.with_aes_encryption(AesMode::Aes256, password),
        None => options,
    })
}

fn for_seven(name: &str, about: &Metadata, kind: u32) -> ArchiveEntry {
    const HAS_RIGHTS: u32 = 0x8000;
    const FOLDER: u32 = 0x10;
    let entry = if about.is_dir() { ArchiveEntry::new_directory(name) } else { ArchiveEntry::new_file(name) };
    let attributes = (kind | rights_of(about)) << 16 | HAS_RIGHTS | if about.is_dir() { FOLDER } else { 0 };
    ArchiveEntry { has_last_modified_date: true, last_modified_date: NtTime::new(changed(about)), has_windows_attributes: true, windows_attributes: attributes, ..entry }
}

impl Writer {
    pub fn create(file: &Path, kind: Kind, password: Option<&str>) -> Result<Self, Trouble> {
        Ok(match kind {
            Kind::Zip => Self::Zip(Box::new(ZipWriter::new(BufWriter::new(File::create(file)?))), password.map(String::from)),
            Kind::Seven => Self::Seven(Box::new(ArchiveWriter::new(File::create(file)?).map_err(damaged)?), Vec::new()),
            Kind::Tar => {
                let mut tar = tar::Builder::new(GzEncoder::new(BufWriter::new(File::create(file)?), flate2::Compression::default()));
                tar.follow_symlinks(false);
                Self::Tar(Box::new(tar))
            }
        })
    }

    pub fn folder(&mut self, name: &str, about: &Metadata) -> Result<(), Trouble> {
        match self {
            Self::Zip(zip, _) => zip.add_directory(name, kept(about, None)?).map_err(damaged),
            Self::Seven(seven, _) => seven.push_archive_entry(for_seven(name, about, 0o040_000), None::<&[u8]>).map(drop).map_err(damaged),
            Self::Tar(tar) => Ok(tar.append_data(&mut head(about), format!("{name}/"), std::io::empty())?),
        }
    }

    pub fn link(&mut self, path: &Path, name: &str, about: &Metadata) -> Result<(), Trouble> {
        let goal = std::fs::read_link(path)?;
        match self {
            Self::Zip(zip, _) => zip.add_symlink(name, goal.to_string_lossy(), kept(about, None)?).map_err(damaged),
            Self::Seven(seven, _) => seven.push_archive_entry(for_seven(name, about, LINK), Some(goal.to_string_lossy().as_bytes())).map(drop).map_err(damaged),
            Self::Tar(tar) => Ok(tar.append_link(&mut head(about), name, goal)?),
        }
    }

    pub fn file(&mut self, name: &str, about: &Metadata, from: &mut dyn Read) -> Result<(), Trouble> {
        match self {
            Self::Zip(zip, password) => {
                zip.start_file(name, kept(about, password.as_deref())?).map_err(damaged)?;
                std::io::copy(from, zip).map(drop)?;
            }
            Self::Seven(seven, waiting) => {
                let entry = for_seven(name, about, 0o100_000);
                if about.len() > SMALL {
                    seven.push_archive_entry(entry, Some(from)).map_err(damaged)?;
                    return Ok(());
                }
                let mut bytes = Vec::with_capacity(about.len() as usize);
                from.read_to_end(&mut bytes)?;
                waiting.push((entry, bytes));
                if waiting.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() > TOGETHER {
                    push(seven, std::mem::take(waiting))?;
                }
            }
            // It says beforehand how long the file is, so that is how much has to come, even if it grows meanwhile.
            Self::Tar(tar) => tar.append_data(&mut head(about), name, from.take(about.len()).chain(std::io::repeat(0)).take(about.len()))?,
        }
        Ok(())
    }

    pub fn end(self) -> Result<(), Trouble> {
        match self {
            Self::Zip(zip, _) => zip.finish().map_err(damaged)?.flush()?,
            Self::Seven(mut seven, waiting) => {
                push(&mut seven, waiting)?;
                seven.finish()?;
            }
            Self::Tar(tar) => tar.into_inner()?.finish()?.flush()?,
        }
        Ok(())
    }
}

fn push(seven: &mut ArchiveWriter<File>, files: Vec<(ArchiveEntry, Vec<u8>)>) -> Result<(), Trouble> {
    // Those with nothing in them take no part in that.
    let (empty, full): (Vec<_>, Vec<_>) = files.into_iter().partition(|(_, bytes)| bytes.is_empty());
    for (entry, _) in empty {
        seven.push_archive_entry(entry, None::<&[u8]>).map_err(damaged)?;
    }
    if !full.is_empty() {
        let (entries, readers) = full.into_iter().map(|(entry, bytes)| (entry, SourceReader::new(Cursor::new(bytes)))).unzip();
        seven.push_archive_entries(entries, readers).map_err(damaged)?;
    }
    Ok(())
}

/// Nobody else has to know who made it.
fn head(about: &Metadata) -> tar::Header {
    let mut head = tar::Header::new_gnu();
    head.set_metadata(about);
    head.set_mode(rights_of(about));
    head.set_uid(0);
    head.set_gid(0);
    head
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_links_stay_below_their_folder() {
        assert_eq!((harmless("/etc/passwd"), harmless("../../a/./b//c"), harmless("..")), ("etc/passwd".into(), "a/b/c".into(), String::new()));
        let stays = |link: &str, goal: &str| stays_inside("/to".as_ref(), Path::new(link), goal);
        assert!(stays("/to/a", "b") && stays("/to/x/a", "../b") && stays("/to/x/y/a", "./../../b/c"));
        assert!(!stays("/to/a", "../b") && !stays("/to/x/a", "../../b") && !stays("/to/a", "/etc") && !stays("/to/x/a", "b/../../c") && !stays("/to/a", ""));
        assert_eq!((from_to("a/b/c", "a/x"), from_to("a", "b"), from_to("a/b", "c/d/e")), ("../x".into(), "b".into(), "../c/d/e".into()));
    }

    #[test]
    fn rights_and_links_come_along() {
        let folder = std::env::temp_dir().join(format!("kfiles library {}", std::process::id()));
        std::fs::create_dir_all(folder.join("in/deep")).unwrap();
        std::fs::write(folder.join("in/run"), "#!/bin/sh\n").unwrap();
        std::fs::write(folder.join("in/empty"), "").unwrap();
        std::fs::set_permissions(folder.join("in/run"), Permissions::from_mode(0o755)).unwrap();
        for (link, goal) in [("in/deep/up", "../run"), ("in/out", "/etc/passwd")] {
            std::os::unix::fs::symlink(goal, folder.join(link)).unwrap();
        }
        for kind in [Kind::Zip, Kind::Seven, Kind::Tar] {
            let made = crate::archive::pack(&[folder.join("in")], kind, None).unwrap();
            let to = folder.join(kind.ending());
            std::fs::create_dir_all(&to).unwrap();
            assert!(crate::archive::unpack(&made, "", &[], &to), "{kind:?}");
            assert_eq!(to.join("in/run").metadata().unwrap().mode() & 0o777, 0o755, "{kind:?}");
            assert_eq!(std::fs::read_link(to.join("in/deep/up")).unwrap(), Path::new("../run"), "{kind:?}");
            assert!(to.join("in/out").symlink_metadata().is_err() && to.join("in/empty").metadata().unwrap().len() == 0, "{kind:?}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
