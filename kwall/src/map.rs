//! A file that Windows reads into memory piece by piece, as it is looked at.

use std::os::windows::io::AsRawHandle;
use std::path::Path;
use windows::core::{Owned, Result, PCWSTR};
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::System::Memory::*;

pub struct Map {
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    size: usize,
    _map: Owned<HANDLE>,
}

impl Map {
    pub fn open(path: &Path) -> Result<Self> {
        let file = std::fs::File::open(path)?;
        let size = usize::try_from(file.metadata()?.len()).map_err(|_| E_FAIL)?;
        unsafe {
            let map = Owned::new(CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, PCWSTR::null())?);
            let view = MapViewOfFile(*map, FILE_MAP_READ, 0, 0, 0);
            if view.Value.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            Ok(Self { view, size, _map: map })
        }
    }
}

impl std::ops::Deref for Map {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.view.Value.cast(), self.size) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        let _ = unsafe { UnmapViewOfFile(self.view) };
    }
}
