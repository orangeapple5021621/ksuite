//! Programs that change the same file do so one after the other.

use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// Runs `job` while no other program is in the middle of one with the same name.
pub fn take<T>(name: &str, job: impl FnOnce() -> T) -> T {
    const PATIENCE: u32 = 2000;
    unsafe {
        let turn = CreateMutexW(None, false, &HSTRING::from(name)).unwrap_or_default();
        WaitForSingleObject(turn, PATIENCE);
        let answer = job();
        let _ = ReleaseMutex(turn);
        let _ = CloseHandle(turn);
        answer
    }
}
