//! A file that is read straight from memory. All programs that open the same file share it.

use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::*;

pub struct Map {
    at: MEMORY_MAPPED_VIEW_ADDRESS,
    length: usize,
}

impl Map {
    pub fn open(path: &Path) -> Option<Self> {
        let file = std::fs::File::open(path).ok()?;
        let length = file.metadata().ok()?.len() as usize;
        unsafe {
            let map = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, PCWSTR::null()).ok()?;
            let at = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
            let _ = CloseHandle(map);
            (!at.Value.is_null()).then_some(Self { at, length })
        }
    }
}

impl AsRef<[u8]> for Map {
    fn as_ref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.at.Value.cast(), self.length) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(self.at) };
    }
}

unsafe impl Send for Map {}
unsafe impl Sync for Map {}
