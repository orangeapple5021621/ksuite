//! What only Windows does: drawing sheets, and writing days as they are written here.

pub mod sheets;
pub mod when;

#[cfg(test)]
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Before tests use Windows' libraries.
#[cfg(test)]
pub fn begin() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}
