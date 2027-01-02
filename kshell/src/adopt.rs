//! Turns an Explorer window into a Files window. Windows asks Files for folder windows in the first place
//! (see `kfiles/src/host.rs`), so this is for the few that come another way, such as from administrators.

use kpanel::ways::{lead, Way};
use kpick::item::path_of;
use kpick::place::Place;
use crate::{dialogs, snips, usurp};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, COLORREF, HANDLE, HWND, LPARAM};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn is_explorer(window: HWND) -> bool {
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    String::from_utf16_lossy(&class[..length]) == "CabinetWClass"
}

/// What is known about an Explorer window, kept as a mark on the window itself.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    New,
    /// Invisible, while a helper finds out what it shows.
    Looking,
    /// Stays with Explorer. Without this mark, showing it again would look like a new window.
    Stays,
}

const MARK: PCWSTR = w!("ksuite explorer");

fn mark_of(window: HWND) -> Mark {
    match unsafe { GetPropW(window, MARK) }.0 as usize {
        0 => Mark::New,
        1 => Mark::Looking,
        _ => Mark::Stays,
    }
}

fn mark(window: HWND, mark: Mark) {
    let _ = unsafe { SetPropW(window, MARK, Some(HANDLE(mark as usize as *mut _))) };
}

const LAYERED: isize = WS_EX_LAYERED.0 as isize;
static FOLDERS: AtomicBool = AtomicBool::new(false);
static SETTINGS: AtomicBool = AtomicBool::new(false);

/// Hears of windows of Explorer and of Windows' Settings, and of those that ask for files, when they are made, a moment before they show.
pub fn watch(folders: bool, settings: bool) {
    unsafe extern "system" fn made(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
        if object != OBJID_WINDOW.0 || child != 0 {
        } else if FOLDERS.load(Relaxed) && is_explorer(window) {
            take(window);
        } else if FOLDERS.load(Relaxed) && dialogs::is_dialog(window) {
            dialogs::made(window);
        } else if SETTINGS.load(Relaxed) && usurp::is_frame(window) {
            usurp::made(window);
        } else if let Some(program) = snips::host(window) {
            snips::instead_of(program, window);
        }
    }
    FOLDERS.store(folders, Relaxed);
    SETTINGS.store(settings, Relaxed);
    // Every window may come from another Explorer, so this cannot listen to just one process.
    unsafe { SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE, None, Some(made), 0, 0, WINEVENT_OUTOFCONTEXT) };
}

/// For windows that appear, whether or not they were heard of before.
pub fn appeared(window: HWND) {
    match mark_of(window) {
        Mark::New => {
            hide(window);
            take(window);
        }
        // Out of the way, so the keyboard goes to the window that replaces it.
        Mark::Looking => hide(window),
        Mark::Stays => {}
    }
}

fn take(window: HWND) {
    if mark_of(window) == Mark::New {
        mark(window, Mark::Looking);
        veil(window, true);
        let window = window.0 as isize;
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || hand_over(HWND(window as *mut _), "--adopt", show));
    }
}

