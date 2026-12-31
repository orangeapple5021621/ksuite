//! Looks into archives, unpacks and makes them, with the library that Windows' own `tar` is built on.

use crate::folder::Entry;
use crate::plan;
use crate::progress::Progress;
use kit::Dialog;
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows::core::{w, PCSTR};
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

/// Those that Files opens itself. The last ones hold a single file.
const ENDINGS: [&str; 13] = ["zip", "7z", "rar", "tar", "tgz", "tbz2", "txz", "cab", "gz", "bz2", "xz", "zst", "lzma"];
const SINGLE: usize = 8;
/// These have a program that they are meant for.
const OTHERS: [&str; 4] = ["iso", "jar", "cbz", "cbr"];
/// The seconds between the first day of Windows' calendar and that of everybody else.
const EPOCH: u64 = 11_644_473_600;
const PIECE: usize = 256 * 1024;
/// How many archives stay in mind.
const KNOWN: usize = 4;

const FINE: c_int = 0;
const END: c_int = 1;
const WARNING: c_int = -20;
const FOLDER: u16 = 0o040000;
const FILE: u16 = 0o100000;
const KIND: u16 = 0o170000;

type Handle = *mut c_void;

macro_rules! library {
    ($($name:ident($($given:ty),*) -> $back:ty;)*) => {
        struct Library {
            $($name: unsafe extern "C" fn($($given),*) -> $back,)*
        }

        impl Library {
            fn load() -> Option<Self> {
                unsafe {
                    let library = LoadLibraryExW(w!("archiveint.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                    Some(Self { $($name: std::mem::transmute(GetProcAddress(library, PCSTR(concat!("archive_", stringify!($name), "\0").as_ptr()))?),)* })
                }
            }
        }
    };
}

library! {
    read_new() -> Handle;
    read_support_filter_all(Handle) -> c_int;
    read_support_format_all(Handle) -> c_int;
    read_support_format_raw(Handle) -> c_int;
    read_add_passphrase(Handle, *const c_char) -> c_int;
    read_open_filename_w(Handle, *const u16, usize) -> c_int;
    read_next_header(Handle, *mut Handle) -> c_int;
    read_data(Handle, *mut u8, usize) -> isize;
    read_free(Handle) -> c_int;
    error_string(Handle) -> *const c_char;
    entry_pathname_w(Handle) -> *const u16;
    entry_pathname(Handle) -> *const c_char;
    entry_filetype(Handle) -> u16;
    entry_size(Handle) -> i64;
    entry_mtime(Handle) -> i64;
    entry_is_encrypted(Handle) -> c_int;
    entry_new() -> Handle;
    entry_clear(Handle) -> Handle;
    entry_free(Handle) -> ();
    entry_copy_pathname_w(Handle, *const u16) -> ();
    entry_set_filetype(Handle, u32) -> ();
    entry_set_perm(Handle, c_int) -> ();
    entry_set_size(Handle, i64) -> ();
    entry_set_mtime(Handle, i64, i32) -> ();
    write_new() -> Handle;
    write_set_format_zip(Handle) -> c_int;
    write_set_format_7zip(Handle) -> c_int;
    write_set_format_pax_restricted(Handle) -> c_int;
    write_add_filter_gzip(Handle) -> c_int;
    write_set_options(Handle, *const c_char) -> c_int;
    write_set_passphrase(Handle, *const c_char) -> c_int;
    write_open_filename_w(Handle, *const u16) -> c_int;
    write_header(Handle, Handle) -> c_int;
    write_data(Handle, *const c_void, usize) -> isize;
    write_close(Handle) -> c_int;
    write_free(Handle) -> c_int;
}

static LIBRARY: LazyLock<Option<Library>> = LazyLock::new(Library::load);

fn library() -> Result<&'static Library, Trouble> {
    LIBRARY.as_ref().ok_or_else(|| Trouble::Damaged("Windows' library for archives is missing".into()))
}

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
#[derive(Clone, Debug, PartialEq)]
struct Item {
    name: String,
    folder: bool,
    size: u64,
    /// As Windows counts.
    modified: u64,
    locked: bool,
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
    is_among(file, &ENDINGS)
}

/// Whether it can be looked into.
pub fn knows(file: &Path) -> bool {
    opens(file) || is_among(file, &OTHERS)
}

/// Holds one file only, without a name of its own.
fn is_single(file: &Path) -> bool {
    let name = file.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ending = name.rsplit('.').next().unwrap_or_default();
    ENDINGS[SINGLE..].contains(&ending) && !name.trim_end_matches(ending).ends_with(".tar.")
}

/// The archive that a path leads into, and the way from there, which is empty at its top.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let archive = path.ancestors().find(|part| knows(part) && part.is_file())?;
    Some((archive.into(), path.strip_prefix(archive).ok()?.to_string_lossy().into_owned()))
}

