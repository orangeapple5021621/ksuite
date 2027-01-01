//! `--shell`: runs from sign-in to sign-out instead of Explorer. Other programs find in it what they expect of
//! Windows' taskbar, and it sees to it that the desktop and the bar are always there.

mod edges;
mod icons;
pub mod slate;

use edges::Edges;
use icons::Icons;
use slate::Shared;
use std::cell::RefCell;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TASKBAR: PCWSTR = w!("Shell_TrayWnd");
/// Written on our window, because its class and its empty title have to be the same as Explorer's.
const OURS: PCWSTR = w!("ksuite guardian");
/// Makes Explorer end in good order, as its own "Exit Explorer" does.
const LEAVE: u32 = 0x5B4;
/// Asks the guardian to let Explorer have everything back, or just to end because a new version comes.
const GIVE_BACK: u32 = WM_APP + 40;
const END: u32 = WM_APP + 41;

/// What the messages to the taskbar are about.
const ABOUT_EDGES: usize = 0;
const ABOUT_ICONS: usize = 1;

const ROUND: usize = 1;
const EVERY: u32 = 2000;
/// Some programs change their icon many times a second.
const WRITE: usize = 2;
const SOON: u32 = 80;

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

struct Host {
    icons: Icons,
    edges: Edges,
    shared: Shared,
    /// Whether something fills each of the screens.
    taken: Vec<bool>,
    helpers: [Helper; 2],
}

/// A program of the suite that has to be there all the time.
struct Helper {
    program: &'static str,
    arguments: &'static [&'static str],
    is_there: fn() -> bool,
    /// For how many rounds it has been gone. A new version takes a moment to move in.
    gone: u32,
    starts: Vec<Instant>,
}

impl Helper {
    const PATIENCE: u32 = 3;
    const MOST: usize = 5;
    const WITHIN: Duration = Duration::from_secs(120);

    fn new(program: &'static str, arguments: &'static [&'static str], is_there: fn() -> bool) -> Self {
        Self { program, arguments, is_there, gone: 0, starts: Vec::new() }
    }

    fn start(&mut self) {
        self.starts.push(Instant::now());
        if let Some(program) = kit::sibling(self.program) {
            let _ = Command::new(program).args(self.arguments).creation_flags(CREATE_NO_WINDOW.0).spawn();
        }
    }

    /// Starts it again if it is gone. Returns false once that has been in vain too often.
    fn look_after(&mut self) -> bool {
        if (self.is_there)() {
            self.gone = 0;
            return true;
        }
        self.gone += 1;
        if self.gone < Self::PATIENCE {
            return true;
        }
        self.gone = 0;
        self.starts.retain(|start| start.elapsed() < Self::WITHIN);
        if self.starts.len() >= Self::MOST {
            return false;
        }
        self.start();
        true
    }
}

/// Tells the bar that there is something new on the slate.
pub fn news() -> u32 {
    static NEWS: OnceLock<u32> = OnceLock::new();
    *NEWS.get_or_init(|| unsafe { RegisterWindowMessageW(w!("ksuite tray")) })
}

/// Whether the guardian does the work of Explorer right now.
pub fn is_on() -> bool {
    guardian().is_some()
}

pub fn guardian() -> Option<HWND> {
    unsafe { FindWindowW(TASKBAR, None).ok().filter(|window| !GetPropW(*window, OURS).is_invalid()) }
}

/// `--shell`
pub fn run() {
    let is_first = unsafe { CreateMutexW(None, false, w!("Local\\ksuite shell")).is_ok_and(|_| GetLastError() != ERROR_ALREADY_EXISTS) };
    if !is_first {
        return;
    }
    kit::crash::recover(&["--shell"]);
    kit::window::init();
    send_explorer_away();
    let ready = stand_in();
    if ready.is_err() {
        crate::claims::leave_shell();
        return start_explorer();
    }
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(|| {
        std::thread::sleep(Duration::from_secs(4));
        crate::spawn(&["--autostart"]);
    });
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&message);
        }
    }
}

/// The guardian looks after the bar, and the bar after the guardian, unless it left on purpose.
pub fn revive() {
    if crate::claims::has_shell() && !is_on() {
        crate::spawn(&["--shell"]);
    }
}

/// Gives the desktop, the taskbar and the rest back to Explorer.
pub fn give_back() {
    tell(GIVE_BACK);
}

/// The desktop stays until a new guardian replaces it.
pub fn end() {
    tell(END);
}

fn tell(what: u32) {
    if let Some(guardian) = guardian() {
        let _ = unsafe { PostMessageW(Some(guardian), what, WPARAM(0), LPARAM(0)) };
    }
}

