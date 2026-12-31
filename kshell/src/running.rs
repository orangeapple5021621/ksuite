//! The windows that are open: which ones Alt+Tab offers, in what order, and their icons.

use crate::apps::{Library, ICON};
use crate::status::program_of;
use kit::{Sprite, Win};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Programs that run other people's programs; the window's own icon says more than theirs.
const HOSTS: [&str; 6] = ["java.exe", "javaw.exe", "python.exe", "pythonw.exe", "mmc.exe", "rundll32.exe"];
const REMEMBERED: usize = 64;

#[derive(Clone)]
pub struct Task {
    pub window: HWND,
    pub title: String,
    /// What its icon is filed under: the program, the Store app or the window itself.
    pub program: String,
}

impl Task {
    /// A window that does not exist, for tests and pictures.
    pub fn sample(title: String, program: String) -> Self {
        Self { window: HWND::default(), title, program }
    }

    pub fn icon(&self) -> Option<Arc<Sprite>> {
        ICONS.lock().unwrap().get(&self.program).cloned().flatten()
    }

    pub fn is_open(&self) -> bool {
        unsafe { IsWindowVisible(self.window) }.as_bool() && kit::sight::desktop_of(self.window).is_none()
    }
}

/// Icons that were loaded, or None for those on their way and those that do not exist.
static ICONS: LazyLock<Mutex<HashMap<String, Option<Arc<Sprite>>>>> = LazyLock::new(Mutex::default);

thread_local! {
    /// Windows by when they were last in front, the newest first.
    static RECENT: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// Starts to remember which windows were in front, and has their icons ready before they are needed.
pub fn watch(announce: Win, message: u32) {
    ANNOUNCE.set((announce.hwnd.0 as isize, message));
    unsafe { SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(came_forward), 0, 0, WINEVENT_OUTOFCONTEXT) };
    let open = list();
    RECENT.with_borrow_mut(|recent| recent.extend(open.iter().map(|task| owner(task.window).0 as isize)));
}

thread_local! {
    static ANNOUNCE: std::cell::Cell<(isize, u32)> = const { std::cell::Cell::new((0, 0)) };
}

unsafe extern "system" fn came_forward(_: HWINEVENTHOOK, _: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        remember(window);
        load_icons(&describe(window).into_iter().collect::<Vec<_>>());
        crate::spaces::came_forward(window);
    }
}

fn remember(window: HWND) {
    let window = owner(window).0 as isize;
    RECENT.with_borrow_mut(|recent| {
        recent.retain(|other| *other != window);
        recent.insert(0, window);
        recent.truncate(REMEMBERED);
    });
}

pub fn owner(window: HWND) -> HWND {
    unsafe { GetAncestor(window, GA_ROOTOWNER) }
}

/// Ends the program of a window, saved or not. Where the desktop hangs on the same process, only the window goes.
pub fn end(window: HWND) {
    let id = unsafe { process(window) };
    let is_shell = id == 0 || program_of(id).to_lowercase().ends_with(r"\explorer.exe") || kit::sight::is_desktop_part(window);
    if is_shell {
        let _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    } else if !kit::program::end(id) {
        // Windows asks for permission, and nothing here may wait for the answer.
        std::thread::spawn(move || {
            let task_manager = kit::sibling("ktask.exe").unwrap_or_default();
            crate::apps::execute_with(&task_manager, &format!("--end {id}"), "runas");
        });
    }
}

/// The process behind a window. Store apps have their own inside of a frame that they all share.
unsafe fn process(window: HWND) -> u32 {
    let id_of = |window: HWND| {
        let mut id = 0;
        GetWindowThreadProcessId(window, Some(&mut id));
        id
    };
    if !is_frame(window) {
        return id_of(window);
    }
    FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None).map_or(0, id_of)
}

/// Everything Alt+Tab offers, the window in front first and then by when each was last used.
pub fn list() -> Vec<Task> {
    unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<Task>)).extend(describe(window));
        true.into()
    }
    let mut tasks: Vec<Task> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut tasks as *mut _ as isize)) };
    remember(unsafe { GetForegroundWindow() });
    RECENT.with_borrow(|recent| by_use(&mut tasks, |task| owner(task.window).0 as isize, recent));
    let mut icons = ICONS.lock().unwrap();
    if icons.len() > REMEMBERED {
        icons.retain(|program, _| tasks.iter().any(|task| task.program == *program));
    }
    drop(icons);
    load_icons(&tasks);
    tasks
}

pub fn last_used(windows: &[HWND]) -> Option<HWND> {
    let mut windows = windows.to_vec();
    RECENT.with_borrow(|recent| by_use(&mut windows, |window| owner(*window).0 as isize, recent));
    windows.first().copied()
}

/// True if `task` is, or belongs to, the window in front.
pub fn is_in_front(task: &Task) -> bool {
    owner(task.window) == owner(unsafe { GetForegroundWindow() })
}

/// Windows that were never in front keep the order they are stacked in.
fn by_use<T>(tasks: &mut [T], window: impl Fn(&T) -> isize, recent: &[isize]) {
    tasks.sort_by_key(|task| recent.iter().position(|other| *other == window(task)).unwrap_or(usize::MAX));
}

