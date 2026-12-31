//! Files with small files and folders in them, as Word had them until 2003 and Outlook still does.

use windows::core::{Result, HSTRING, PWSTR};
use windows::Win32::System::Com::StructuredStorage::{CreateILockBytesOnHGlobal, IStorage, StgOpenStorageOnILockBytes};
use windows::Win32::System::Com::{CoTaskMemFree, STATFLAG_NONAME, STATSTG, STGM, STGM_READ, STGM_SHARE_DENY_WRITE, STGM_SHARE_EXCLUSIVE, STGTY_STORAGE};

const INSIDE: STGM = STGM(STGM_READ.0 | STGM_SHARE_EXCLUSIVE.0);
/// More than that no document has in one piece.
const MOST: u64 = 512 << 20;

pub struct Store(IStorage);

impl Store {
    pub fn is_one(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
    }

    pub fn open(bytes: &[u8]) -> Result<Self> {
        unsafe {
            let memory = CreateILockBytesOnHGlobal(None, true)?;
            memory.SetSize(bytes.len() as u64)?;
            let mut written = 0;
            memory.WriteAt(0, bytes.as_ptr().cast(), bytes.len() as u32, Some(&mut written))?;
            StgOpenStorageOnILockBytes(&memory, None, STGM_READ | STGM_SHARE_DENY_WRITE, None, Some(0)).map(Self)
        }
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        unsafe {
            let stream = self.0.OpenStream(&HSTRING::from(name), None, INSIDE, 0).ok()?;
            let mut about = STATSTG::default();
            stream.Stat(&mut about, STATFLAG_NONAME).ok()?;
            let mut bytes = vec![0; usize::try_from(about.cbSize).ok().filter(|_| about.cbSize < MOST)?];
            let mut got = 0;
            stream.Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut got)).ok().ok()?;
            bytes.truncate(got as usize);
            Some(bytes)
        }
    }

    pub fn inside(&self, name: &str) -> Option<Self> {
        unsafe { self.0.OpenStorage(&HSTRING::from(name), None, INSIDE, std::ptr::null(), 0) }.ok().map(Self)
    }

    /// The folders in it.
    pub fn folders(&self) -> Vec<String> {
        let mut names = Vec::new();
        let Ok(list) = (unsafe { self.0.EnumElements(None, None, None) }) else { return names };
        let mut next = [STATSTG::default()];
        while unsafe { list.Next(&mut next, None) }.is_ok() && !next[0].pwcsName.is_null() {
            let name = std::mem::replace(&mut next[0].pwcsName, PWSTR::null());
            if next[0].r#type == STGTY_STORAGE.0 as u32 {
                names.extend(unsafe { name.to_string() });
            }
            unsafe { CoTaskMemFree(Some(name.0.cast())) };
        }
        names
    }
}

/// Makes such files, for the tests of everything that reads them.
#[cfg(any(test, feature = "tests"))]
pub mod packing {
    use super::*;
    use windows::Win32::System::Com::StructuredStorage::{GetHGlobalFromILockBytes, StgCreateDocfileOnILockBytes};
    use windows::Win32::System::Com::{STGM_CREATE, STGM_READWRITE};
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    /// Packs files whose names may begin with one folder: `folder/name`.
    pub fn packed(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        const NEW: STGM = STGM(STGM_CREATE.0 | STGM_READWRITE.0 | STGM_SHARE_EXCLUSIVE.0);
        unsafe {
            let memory = CreateILockBytesOnHGlobal(None, true).unwrap();
            let store = StgCreateDocfileOnILockBytes(&memory, NEW, 0).unwrap();
            for (name, bytes) in files {
                let (place, name) = match name.split_once('/') {
                    Some((folder, name)) => (store.OpenStorage(&HSTRING::from(folder), None, STGM_READWRITE | STGM_SHARE_EXCLUSIVE, std::ptr::null(), 0).or_else(|_| store.CreateStorage(&HSTRING::from(folder), NEW, 0, 0)).unwrap(), name),
                    None => (store.clone(), *name),
                };
                let stream = place.CreateStream(&HSTRING::from(name), NEW, 0, 0).unwrap();
                stream.Write(bytes.as_ptr().cast(), bytes.len() as u32, None).ok().unwrap();
            }
            drop(store);
            memory.Flush().unwrap();
            let handle = GetHGlobalFromILockBytes(&memory).unwrap();
            let bytes = std::slice::from_raw_parts(GlobalLock(handle).cast::<u8>(), GlobalSize(handle)).to_vec();
            let _ = GlobalUnlock(handle);
            bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::packing::packed;
    use super::*;

    #[test]
    fn what_was_packed_comes_out() {
        let bytes = packed(&[("a", b"one".to_vec()), ("in/b", b"two".to_vec())]);
        assert!(Store::is_one(&bytes));
        let store = Store::open(&bytes).unwrap();
        assert_eq!((store.read("a"), store.read("x")), (Some(b"one".to_vec()), None));
        assert_eq!(store.folders(), ["in"]);
        assert_eq!(store.inside("in").unwrap().read("b"), Some(b"two".to_vec()));
        assert!(Store::open(&bytes[..100]).is_err());
    }
}
