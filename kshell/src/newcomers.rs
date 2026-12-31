//! Notices when programs are installed or removed, and has the list for the Start menu made anew.

use kit::registry::USER;
use kit::Win;
use std::os::windows::process::CommandExt;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// Sent to the menu once there is a new list.
pub const CHANGED: u32 = WM_APP + 47;
/// One entry for each app that comes in a package.
const PACKAGES: PCWSTR = w!(r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages");
/// Installers write one shortcut after the other.
const CALM: Duration = Duration::from_secs(3);

pub fn watch(menu: Win) {
    let menu = menu.hwnd.0 as isize;
    std::thread::spawn(move || {
        let Some(sources) = Sources::open() else { return };
        while sources.wait() {
            std::thread::sleep(CALM);
            sources.listen();
            if rebuild() {
                Win { hwnd: HWND(menu as *mut _) }.post(CHANGED, 0, 0);
            }
        }
    });
}

fn rebuild() -> bool {
    let program = std::env::current_exe().ok();
    program.is_some_and(|program| std::process::Command::new(program).arg("--index").creation_flags(CREATE_NO_WINDOW.0).status().is_ok_and(|end| end.success()))
}

struct Sources {
    packages: HKEY,
    /// The first belongs to the packages, the others to the folders with the shortcuts.
    signs: Vec<HANDLE>,
}

impl Sources {
    fn open() -> Option<Self> {
        let mut packages = HKEY::default();
        let mut signs = Vec::new();
        unsafe {
            signs.push(CreateEventW(None, false, false, None).ok()?);
            let _ = RegOpenKeyExW(USER, PACKAGES, None, KEY_NOTIFY, &mut packages);
            for folder in [&FOLDERID_Programs, &FOLDERID_CommonPrograms] {
                let Ok(place) = SHGetKnownFolderPath(folder, KF_FLAG_DEFAULT, None) else { continue };
                signs.extend(FindFirstChangeNotificationW(place, true, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE).ok());
                CoTaskMemFree(Some(place.0.cast()));
            }
        }
        let own = Self { packages, signs };
        own.hear_packages();
        Some(own)
    }

    fn hear_packages(&self) {
        let _ = unsafe { RegNotifyChangeKeyValue(self.packages, false, REG_NOTIFY_CHANGE_NAME, Some(self.signs[0]), true) };
    }

    fn wait(&self) -> bool {
        let sign = unsafe { WaitForMultipleObjects(&self.signs, false, INFINITE) };
        (sign.0 as usize) < self.signs.len()
    }

    /// Waits for the next change. What came in the meantime is in the list that is made now.
    fn listen(&self) {
        self.hear_packages();
        self.signs[1..].iter().for_each(|sign| _ = unsafe { FindNextChangeNotification(*sign) });
    }
}