struct Reader {
    library: &'static Library,
    archive: Handle,
}

impl Reader {
    fn open(file: &Path, password: Option<&str>) -> Result<Self, Trouble> {
        let library = library()?;
        let wide = wide(file);
        unsafe {
            let reader = Self { library, archive: (library.read_new)() };
            (library.read_support_filter_all)(reader.archive);
            (library.read_support_format_all)(reader.archive);
            if is_single(file) {
                (library.read_support_format_raw)(reader.archive);
            }
            if let Some(password) = password.and_then(|password| CString::new(password).ok()) {
                (library.read_add_passphrase)(reader.archive, password.as_ptr());
            }
            match (library.read_open_filename_w)(reader.archive, wide.as_ptr(), PIECE) {
                WARNING.. => Ok(reader),
                _ => Err(reader.trouble()),
            }
        }
    }

    fn trouble(&self) -> Trouble {
        let text = unsafe { said(self.library, self.archive) };
        let lower = text.to_lowercase();
        match () {
            _ if lower.contains("passphrase") => Trouble::Password,
            _ if lower.contains("encrypt") => Trouble::Damaged("This archive is locked in a way that only the program it was made with can open".into()),
            _ => Trouble::Damaged(text),
        }
    }

    fn next(&mut self) -> Result<Option<Header>, Trouble> {
        let mut entry = std::ptr::null_mut();
        match unsafe { (self.library.read_next_header)(self.archive, &mut entry) } {
            END => Ok(None),
            WARNING..=FINE => Ok(Some(Header { library: self.library, entry })),
            _ => Err(self.trouble()),
        }
    }

    /// Returns how much came, which is nothing at the end.
    fn read(&mut self, into: &mut [u8]) -> Result<usize, Trouble> {
        let came = unsafe { (self.library.read_data)(self.archive, into.as_mut_ptr(), into.len()) };
        usize::try_from(came).or_else(|_| if came as c_int == WARNING { Ok(0) } else { Err(self.trouble()) })
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { (self.library.read_free)(self.archive) };
    }
}

struct Header {
    library: &'static Library,
    entry: Handle,
}

impl Header {
    fn item(&self, file: &Path) -> Option<Item> {
        let kind = unsafe { (self.library.entry_filetype)(self.entry) } & KIND;
        // Links could lead anywhere.
        if kind != FOLDER && kind != FILE {
            return None;
        }
        let name = if is_single(file) { file.file_stem()?.to_string_lossy().into_owned() } else { harmless(&self.name()?) };
        let modified = unsafe { (self.library.entry_mtime)(self.entry) };
        Some(Item {
            folder: kind == FOLDER,
            size: unsafe { (self.library.entry_size)(self.entry) }.max(0) as u64,
            modified: if modified > 0 { (modified as u64 + EPOCH) * 10_000_000 } else { 0 },
            locked: unsafe { (self.library.entry_is_encrypted)(self.entry) } != 0,
            name,
        })
        .filter(|item| !item.name.is_empty())
    }

    fn name(&self) -> Option<String> {
        unsafe {
            let wide = (self.library.entry_pathname_w)(self.entry);
            if !wide.is_null() {
                return windows::core::PCWSTR(wide).to_string().ok();
            }
            // Old programs wrote names the way DOS did.
            let bytes = (self.library.entry_pathname)(self.entry);
            (!bytes.is_null()).then(|| from_dos(CStr::from_ptr(bytes).to_bytes()))
        }
    }
}

fn from_dos(bytes: &[u8]) -> String {
    let mut units = vec![0; bytes.len()];
    let count = unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut units)) };
    String::from_utf16_lossy(&units[..count.max(0) as usize])
}

