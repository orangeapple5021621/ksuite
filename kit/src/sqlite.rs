//! The few calls of the database library in Windows that reading needs. It is only loaded once there is
//! something to read.

use std::ffi::{c_char, c_int, c_void, CString};
use windows::core::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
const READ_ONLY: c_int = 1;
/// Milliseconds to wait while Windows writes.
const PATIENCE: c_int = 60;

type Handle = *mut c_void;

macro_rules! library {
    ($($field:ident: $name:literal fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        struct Library { $($field: unsafe extern "system" fn($($argument),*) $(-> $result)?),* }

        impl Library {
            fn load() -> Option<Self> {
                unsafe {
                    let library = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
                    Some(Self { $($field: std::mem::transmute(GetProcAddress(library, s!($name))?)),* })
                }
            }
        }
    };
}

library! {
    open: "sqlite3_open_v2" fn(*const c_char, *mut Handle, c_int, *const c_char) -> c_int;
    close: "sqlite3_close_v2" fn(Handle) -> c_int;
    wait: "sqlite3_busy_timeout" fn(Handle, c_int) -> c_int;
    prepare: "sqlite3_prepare_v2" fn(Handle, *const c_char, c_int, *mut Handle, *mut *const c_char) -> c_int;
    step: "sqlite3_step" fn(Handle) -> c_int;
    finish: "sqlite3_finalize" fn(Handle) -> c_int;
    number: "sqlite3_column_int64" fn(Handle, c_int) -> i64;
    bytes: "sqlite3_column_blob" fn(Handle, c_int) -> *const u8;
    length: "sqlite3_column_bytes" fn(Handle, c_int) -> c_int;
}

fn library() -> Option<&'static Library> {
    static LIBRARY: std::sync::OnceLock<Option<Library>> = std::sync::OnceLock::new();
    LIBRARY.get_or_init(Library::load).as_ref()
}

pub struct Database {
    library: &'static Library,
    handle: Handle,
}

impl Database {
    pub fn open(path: &str) -> Option<Self> {
        let (library, path) = (library()?, CString::new(path).ok()?);
        let mut handle = std::ptr::null_mut();
        let opened = unsafe { (library.open)(path.as_ptr(), &mut handle, READ_ONLY, std::ptr::null()) };
        // A database that could not be opened still has to be closed.
        let database = Self { library, handle };
        unsafe { (library.wait)(handle, PATIENCE) };
        (opened == OK).then_some(database)
    }

    /// Every row of the answer, or nothing if there was a problem along the way.
    pub fn ask<T>(&self, question: &str, mut read: impl FnMut(&Row) -> T) -> Option<Vec<T>> {
        let question = CString::new(question).ok()?;
        let mut row = Row { library: self.library, statement: std::ptr::null_mut() };
        let mut found = Vec::new();
        unsafe {
            if (self.library.prepare)(self.handle, question.as_ptr(), -1, &mut row.statement, std::ptr::null_mut()) != OK {
                return None;
            }
            loop {
                match (self.library.step)(row.statement) {
                    ROW => found.push(read(&row)),
                    DONE => return Some(found),
                    _ => return None,
                }
            }
        }
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        unsafe { (self.library.close)(self.handle) };
    }
}

pub struct Row {
    library: &'static Library,
    statement: Handle,
}

impl Row {
    pub fn number(&self, column: i32) -> i64 {
        unsafe { (self.library.number)(self.statement, column) }
    }

    pub fn text(&self, column: i32) -> String {
        unsafe {
            let bytes = (self.library.bytes)(self.statement, column);
            let length = (self.library.length)(self.statement, column) as usize;
            if bytes.is_null() { String::new() } else { String::from_utf8_lossy(std::slice::from_raw_parts(bytes, length)).into_owned() }
        }
    }
}

impl Drop for Row {
    fn drop(&mut self) {
        unsafe { (self.library.finish)(self.statement) };
    }
}