fn start_explorer() {
    let folder = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let _ = Command::new(format!(r"{folder}\explorer.exe")).current_dir(folder).spawn();
}

fn send_explorer_away() {
    const PATIENCE: Duration = Duration::from_secs(10);
    let (since, mut process) = (Instant::now(), 0);
    while let Some(taskbar) = unsafe { FindWindowW(TASKBAR, None).ok() }.filter(|_| since.elapsed() < PATIENCE) {
        unsafe {
            GetWindowThreadProcessId(taskbar, Some(&mut process));
            let _ = PostMessageW(Some(taskbar), LEAVE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if process != 0 {
        let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || end_leftover(process));
    }
}

/// Explorer can stay for ever without its desktop and its taskbar, and nobody can see it then.
fn end_leftover(id: u32) {
    const PATIENCE: u32 = 6000;
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, false, id) else { return };
        let is_explorer = kit::program::path_of(id).to_lowercase().ends_with(r"\explorer.exe");
        if is_explorer && WaitForSingleObject(process, PATIENCE) == WAIT_TIMEOUT {
            let _ = TerminateProcess(process, 0);
        }
        let _ = CloseHandle(process);
    }
}

const DESKTOP: &str = "kfiles.exe";

fn is_desktop_there() -> bool {
    kit::sight::is_desktop_ours()
}

/// Ends the desktop, but one that runs from the right file only if it `must` go.
fn end_desktop(must: bool) {
    let Ok(desktop) = (unsafe { FindWindowW(w!("ksuite"), w!("Desktop")) }) else { return };
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(desktop, Some(&mut id)) };
    // An update moves files aside that are in use.
    let is_current = kit::sibling(DESKTOP).is_some_and(|file| file.eq_ignore_ascii_case(&kit::program::path_of(id)));
    if must || !is_current {
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, id) {
                let _ = TerminateProcess(process, 0);
                WaitForSingleObject(process, 2000);
                let _ = CloseHandle(process);
            }
        }
    }
}

fn is_bar_there() -> bool {
    crate::running().is_some()
}

fn stand_in() -> Result<()> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance, lpszClassName: TASKBAR, ..Default::default() });
        let helpers = [Helper::new(DESKTOP, &["--desktop"], is_desktop_there), Helper::new("kshell.exe", &[], is_bar_there)];
        let mut edges = Edges::default();
        edges.screens = kit::window::screens();
        let host = Host { icons: Icons::default(), edges, shared: Shared::make()?, taken: Vec::new(), helpers };
        HOST.set(Some(host));
        let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, TASKBAR, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        SetPropW(window, OURS, Some(HANDLE(window.0)))?;
        let _ = SendNotifyMessageW(HWND_BROADCAST, crate::desktop_is_back(), WPARAM(0), LPARAM(0));
        end_desktop(false);
        with(|host| host.helpers.iter_mut().filter(|helper| !(helper.is_there)()).for_each(Helper::start));
        greet();
        SetTimer(Some(window), ROUND, EVERY, None);
        crate::arrivals::ask_about_phones(window);
        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_front), 0, 0, WINEVENT_OUTOFCONTEXT);
        Ok(())
    }
}

/// Ends the sign-in picture as soon as there is a desktop to look at. Otherwise Windows waits for a while.
fn greet() {
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(|| {
        let since = Instant::now();
        while !is_desktop_there() && since.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(50));
        }
        unsafe {
            if let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, w!("ShellDesktopSwitchEvent")) {
                let _ = SetEvent(event);
                let _ = CloseHandle(event);
            }
        }
    });
}

/// Nothing that calls other programs may run in here: they could answer with a message of their own.
fn with<T>(job: impl FnOnce(&mut Host) -> T) -> Option<T> {
    HOST.with(|host| host.try_borrow_mut().ok()?.as_mut().map(job))
}

unsafe extern "system" fn on_message(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_COPYDATA => {
            let data = &*(l.0 as *const COPYDATASTRUCT);
            let bytes = if data.lpData.is_null() { &[] } else { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
            return LRESULT(match data.dwData {
                ABOUT_EDGES => asked(bytes),
                ABOUT_ICONS => {
                    let yes = with(|host| host.icons.told(bytes)).unwrap_or(false);
                    if yes {
                        SetTimer(Some(window), WRITE, SOON, None);
                    }
                    yes as isize
                }
                _ => 0,
            });
        }
        WM_TIMER if w.0 == WRITE => {
            let _ = KillTimer(Some(window), WRITE);
            write_down();
        }
        WM_TIMER => go_round(window),
        WM_DISPLAYCHANGE => {
            with(|host| host.edges.screens = kit::window::screens());
            share_out();
        }
        WM_DEVICECHANGE if w.0 as u32 == DBT_DEVICEARRIVAL => {
            crate::arrivals::letters(l.0 as *const u32).iter().for_each(|letter| crate::spawn(&["--arrived", &letter.to_string()]));
            if let Some(phone) = crate::arrivals::phone(l.0 as *const u32) {
                crate::spawn(&["--plugged-in", &phone]);
            }
            return LRESULT(1);
        }
        GIVE_BACK => leave(window),
        END => _ = DestroyWindow(window),
        WM_DESTROY => PostQuitMessage(0),
        // Programs close this window to shut Windows down, but nobody asked for that here.
        WM_CLOSE => {}
        _ => return DefWindowProcW(window, message, w, l),
    }
    LRESULT(0)
}