unsafe fn said(library: &Library, archive: Handle) -> String {
    let text = (library.error_string)(archive);
    if text.is_null() { "The archive is damaged".into() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// A name from an archive that stays below the folder it is unpacked to, and that Windows allows.
fn harmless(name: &str) -> String {
    let part = |part: &str| {
        let clean: String = part.chars().map(|letter| if letter < ' ' || "<>:\"|?*".contains(letter) { '_' } else { letter }).collect();
        let clean = clean.trim_end_matches(['.', ' ']);
        let stem = clean.split('.').next().unwrap_or_default().to_uppercase();
        let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|last: char| last.is_ascii_digit());
        if is_device { format!("_{clean}") } else { clean.to_string() }
    };
    name.split(['/', '\\']).filter(|part| !matches!(*part, "" | "." | "..")).map(part).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\\")
}

impl Contents {
    pub fn of(file: &Path) -> Result<Arc<Self>, Trouble> {
        static ALL: Mutex<Vec<Arc<Contents>>> = Mutex::new(Vec::new());
        let about = std::fs::metadata(file)?;
        let stamp = (about.len(), about.last_write_time());
        if let Some(there) = ALL.lock().unwrap().iter().find(|there| there.file == file && there.stamp == stamp) {
            return Ok(there.clone());
        }
        let mut reader = Reader::open(file, None)?;
        let mut items: Vec<Item> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        while let Some(header) = reader.next()? {
            let Some(item) = header.item(file) else { continue };
            // A name that comes twice means the last one.
            match at.get(&item.name.to_lowercase()) {
                Some(at) => items[*at] = item,
                None => {
                    at.insert(item.name.to_lowercase(), items.len());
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
        self.items.iter().any(|item| !item.folder && item.name.eq_ignore_ascii_case(inside))
    }

    /// What lies in one of its folders.
    fn list(&self, inside: &str) -> Option<Vec<Entry>> {
        let mut all: Vec<Entry> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut is_there = inside.is_empty();
        for item in &self.items {
            let Some(rest) = below(&item.name, inside) else { continue };
            is_there = true;
            let Some(name) = rest.split('\\').next().filter(|name| !name.is_empty()) else { continue };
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
            match at.get(&name.to_lowercase()) {
                Some(at) if is_itself || all[*at].modified < entry.modified => all[*at] = entry,
                Some(_) => {}
                None => {
                    at.insert(name.to_lowercase(), all.len());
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
            let ends = rest.match_indices('\\').map(|(at, _)| at).chain([rest.len()]);
            for end in ends {
                let (way, is_itself) = (&rest[..end], end == rest.len());
                let Some((within, name)) = way.rsplit_once('\\').filter(|(_, name)| name.to_lowercase().contains(text)) else { continue };
                let folder = item.folder || !is_itself;
                if !folder || folders.insert(way.to_lowercase()) {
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
        let read = || -> Result<(), Trouble> {
            let mut reader = Reader::open(&self.file, Some(password))?;
            while let Some(header) = reader.next()? {
                if header.item(&self.file).is_some_and(|own| own.name == item.name) {
                    // Only at the end is it certain.
                    let mut piece = vec![0; PIECE];
                    while reader.read(&mut piece)? > 0 {}
                    break;
                }
            }
            Ok(())
        };
        !password.is_empty() && read().is_ok()
    }

    /// Unpacks what `picks` names, or everything, without the way that leads to `base`.
    fn unpack(&self, picks: &[String], base: &str, into: &Path, progress: &Progress) -> Result<(), Trouble> {
        let is_picked = |name: &str| picks.is_empty() || picks.iter().any(|pick| below(name, pick).is_some());
        progress.expect(self.items.iter().filter(|item| is_picked(&item.name)).map(|item| item.size).sum());
        // Files from the internet stay marked as such, so Windows keeps asking before it runs them.
        let mark = std::fs::read(format!("{}:Zone.Identifier", self.file.display())).ok();
        let mut reader = Reader::open(&self.file, self.password.lock().unwrap().as_deref())?;
        let mut piece = vec![0; PIECE];
        while let Some(header) = reader.next()? {
            let Some(item) = header.item(&self.file).filter(|item| is_picked(&item.name)) else { continue };
            let Some(way) = below(&item.name, base).filter(|way| !way.is_empty()) else { continue };
            let to = into.join(way);
            if item.folder {
                std::fs::create_dir_all(&to)?;
                continue;
            }
            progress.name(way);
            std::fs::create_dir_all(to.parent().unwrap_or(into))?;
            let mut file = File::create(&to)?;
            loop {
                let came = reader.read(&mut piece)?;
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
            if let Some(when) = (item.modified / 10_000_000).checked_sub(EPOCH).filter(|when| *when > 0) {
                let _ = file.set_modified(UNIX_EPOCH + Duration::from_secs(when));
            }
            drop(file);
            if let Some(mark) = &mark {
                let _ = std::fs::write(format!("{}:Zone.Identifier", to.display()), mark);
            }
        }
        Ok(())
    }
}

/// The rest of the way from a folder in the archive; empty for the folder itself.
fn below<'a>(name: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(name);
    }
    let start = name.get(..folder.len()).filter(|start| start.to_lowercase() == folder.to_lowercase())?;
    let rest = &name[start.len()..];
    if rest.is_empty() { Some(rest) } else { rest.strip_prefix('\\') }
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
        let way = |name: &String| if inside.is_empty() { name.clone() } else { format!("{inside}\\{name}") };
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

struct Writer {
    library: &'static Library,
    archive: Handle,
    entry: Handle,
}

impl Writer {
    fn create(file: &Path, kind: Kind, password: Option<&str>) -> Result<Self, Trouble> {
        let library = library()?;
        let wide = wide(file);
        unsafe {
            let writer = Self { library, archive: (library.write_new)(), entry: (library.entry_new)() };
            let archive = writer.archive;
            match kind {
                Kind::Zip => (library.write_set_format_zip)(archive),
                Kind::Seven => (library.write_set_format_7zip)(archive),
                Kind::Tar => (library.write_set_format_pax_restricted)(archive).min((library.write_add_filter_gzip)(archive)),
            };
            if kind == Kind::Zip {
                (library.write_set_options)(archive, c"hdrcharset=UTF-8".as_ptr());
            }
            if let Some(password) = password.and_then(|password| CString::new(password).ok()) {
                writer.check((library.write_set_options)(archive, c"zip:encryption=aes256".as_ptr()))?;
                writer.check((library.write_set_passphrase)(archive, password.as_ptr()))?;
            }
            writer.check((library.write_open_filename_w)(archive, wide.as_ptr()))?;
            Ok(writer)
        }
    }

    fn check(&self, result: c_int) -> Result<(), Trouble> {
        if result >= WARNING { Ok(()) } else { Err(Trouble::Damaged(unsafe { said(self.library, self.archive) })) }
    }

    fn begin(&mut self, name: &str, about: &std::fs::Metadata) -> Result<(), Trouble> {
        let name = wide(Path::new(&name.replace('\\', "/")));
        let (kind, rights) = if about.is_dir() { (FOLDER, 0o755) } else { (FILE, 0o644) };
        let modified = (about.last_write_time() / 10_000_000).saturating_sub(EPOCH) as i64;
        let library = self.library;
        unsafe {
            (library.entry_clear)(self.entry);
            (library.entry_copy_pathname_w)(self.entry, name.as_ptr());
            (library.entry_set_filetype)(self.entry, kind as u32);
            (library.entry_set_perm)(self.entry, rights);
            (library.entry_set_size)(self.entry, if about.is_dir() { 0 } else { about.len() as i64 });
            (library.entry_set_mtime)(self.entry, modified, 0);
            self.check((library.write_header)(self.archive, self.entry))
        }
    }

    fn write(&mut self, piece: &[u8]) -> Result<(), Trouble> {
        let went = unsafe { (self.library.write_data)(self.archive, piece.as_ptr().cast(), piece.len()) };
        self.check(if went < 0 { went as c_int } else { FINE })
    }

    fn end(self) -> Result<(), Trouble> {
        self.check(unsafe { (self.library.write_close)(self.archive) })
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        unsafe {
            (self.library.entry_free)(self.entry);
            (self.library.write_free)(self.archive);
        }
    }
}

/// Every file and folder below these, with the name it gets in the archive.
fn gathered(files: &[PathBuf]) -> Vec<(PathBuf, String, std::fs::Metadata)> {
    let mut all = Vec::new();
    let mut left: Vec<(PathBuf, String)> = files.iter().rev().filter_map(|file| Some((file.clone(), file.file_name()?.to_string_lossy().into_owned()))).collect();
    while let Some((path, name)) = left.pop() {
        // Links are left out, as they can lead round in circles.
        let Some(about) = std::fs::symlink_metadata(&path).ok().filter(|about| !about.is_symlink()) else { continue };
        if about.is_dir() {
            let inside = std::fs::read_dir(&path).into_iter().flatten().flatten();
            left.extend(inside.map(|file| (file.path(), format!("{name}\\{}", file.file_name().to_string_lossy()))));
        }
        all.push((path, name, about));
    }
    all
}

fn fill(archive: &Path, files: &[PathBuf], kind: Kind, password: Option<&str>, progress: &Progress) -> Result<(), Trouble> {
    let all = gathered(files);
    progress.expect(all.iter().filter(|(.., about)| about.is_file()).map(|(.., about)| about.len()).sum());
    let mut writer = Writer::create(archive, kind, password)?;
    let mut piece = vec![0; PIECE];
    for (path, name, about) in &all {
        if about.is_dir() {
            writer.begin(name, about)?;
            continue;
        }
        progress.name(name);
        let mut file = File::open(path)?;
        writer.begin(name, &file.metadata()?)?;
        loop {
            let came = file.read(&mut piece)?;
            if came == 0 {
                break;
            }
            writer.write(&piece[..came])?;
            if !progress.add(came as u64) {
                return Err(Trouble::Stopped);
            }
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
            std::fs::create_dir_all(folder.join("in\\deep\\er")).unwrap();
            for (file, text) in [("in\\a.txt", "first"), ("in\\deep\\Zoë ☂.txt", "second"), ("in\\deep\\er\\b.txt", "third")] {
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
            assert_eq!(names(&read(&made, "in\\deep").unwrap()), [("Zoë ☂.txt".into(), false), ("er".into(), true)], "{kind:?}");
            assert_eq!(read(&made, "in\\a.txt").unwrap_err().kind(), ErrorKind::NotFound);
            assert_eq!(names(&find(&made, "", "B.t")), [("b.txt".into(), false)]);
            assert_eq!(only_folder(&made, ""), Some("in".into()));
            assert_eq!(split(&made.join("in\\deep")), Some((made.clone(), "in\\deep".into())));
            let to = place.0.join(kind.ending());
            assert!(unpack(&made, "in\\deep", &["er".into()], &to) && unpack(&made, "in", &["deep\\Zoë ☂.txt".into()], &to));
            assert_eq!(std::fs::read_to_string(to.join("er\\b.txt")).unwrap(), "third");
            assert_eq!(std::fs::read_to_string(to.join("deep\\Zoë ☂.txt")).unwrap(), "second");
            assert!(!to.join("a.txt").exists() && !to.join("er\\a.txt").exists());
            let age = |file: PathBuf| file.metadata().unwrap().modified().unwrap();
            assert!(age(place.0.join("in\\deep\\er\\b.txt")).duration_since(age(to.join("er\\b.txt"))).unwrap_or_default() < Duration::from_secs(3));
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
        assert_eq!(std::fs::read_to_string(place.0.join("out\\in\\a.txt")).unwrap(), "first");
    }

    #[test]
    fn a_single_file_gets_its_name_from_outside() {
        assert!(is_single(Path::new("log.txt.gz")) && !is_single(Path::new("all.tar.gz")) && !is_single(Path::new("all.zip")));
    }

    #[test]
    fn names_stay_below_the_folder() {
        assert_eq!(harmless("../../Windows/evil.exe"), "Windows\\evil.exe");
        assert_eq!(harmless("C:\\a/b?.txt"), "C_\\a\\b_.txt");
        assert_eq!(harmless("/con.txt/nul/com1/comma. "), "_con.txt\\_nul\\_com1\\comma");
        assert_eq!((below("a\\b\\c", "A\\b"), below("ab", "a"), below("a", "a")), (Some("c"), None, Some("")));
    }

    #[test]
    fn what_is_no_archive_says_so() {
        let place = Folder::new("broken");
        let file = place.0.join("broken.zip");
        std::fs::write(&file, "this is no archive at all").unwrap();
        assert!(read(&file, "").is_err());
    }
}
