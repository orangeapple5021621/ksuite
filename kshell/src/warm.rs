//! Reads the browser's files once after signing in, so that its first start of the day does not wait for
//! the disk. Windows keeps them in memory that nobody else needs, and takes it back when somebody does.

use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::time::Duration;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::{GetCurrentProcess, SetPriorityClass, IDLE_PRIORITY_CLASS};

/// Signing in is busy enough without this.
const LATER: Duration = Duration::from_secs(6);
/// With less free memory than this the files would soon be thrown out again.
const ENOUGH: u64 = 3 << 30;

pub fn browser() {
    let Some(folder) = std::env::current_exe().ok().map(|own| own.with_file_name("Tangerine")) else { return };
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS) };
    std::thread::sleep(LATER);
    let mut memory = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut memory) }.is_err() || memory.ullAvailPhys < ENOUGH {
        return;
    }
    let mut part = vec![0; 1 << 20];
    for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(mut file) = std::fs::File::open(file.path()) else { continue };
        let hint = FILE_IO_PRIORITY_HINT_INFO { PriorityHint: IoPriorityHintLow };
        let _ = unsafe { SetFileInformationByHandle(HANDLE(file.as_raw_handle()), FileIoPriorityHintInfo, &hint as *const _ as *const _, size_of_val(&hint) as u32) };
        while file.read(&mut part).is_ok_and(|read| read > 0) {}
    }
}
