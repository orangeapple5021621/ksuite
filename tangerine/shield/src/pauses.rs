//! The sites on which the shield rests, and how much it has kept away so far. Pages may not open files, so
//! this one is opened before they start, and all programs see at once what one of them writes.

use std::fs::OpenOptions;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::*;

const SIZE: usize = 1 << 16;
const SITES: usize = 8;

pub struct Pauses(*mut u8);

unsafe impl Send for Pauses {}
unsafe impl Sync for Pauses {}

impl Pauses {
    /// Lives as long as the program.
    pub fn open(folder: &Path, writes: bool) -> Option<Self> {
        let path = folder.join("sites.dat");
        if writes && std::fs::metadata(&path).is_ok_and(|file| file.len() != SIZE as u64) {
            let _ = std::fs::remove_file(&path);
        }
        let file = OpenOptions::new().read(true).write(writes).create(writes).truncate(false).open(path).ok()?;
        let (protection, access) = if writes { (PAGE_READWRITE, FILE_MAP_WRITE) } else { (PAGE_READONLY, FILE_MAP_READ) };
        unsafe {
            let map = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, protection, 0, SIZE as u32, PCWSTR::null()).ok()?;
            let at = MapViewOfFile(map, access, 0, 0, SIZE);
            let _ = CloseHandle(map);
            (!at.Value.is_null()).then_some(Self(at.Value.cast()))
        }
    }

    fn blocked(&self) -> &AtomicU64 {
        unsafe { &*self.0.cast() }
    }

    pub fn count(&self) {
        self.blocked().fetch_add(1, Relaxed);
    }

    pub fn total(&self) -> u64 {
        self.blocked().load(Relaxed)
    }

    /// One site after another, with a line break after each.
    fn sites(&self) -> &str {
        let all = unsafe { std::slice::from_raw_parts(self.0.add(SITES), SIZE - SITES) };
        let end = all.iter().position(|byte| *byte == 0).unwrap_or(0);
        std::str::from_utf8(&all[..end]).unwrap_or("")
    }

    pub fn rests_on(&self, address: &str) -> bool {
        site(address).is_some_and(|site| self.sites().lines().any(|known| known == site))
    }

    /// Only for the one that opened it for writing.
    pub fn rest(&self, address: &str, on: bool) {
        let Some(site) = site(address) else { return };
        let mut sites: String = self.sites().lines().filter(|known| *known != site).map(|known| format!("{known}\n")).collect();
        if on {
            sites += &format!("{site}\n");
        }
        if sites.len() < SIZE - SITES {
            sites.push('\0');
            unsafe { std::ptr::copy_nonoverlapping(sites.as_ptr(), self.0.add(SITES), sites.len()) };
        }
    }
}

/// What the address bar would call the site.
pub fn site(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#', ':']).next()?;
    Some(host.strip_prefix("www.").unwrap_or(host)).filter(|host| !host.is_empty())
}
