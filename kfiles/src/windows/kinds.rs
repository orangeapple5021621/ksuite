//! Notices when programs come and go, or when the user has files opened by another one. Windows tells about it
//! through Explorer, which may not be there.

use kit::Win;
use std::time::Duration;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, INFINITE};

/// Where kinds of files are listed, and whether what is below counts as well. Windows writes down windows and names of
/// programs below the first one all the time.
const PLACES: [(HKEY, PCWSTR, bool); 3] = [
    (HKEY_CURRENT_USER, w!(r"Software\Classes"), false),
    (HKEY_LOCAL_MACHINE, w!(r"Software\Classes"), false),
    (HKEY_CURRENT_USER, w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts"), true),
];
/// Whoever installs something writes a lot in a row.
const QUIET: Duration = Duration::from_millis(1500);

/// Posts a message to the window after every change, as long as the program runs.
pub fn watch(win: Win, message: u32) {
    let window = win.hwnd.0 as isize;
    std::thread::spawn(move || unsafe {
        let open = |(root, place, is_deep)| {
            let mut key = HKEY::default();
            RegOpenKeyExW(root, place, None, KEY_NOTIFY, &mut key).ok().ok()?;
            Some((key, is_deep, CreateEventW(None, false, false, None).ok()?))
        };
        let watched: Vec<_> = PLACES.into_iter().filter_map(open).collect();
        let signs: Vec<_> = watched.iter().map(|(.., sign)| *sign).collect();
        let listen = |(key, is_deep, sign): &(HKEY, bool, _)| RegNotifyChangeKeyValue(*key, *is_deep, REG_NOTIFY_CHANGE_NAME, Some(*sign), true);
        watched.iter().for_each(|place| _ = listen(place));
        while let Some(changed) = watched.get(WaitForMultipleObjects(&signs, false, INFINITE).0 as usize) {
            std::thread::sleep(QUIET);
            let _ = listen(changed);
            Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
        }
    });
}