/// Another copy of this program sees to a window out of sight. Whatever becomes of that one, nobody is left with
/// a window that they cannot see.
pub fn hand_over(window: HWND, job: &str, show: fn(HWND)) {
    const LEAVING: Duration = Duration::from_secs(3);
    let went_well = crate::start(&[job, &(window.0 as isize).to_string()]).is_some_and(|mut copy| copy.wait().is_ok_and(|end| end.success()));
    let end = Instant::now();
    while unsafe { IsWindow(Some(window)) }.as_bool() && is_veiled(window) {
        if !went_well || end.elapsed() > LEAVING {
            return show(window);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Windows does not let anyone touch the windows of programs that run as administrator.
pub fn is_veiled(window: HWND) -> bool {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32).contains(WS_EX_LAYERED)
}

/// Asks a window to let itself be made invisible at any moment. It only agrees when its program next listens,
/// which may be after it has shown, so this comes as early as possible.
pub fn prepare(window: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        if style & LAYERED == 0 {
            SetWindowLongPtrW(window, GWL_EXSTYLE, style | LAYERED);
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
        }
    }
}

/// Makes a window invisible, wherever it is and whatever it does, or visible again.
pub fn veil(window: HWND, on: bool) {
    unsafe {
        if on {
            prepare(window);
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
        } else {
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(window, GWL_EXSTYLE, GetWindowLongPtrW(window, GWL_EXSTYLE) & !LAYERED);
        }
    }
}

fn hide(window: HWND) {
    let _ = unsafe { ShowWindowAsync(window, SW_HIDE) };
}

/// Opens Files at the same place and closes the window, or shows it again.
pub fn adopt(window: HWND) {
    let (start, process) = (Instant::now(), process_of(window));
    let waited = |ms| start.elapsed() > Duration::from_millis(ms);
    let shown = loop {
        match unsafe { look_inside(window) } {
            // The file to point out is chosen a moment after the folder opens.
            Ok((Place::Folder(_), None)) if !waited(900) => {}
            Ok(shown) => break shown,
            Err(_) if waited(3000) => break (Place::Other, None),
            Err(_) => {}
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if let (Place::Panel(ref class), _) = shown {
        return if instead_of_panel(class.as_deref()) { close(window) } else { show(window) };
    }
    let mut files = match kit::sibling("kfiles.exe") {
        Some(program) => std::process::Command::new(program),
        None => return show(window),
    };
    match shown {
        (_, Some(ref file)) => _ = files.arg("--select").arg(file),
        (Place::Folder(ref folder), None) => _ = files.arg(folder),
        (Place::Start, _) => {}
        (Place::Bin, _) => _ = files.arg("shell:RecycleBinFolder"),
        (Place::File(_) | Place::Panel(_) | Place::Other, _) => return show(window),
    }
    if files.spawn().is_ok() {
        if let (Place::Folder(_), None) = shown {
            // A slow program may still be about to choose a file and would hang without the window.
            std::thread::sleep(Duration::from_secs(4));
        }
        close(window);
        end_spare(process);
    } else {
        show(window);
    }
}

/// Opens our Control Panel at the item of `class`, if it has one.
fn instead_of_panel(class: Option<&str>) -> bool {
    if kit::settings::Settings::load().text("replace settings") == "no" {
        return false;
    }
    let words = match class {
        // Such as "Microsoft.PowerOptions".
        Some(class) => match kit::registry::text(kit::registry::MACHINE, &format!(r"SOFTWARE\Classes\CLSID\{class}"), "System.ApplicationName") {
            Some(name) => vec!["/name".to_string(), name],
            None => return false,
        },
        None => Vec::new(),
    };
    let Way::Program(program, told) = lead("control.exe", &words) else { return false };
    kit::sibling(program).is_some_and(|program| std::process::Command::new(program).args(told).spawn().is_ok())
}

pub fn close(window: HWND) {
    let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, Default::default(), Default::default()) };
    let start = Instant::now();
    while unsafe { IsWindow(Some(window)) }.as_bool() && start.elapsed().as_secs() < 5 {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Windows starts a second Explorer for some windows and then keeps it, 100 MB for nothing.
fn end_spare(process: u32) {
    if process != process_of(unsafe { GetShellWindow() }) && !shows_anything(process) {
        end(process);
    }
}

pub fn end(process: u32) {
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, process) {
            let _ = TerminateProcess(handle, 0);
            let _ = CloseHandle(handle);
        }
    }
}

fn process_of(window: HWND) -> u32 {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    process
}

/// True if the process has a window someone could be using, such as a running copy.
fn shows_anything(process: u32) -> bool {
    unsafe extern "system" fn look(window: HWND, search: LPARAM) -> BOOL {
        let search = &mut *(search.0 as *mut (u32, bool));
        search.1 |= process_of(window) == search.0 && IsWindowVisible(window).as_bool();
        (!search.1).into()
    }
    let mut search = (process, false);
    let _ = unsafe { EnumWindows(Some(look), LPARAM(&mut search as *mut _ as isize)) };
    search.1
}

fn show(window: HWND) {
    mark(window, Mark::Stays);
    veil(window, false);
    let _ = unsafe { ShowWindowAsync(window, SW_SHOW) };
}

/// The place that the window shows, and the file that was chosen in it.
unsafe fn look_inside(window: HWND) -> Result<(Place, Option<PathBuf>)> {
    let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
    let browsers = (0..windows.Count()?).filter_map(|i| windows.Item(&VARIANT::from(i)).ok()?.cast::<IWebBrowser2>().ok());
    let mine = browsers.into_iter().find(|b| b.HWND().is_ok_and(|h| h.0 as isize == window.0 as isize));
    let services: IServiceProvider = mine.ok_or(E_PENDING)?.cast()?;
    let browser: IShellBrowser = services.QueryService(&SID_STopLevelBrowser)?;
    let view: IFolderView2 = browser.QueryActiveShellView()?.cast()?;
    let place: IPersistFolder2 = view.GetFolder()?;
    let id = place.GetCurFolder()?;
    let item: Result<IShellItem> = SHCreateItemFromIDList(id);
    CoTaskMemFree(Some(id as *const _));
    let place = Place::of(&item?);
    let chosen = matches!(place, Place::Folder(_)).then(|| view.GetSelection(false).and_then(|all| all.GetItemAt(0)).ok()).flatten();
    Ok((place, chosen.and_then(|item| path_of(&item))))
}

const E_PENDING: HRESULT = HRESULT(0x8000_000A_u32 as i32);
