//! Scanners and pictures as Windows has them.

pub mod picture;
pub mod scanner;

use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Before a thread does anything with either.
pub fn begin() {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}
