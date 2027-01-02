//! The library for archives that Windows' own `tar` is built on.

use crate::archive::{Flow, Item, Kind, Trouble, PIECE};
use crate::folder::EPOCH;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::fs::Metadata;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::sync::LazyLock;
use windows::core::{w, PCSTR};
use windows::Win32::Globalization::{MultiByteToWideChar, CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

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

/// Whether an archive of this kind can be opened here.
pub fn can(_: &Path) -> bool {
    true
}

fn library() -> Result<&'static Library, Trouble> {
    LIBRARY.as_ref().ok_or_else(|| Trouble::Damaged("Windows' library for archives is missing".into()))
}

struct Reader {
    library: &'static Library,
    archive: Handle,
}

impl Reader {
    fn open(file: &Path, is_single: bool, password: Option<&str>) -> Result<Self, Trouble> {
        let library = library()?;
        let wide = wide(file);
        unsafe {
            let reader = Self { library, archive: (library.read_new)() };
            (library.read_support_filter_all)(reader.archive);
            (library.read_support_format_all)(reader.archive);
            if is_single {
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

    fn next(&mut self) -> Result<Option<Raw>, Trouble> {
        let mut entry = std::ptr::null_mut();
        match unsafe { (self.library.read_next_header)(self.archive, &mut entry) } {
            END => Ok(None),
            WARNING..=FINE => Ok(Some(Raw { library: self.library, entry })),
            _ => Err(self.trouble()),
        }
    }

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

/// What an archive has next.
struct Raw {
    library: &'static Library,
    entry: Handle,
}

impl Raw {
    fn item(&self, is_single: bool) -> Option<Item> {
        let kind = unsafe { (self.library.entry_filetype)(self.entry) } & KIND;
        // Links could lead anywhere.
        if kind != FOLDER && kind != FILE {
            return None;
        }
        let modified = unsafe { (self.library.entry_mtime)(self.entry) };
        Some(Item {
            folder: kind == FOLDER,
            size: unsafe { (self.library.entry_size)(self.entry) }.max(0) as u64,
            modified: if modified > 0 { (modified as u64 + EPOCH) * 10_000_000 } else { 0 },
            locked: unsafe { (self.library.entry_is_encrypted)(self.entry) } != 0,
            name: if is_single { String::new() } else { self.name()? },
            ..Item::default()
        })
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

/// Goes through an archive. `visit` may read each file, and says whether it goes on.
pub fn each(file: &Path, is_single: bool, password: Option<&str>, visit: &mut dyn FnMut(Item, &mut Flow) -> Result<bool, Trouble>) -> Result<(), Trouble> {
    let mut reader = Reader::open(file, is_single, password)?;
    while let Some(raw) = reader.next()? {
        let Some(item) = raw.item(is_single) else { continue };
        if !visit(item, &mut |into| reader.read(into))? {
            break;
        }
    }
    Ok(())
}

pub fn list(file: &Path, is_single: bool) -> Result<Vec<Item>, Trouble> {
    let mut all = Vec::new();
    each(file, is_single, None, &mut |item, _| {
        all.push(item);
        Ok(true)
    })?;
    Ok(all)
}

/// What comes with the files of an archive besides what is in them.
pub struct Extras {
    /// Files from the internet stay marked as such, so Windows keeps asking before it runs them.
    mark: Option<Vec<u8>>,
}

impl Extras {
    pub fn of(archive: &Path) -> Self {
        Self { mark: std::fs::read(format!("{}:Zone.Identifier", archive.display())).ok() }
    }

    /// The library leaves them out.
    pub fn is_link(&mut self, _: &Path, _: &Item) -> bool {
        false
    }

    pub fn done(&mut self, file: &Path, _: &Item) {
        if let Some(mark) = &self.mark {
            let _ = std::fs::write(format!("{}:Zone.Identifier", file.display()), mark);
        }
    }

    pub fn end(self, _: &Path) {}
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
pub fn harmless(name: &str) -> String {
    let part = |part: &str| {
        let clean: String = part.chars().map(|letter| if letter < ' ' || "<>:\"|?*".contains(letter) { '_' } else { letter }).collect();
        let clean = clean.trim_end_matches(['.', ' ']);
        let stem = clean.split('.').next().unwrap_or_default().to_uppercase();
        let is_device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|last: char| last.is_ascii_digit());
        if is_device { format!("_{clean}") } else { clean.to_string() }
    };
    name.split(['/', '\\']).filter(|part| !matches!(*part, "" | "." | "..")).map(part).filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\\")
}

pub struct Writer {
    library: &'static Library,
    archive: Handle,
    entry: Handle,
}

impl Writer {
    pub fn create(file: &Path, kind: Kind, password: Option<&str>) -> Result<Self, Trouble> {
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

    fn begin(&mut self, name: &str, about: &Metadata) -> Result<(), Trouble> {
        let name = wide(Path::new(name));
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

    pub fn folder(&mut self, name: &str, about: &Metadata) -> Result<(), Trouble> {
        self.begin(name, about)
    }

    /// Nobody expects one in an archive from Windows.
    pub fn link(&mut self, _: &Path, _: &str, _: &Metadata) -> Result<(), Trouble> {
        Ok(())
    }

    pub fn file(&mut self, name: &str, about: &Metadata, from: &mut dyn Read) -> Result<(), Trouble> {
        self.begin(name, about)?;
        let mut piece = vec![0; PIECE];
        loop {
            let came = from.read(&mut piece)?;
            if came == 0 {
                return Ok(());
            }
            self.write(&piece[..came])?;
        }
    }

    pub fn end(self) -> Result<(), Trouble> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_below_the_folder() {
        assert_eq!(harmless("../../Windows/evil.exe"), "Windows\\evil.exe");
        assert_eq!(harmless("C:\\a/b?.txt"), "C_\\a\\b_.txt");
        assert_eq!(harmless("/con.txt/nul/com1/comma. "), "_con.txt\\_nul\\_com1\\comma");
    }
}
