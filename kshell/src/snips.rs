//! Opens our Snipping Tool instead of the screen that Windows shows for `ms-screenclip:`. That one is built into
//! Windows' core, so it is still there after its app has been removed, and Windows prefers it for the address.

use crate::{adopt, apps, keys, status};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId};

/// The folder differs from one version of Windows to the next.
const APPS: &str = r"\SystemApps\MicrosoftWindows.Client.";
const HOST: &str = r"\ScreenClippingHost.exe";

/// The program behind a window that was just made, if it is Windows' screen. Asked for every window there is.
pub fn host(window: HWND) -> Option<u32> {
    let (mut class, mut program) = ([0u16; 32], 0);
    unsafe {
        let length = GetClassNameW(window, &mut class) as usize;
        if class[..length] != *w!("Windows.UI.Core.CoreWindow").as_wide() {
            return None;
        }
        GetWindowThreadProcessId(window, Some(&mut program));
    }
    let path = status::program_of(program);
    (path.contains(APPS) && path.ends_with(HOST) && kit::sibling(apps::SNIPPING).is_some()).then_some(program)
}

/// Whoever asked for it gets an error if it ends before it has come up, so until then it is only out of sight.
pub fn instead_of(program: u32, window: HWND) {
    const PATIENCE: Duration = Duration::from_millis(1500);
    adopt::veil(window, true);
    let window = window.0 as isize;
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let start = Instant::now();
        while start.elapsed() < PATIENCE && unsafe { GetForegroundWindow() }.0 as isize != window {
            std::thread::sleep(Duration::from_millis(10));
        }
        adopt::end(program);
        apps::snip(keys::Snip::Picture as usize);
    });
}
