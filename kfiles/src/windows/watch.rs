//! What Windows tells about the files in a folder, and when they change.

use kit::Win;
use std::fs::{DirEntry, Metadata};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::*;

/// What there is to know about a file, with its attributes. It comes with the listing and costs nothing extra.
pub fn about(file: &DirEntry) -> Option<(Metadata, u32)> {
    let about = file.metadata().ok()?;
    let attributes = about.file_attributes();
    Some((about, attributes))
}

/// Posts a message to the window soon after anything in the watched folder changes.
pub struct Watch {
    stop: HANDLE,
}

impl Watch {
    pub fn new(folder: &Path, win: Win, message: u32) -> Option<Self> {
        Self::of(folder, win, message, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_LAST_WRITE)
    }

    /// Tells when the folder itself may have been moved away or renamed, of which it knows nothing.
    pub fn above(folder: &Path, win: Win, message: u32) -> Option<Self> {
        Self::of(folder.parent()?, win, message, FILE_NOTIFY_CHANGE_DIR_NAME)
    }

    fn of(folder: &Path, win: Win, message: u32, wanted: FILE_NOTIFY_CHANGE) -> Option<Self> {
        unsafe {
            let changes = FindFirstChangeNotificationW(&HSTRING::from(folder.as_os_str()), false, wanted).ok()?;
            let stop = CreateEventW(None, true, false, None).ok()?;
            let handles = [changes.0 as isize, stop.0 as isize];
            let window = win.hwnd.0 as isize;
            std::thread::spawn(move || {
                let [changes, stop] = handles.map(|h| HANDLE(h as *mut _));
                while WaitForMultipleObjects(&[stop, changes], false, INFINITE).0 == 1 {
                    // Copies and downloads change a folder many times a second.
                    if WaitForSingleObject(stop, 250) == WAIT_OBJECT_0 {
                        break;
                    }
                    let is_there = FindNextChangeNotification(changes).is_ok();
                    Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
                    if !is_there {
                        break;
                    }
                }
                let _ = FindCloseChangeNotification(changes);
                let _ = CloseHandle(stop);
            });
            Some(Self { stop })
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(self.stop) };
    }
}
