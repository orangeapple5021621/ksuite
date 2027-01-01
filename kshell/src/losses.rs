//! Notices when a file of the suite disappears, as virus protection does that, or comes back. What Windows starts has to
//! follow: a program that asks for a file that is gone gets nothing at all.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::WAIT_OBJECT_0;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{WaitForSingleObject, INFINITE};

/// Nothing else of Windows leads to it, so nobody would notice.
const UPDATER: &str = "ksetup.exe";
/// Files that are replaced are gone for a moment as well.
const CALM: Duration = Duration::from_secs(2);

pub fn watch() {
    std::thread::spawn(|| {
        let folder = kit::settings::folder();
        let Ok(sign) = (unsafe { FindFirstChangeNotificationW(&HSTRING::from(folder.as_os_str()), false, FILE_NOTIFY_CHANGE_FILE_NAME) }) else { return };
        let mut before = parts(&folder);
        while unsafe { WaitForSingleObject(sign, INFINITE) } == WAIT_OBJECT_0 {
            std::thread::sleep(CALM);
            if unsafe { FindNextChangeNotification(sign) }.is_err() {
                return;
            }
            let now = parts(&folder);
            if before.contains(OsStr::new(UPDATER)) && !now.contains(OsStr::new(UPDATER)) {
                let words = format!("{UPDATER} is gone. Most likely your virus protection took it by mistake. Settings says how it comes back.");
                let _ = crate::arrivals::tell("updater", "K Suite gets no more updates", &words, "ksuite:updates", "Updates");
            }
            if now != before {
                crate::spawn(&["--claim", "again"]);
                before = now;
            }
        }
    });
}

/// The programs and libraries of the suite.
fn parts(folder: &Path) -> BTreeSet<OsString> {
    let is_part = |file: &Path| file.extension().is_some_and(|ending| ending == "exe" || ending == "dll");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    files.filter(|file| is_part(&file.path())).map(|file| file.file_name()).collect()
}
