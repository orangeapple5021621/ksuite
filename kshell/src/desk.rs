//! Right-clicks on the desktop open the suite's menu. The desktop belongs to Explorer, so a small library of
//! ours has to sit there and pass them on.

use std::sync::OnceLock;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const LIBRARY: &str = "kdesk.dll";
/// What the desktop answers once the library is there.
const OURS: usize = 0x6B73;
/// Explorer shows its taskbar before the desktop.
const PATIENCE: u32 = 60;

/// Sent to the desktop to turn its menu on or off, and by it for every right-click.
pub fn message() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("ksuite desktop menu")) })
}

pub fn answer(on: bool) {
    let find = move || {
        for _ in 0..PATIENCE {
            if let Some(view) = view() {
                take(view, on);
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let _ = std::thread::Builder::new().name("desktop".into()).stack_size(128 * 1024).spawn(find);
}

/// Shows the menu for a click at `place`, or for the keyboard.
pub fn open(place: isize) {
    let (x, y) = (place as i16, (place >> 16) as i16);
    let Some(files) = kit::sibling("kfiles.exe") else { return };
    let _ = std::process::Command::new(files).args(["--desk", &x.to_string(), &y.to_string()]).spawn();
}

/// The window that holds the icons.
fn view() -> Option<HWND> {
    unsafe extern "system" fn look(window: HWND, found: LPARAM) -> BOOL {
        let view = FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), None).unwrap_or_default();
        let is_desktop = !view.is_invalid() && is_background(window);
        if is_desktop {
            *(found.0 as *mut HWND) = view;
        }
        BOOL(!is_desktop as i32)
    }
    let mut found = HWND::default();
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut found as *mut _ as isize)) };
    (!found.is_invalid()).then_some(found)
}

fn is_background(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let long = unsafe { GetClassNameW(window, &mut name) } as usize;
    matches!(String::from_utf16_lossy(&name[..long]).as_str(), "Progman" | "WorkerW")
}

/// Returns whether the desktop answers.
fn take(view: HWND, on: bool) -> bool {
    if tell(view, on) {
        return true;
    }
    // One that is there but silent may be from before an update; hooking it again could bring Explorer down.
    let Some(path) = kit::sibling(LIBRARY).filter(|_| on && !is_inside(view)) else { return false };
    unsafe {
        let Ok(library) = LoadLibraryW(&HSTRING::from(path)) else { return false };
        let hook = GetProcAddress(library, s!("watch")).and_then(|watch| {
            let watch: HOOKPROC = Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT>(watch));
            SetWindowsHookExW(WH_CALLWNDPROC, watch, Some(library.into()), GetWindowThreadProcessId(view, None)).ok()
        });
        if let Some(hook) = hook {
            tell(view, on);
            let _ = UnhookWindowsHookEx(hook);
        }
        let _ = FreeLibrary(library);
    }
    tell(view, on)
}

fn tell(view: HWND, on: bool) -> bool {
    const PATIENCE: u32 = 3000;
    let mut answer = 0;
    unsafe { SendMessageTimeoutW(view, message(), WPARAM(on as usize), LPARAM(0), SMTO_ABORTIFHUNG, PATIENCE, Some(&mut answer)) };
    answer == OURS
}

fn is_inside(view: HWND) -> bool {
    unsafe {
        let mut process = 0;
        GetWindowThreadProcessId(view, Some(&mut process));
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, process) else { return true };
        let mut module = MODULEENTRY32W { dwSize: size_of::<MODULEENTRY32W>() as u32, ..Default::default() };
        let mut more = Module32FirstW(list, &mut module).is_ok();
        let mut found = false;
        while more && !found {
            let name = String::from_utf16_lossy(&module.szModule);
            found = name.trim_end_matches('\0').eq_ignore_ascii_case(LIBRARY);
            more = Module32NextW(list, &mut module).is_ok();
        }
        let _ = CloseHandle(list);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a window of another program to try it on: `VIEW=handle`.
    #[test]
    #[ignore]
    fn takes_a_window() {
        let view = HWND(std::env::var("VIEW").unwrap().parse::<isize>().unwrap() as *mut _);
        println!("inside before: {}, taken: {}, inside after: {}, again: {}", is_inside(view), take(view, true), is_inside(view), take(view, true));
    }
}