fn write_down() {
    with(|host| host.shared.write(&host.icons.slate));
    if let Ok(bar) = unsafe { FindWindowW(w!("ksuite"), w!("kshell bar")) } {
        let _ = unsafe { PostMessageW(Some(bar), news(), WPARAM(0), LPARAM(0)) };
    }
}

unsafe fn asked(bytes: &[u8]) -> isize {
    let Some(answer) = with(|host| host.edges.asked(bytes)) else { return 0 };
    if let Some(area) = answer.area {
        let long = |at| edges::number(bytes, at) as u64 | (edges::number(bytes, at + 4) as u64) << 32;
        let (memory, process) = (HANDLE(long(edges::MEMORY) as usize as *mut _), edges::number(bytes, edges::PROCESS));
        let back = SHLockShared(memory, process);
        if !back.is_null() {
            back.cast::<u8>().add(edges::AREA).cast::<RECT>().write_unaligned(area);
            let _ = SHUnlockShared(back);
        }
    }
    if answer.is_moved {
        let others = with(|host| host.edges.others(edges::number(bytes, 4) as i32 as isize)).unwrap_or_default();
        for (window, message) in others {
            let _ = PostMessageW(Some(window), message, WPARAM(ABN_POSCHANGED as usize), LPARAM(0));
        }
        share_out();
    }
    answer.yes
}

/// Tells Windows how much of each screen is left for maximised windows.
fn share_out() {
    for mut area in with(|host| host.edges.free()).unwrap_or_default() {
        let _ = unsafe { SystemParametersInfoW(SPI_SETWORKAREA, 0, Some((&raw mut area).cast()), Default::default()) };
    }
    // Every window hears of it, and one that hangs would hold up everybody else here if this waited.
    let _ = unsafe { SendNotifyMessageW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(SPI_SETWORKAREA.0 as usize), LPARAM(0)) };
}

fn go_round(window: HWND) {
    let (has_news, has_room) = with(|host| (host.icons.tidy(), host.edges.tidy())).unwrap_or_default();
    if has_news {
        write_down();
    }
    if has_room {
        share_out();
    }
    look_for_games();
    if with(|host| host.helpers.iter_mut().all(Helper::look_after)) == Some(false) {
        crate::claims::leave_shell();
        leave(window);
    }
}

unsafe extern "system" fn on_front(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    look_for_games();
}

/// Tells the bars on a screen when something starts or stops filling it.
fn look_for_games() {
    let Some(screens) = with(|host| host.edges.screens.clone()) else { return };
    let taken = kit::sight::taken(&screens);
    let told = with(|host| {
        let before = std::mem::replace(&mut host.taken, taken.clone());
        let changed = (0..screens.len()).filter(|i| before.get(*i).copied().unwrap_or(false) != taken[*i]);
        changed.flat_map(|i| host.edges.on(screens[i]).into_iter().map(move |bar| (bar, i))).collect::<Vec<_>>()
    });
    for ((window, message), i) in told.unwrap_or_default() {
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(ABN_FULLSCREENAPP as usize), LPARAM(taken[i] as isize)) };
    }
}

/// Makes room for Explorer. It only brings a desktop if nobody else has one.
fn leave(window: HWND) {
    crate::spaces::free();
    end_desktop(true);
    let _ = unsafe { DestroyWindow(window) };
    // Windows notices that the desktop is gone and starts what belongs there. A second Explorer would open a folder,
    // but one that runs without a taskbar is not the one that is needed.
    const TO_START: Duration = Duration::from_secs(4);
    const TO_BE_READY: Duration = Duration::from_secs(15);
    let since = Instant::now();
    while unsafe { FindWindowW(TASKBAR, None) }.is_err() {
        let patience = if crate::status::is_running(w!("explorer.exe")) { TO_BE_READY } else { TO_START };
        if since.elapsed() > patience {
            return start_explorer();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