fn describe(window: HWND) -> Option<Task> {
    if unsafe { is_offered(window) } { about(window) } else { None }
}

/// What is known about a window, whether it can be seen or not. None for those without a title.
pub fn about(window: HWND) -> Option<Task> {
    let mut title = [0u16; 256];
    let length = unsafe { GetWindowTextW(window, &mut title) } as usize;
    let title = String::from_utf16_lossy(&title[..length]).trim().to_string();
    (!title.is_empty()).then(|| Task { window, title, program: unsafe { program(window) } })
}

unsafe fn is_offered(window: HWND) -> bool {
    if !IsWindowVisible(window).as_bool() || window == GetShellWindow() {
        return false;
    }
    let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
    if (style.contains(WS_EX_TOOLWINDOW) || style.contains(WS_EX_NOACTIVATE)) && !style.contains(WS_EX_APPWINDOW) {
        return false;
    }
    // Sleeping Store apps and windows on other desktops are visible but cloaked.
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    // Of a window and its dialogs only the last one used counts.
    let mut walk = owner(window);
    loop {
        let popup = GetLastActivePopup(walk);
        if popup == walk || IsWindowVisible(popup).as_bool() {
            break cloaked == 0 && popup == window;
        }
        walk = popup;
    }
}

unsafe fn is_frame(window: HWND) -> bool {
    let mut class = [0u16; 32];
    let length = GetClassNameW(window, &mut class) as usize;
    class[..length] == *w!("ApplicationFrameWindow").as_wide()
}

unsafe fn program(window: HWND) -> String {
    if is_frame(window) {
        return store_app(window);
    }
    let mut id = 0;
    GetWindowThreadProcessId(window, Some(&mut id));
    let path = program_of(id);
    let name = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
    if path.is_empty() || HOSTS.contains(&name.as_str()) {
        return format!("window {}", window.0 as isize);
    }
    packaged(id).unwrap_or(path)
}

/// All Store apps share one program for their frames; this property tells them apart. It is empty at first.
pub unsafe fn store_app(frame: HWND) -> String {
    let store = SHGetPropertyStoreForWindow::<IPropertyStore>(frame);
    store.and_then(|store| store.GetValue(&PKEY_AppUserModel_ID)).map_or(String::new(), |id| id.to_string())
}

/// The id of an app that came from the Store, such as Terminal, whose program carries no icon.
unsafe fn packaged(process: u32) -> Option<String> {
    let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
    let (mut id, mut length) = ([0u16; 256], 256);
    let found = GetApplicationUserModelId(handle, &mut length, Some(PWSTR(id.as_mut_ptr())));
    let _ = CloseHandle(handle);
    found.is_ok().then(|| String::from_utf16_lossy(&id[..(length as usize).saturating_sub(1)]))
}

/// Loads missing icons on a thread of its own and says so when they are there.
fn load_icons(tasks: &[Task]) {
    let mut icons = ICONS.lock().unwrap();
    let mut missing = Vec::new();
    for task in tasks {
        if !icons.contains_key(&task.program) {
            icons.insert(task.program.clone(), None);
            missing.push((task.program.clone(), task.window.0 as isize));
        }
    }
    drop(icons);
    if missing.is_empty() {
        return;
    }
    let (window, message) = ANNOUNCE.get();
    std::thread::spawn(move || {
        for (program, owner) in missing {
            let icon = load(&program, HWND(owner as *mut _));
            ICONS.lock().unwrap().insert(program, icon.map(Arc::new));
        }
        Win { hwnd: HWND(window as *mut _) }.post(message, 0, 0);
    });
}

fn load(program: &str, window: HWND) -> Option<Sprite> {
    let own = || Some(kit::icon::normalise(&kit::icon::of_window(window)?, ICON).with_shadow());
    if program.starts_with("window ") {
        return own();
    }
    if program.contains(":\\") {
        let icon = kit::icon::of_program(&crate::apps::own_version(program).unwrap_or(program.into()), 256);
        return icon.map(|icon| kit::icon::normalise(&icon, ICON).with_shadow()).or_else(own);
    }
    let library = Library::load();
    let app = library.apps.iter().position(|app| app.path.eq_ignore_ascii_case(program));
    app.and_then(|app| library.icon(app)).or_else(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_used_comes_first_and_the_rest_keep_their_order() {
        let mut tasks = [1, 2, 3, 4, 5];
        by_use(&mut tasks, |task| *task, &[4, 99, 2]);
        assert_eq!(tasks, [4, 2, 1, 3, 5]);
    }

    /// `cargo test -p kshell what_is_open -- --ignored --nocapture`: only looks.
    #[test]
    #[ignore]
    fn what_is_open() {
        let start = std::time::Instant::now();
        let tasks = list();
        println!("listed in {:?}", start.elapsed());
        while start.elapsed().as_secs() < 3 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        for task in &tasks {
            println!("{} | {} | icon: {}", task.title, task.program, task.icon().is_some());
        }
        assert!(!tasks.is_empty());
    }
}
