//! The databases of browsers, read and written with the SQLite that comes with Windows.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::io::{Error, Result};
use std::path::Path;
use std::ptr::{null, null_mut};

const READ: c_int = 1;
/// Reading is part of it.
const WRITE: c_int = 2;
/// Names of files may carry wishes of their own, such as not to be locked.
const NAMES_ARE_ADDRESSES: c_int = 0x40;
const ROW: c_int = 100;
const DONE: c_int = 101;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(name: *const c_char, store: *mut *mut c_void, how: c_int, disk: *const c_char) -> c_int;
    fn sqlite3_close(store: *mut c_void) -> c_int;
    fn sqlite3_exec(store: *mut c_void, words: *const c_char, told: *const c_void, with: *mut c_void, trouble: *mut *mut c_char) -> c_int;
    fn sqlite3_prepare_v2(store: *mut c_void, words: *const c_char, length: c_int, question: *mut *mut c_void, rest: *mut *const c_char) -> c_int;
    fn sqlite3_step(question: *mut c_void) -> c_int;
    fn sqlite3_column_count(question: *mut c_void) -> c_int;
    fn sqlite3_column_text(question: *mut c_void, column: c_int) -> *const c_char;
    fn sqlite3_finalize(question: *mut c_void) -> c_int;
    fn sqlite3_errmsg(store: *mut c_void) -> *const c_char;
    fn sqlite3_changes(store: *mut c_void) -> c_int;
}

pub struct Store(*mut c_void);

impl Drop for Store {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}

/// `text` as a value within a question.
pub fn value(text: &str) -> String {
    format!("'{}'", text.replace('\0', "").replace('\'', "''"))
}

/// A file as it is right now. Its owner isn't disturbed, and may even be using it.
pub fn untouched(file: &Path) -> String {
    let path = file.to_string_lossy().replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    format!("file:///{path}?immutable=1")
}

impl Store {
    pub fn read(file: &Path) -> Result<Self> {
        Self::open(&untouched(file), READ)
    }

    pub fn change(file: &Path) -> Result<Self> {
        Self::open(&file.to_string_lossy(), WRITE)
    }

    fn open(name: &str, how: c_int) -> Result<Self> {
        let (name, mut store) = (CString::new(name)?, null_mut());
        let status = unsafe { sqlite3_open_v2(name.as_ptr(), &mut store, how | NAMES_ARE_ADDRESSES, null()) };
        let store = Self(store);
        store.check(status == 0)?;
        Ok(store)
    }

    fn check(&self, is_fine: bool) -> Result<()> {
        if is_fine {
            return Ok(());
        }
        let trouble = unsafe { sqlite3_errmsg(self.0) };
        Err(Error::other(if trouble.is_null() { "the database can't be read".into() } else { unsafe { CStr::from_ptr(trouble) }.to_string_lossy() }))
    }

    /// Carries out all of `words`, and tells how many rows the last of them changed.
    pub fn run(&self, words: &str) -> Result<usize> {
        let words = CString::new(words)?;
        self.check(unsafe { sqlite3_exec(self.0, words.as_ptr(), null(), null_mut(), null_mut()) } == 0)?;
        Ok(unsafe { sqlite3_changes(self.0) } as usize)
    }

    /// Everything or nothing.
    pub fn together(&self, work: impl FnOnce() -> Result<usize>) -> Result<usize> {
        self.run("BEGIN IMMEDIATE")?;
        let done = work().and_then(|count| self.run("COMMIT").map(|_| count));
        if done.is_err() {
            let _ = self.run("ROLLBACK");
        }
        done
    }

    pub fn rows(&self, question: &str) -> Result<Vec<Vec<String>>> {
        let (words, mut asked, mut rows) = (CString::new(question)?, null_mut(), Vec::new());
        unsafe {
            self.check(sqlite3_prepare_v2(self.0, words.as_ptr(), -1, &mut asked, null_mut()) == 0)?;
            let columns = sqlite3_column_count(asked);
            let end = loop {
                match sqlite3_step(asked) {
                    ROW => rows.push((0..columns).map(|column| sqlite3_column_text(asked, column)).map(|text| if text.is_null() { String::new() } else { CStr::from_ptr(text).to_string_lossy().into_owned() }).collect()),
                    end => break end,
                }
            };
            let is_done = self.check(end == DONE);
            sqlite3_finalize(asked);
            is_done.map(|()| rows)
        }
    }

    pub fn number(&self, question: &str) -> Result<usize> {
        Ok(self.rows(question)?.first().and_then(|row| row.first()?.parse().ok()).unwrap_or(0))
    }
}
