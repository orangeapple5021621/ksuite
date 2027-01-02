//! What the desktop does when the bar is taken away, as virus protection can do by mistake. Nobody could reach
//! anything then, so Windows gets its own taskbar and desktop back.

use crate::native::shell;
use kit::program::{is_taken, path_of};
use kit::registry::{self, USER};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::{w, Owned, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, FindWindowW, GetWindowThreadProcessId, IsWindowVisible, ShowWindowAsync, SW_SHOWNOACTIVATE};

const BAR: &str = "kshell.exe";
/// Where Windows keeps what it starts at sign-in in place of Explorer.
const SIGN_IN: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const INSTALLED: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\K Suite";
const TASKBAR: PCWSTR = w!("Shell_TrayWnd");
/// A new version replaces the file, which is gone for a moment then.
const CALM: Duration = Duration::from_secs(3);

pub fn watch() {
    let Some(bar) = std::env::current_exe().ok().map(|own| own.with_file_name(BAR)) else { return };
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(move || loop {
        let is_running = lasts(Duration::from_secs(60));
        sleep(CALM);
        if !is_gone(&bar) {
            continue;
        }
        leave_sign_in();
        if !is_running {
            let _ = std::env::current_exe().and_then(|own| Command::new(own).arg("--alone").creation_flags(CREATE_NO_WINDOW.0).spawn());
            std::process::exit(0);
        }
    });
}

/// `--alone`: waits until Windows has its desktop again, or brings it, and says what happened.
pub fn make_room() {
    // Until the bar has wound down it starts the desktop again, which notices the same.
    let Some(_only) = only_one() else { return };
    // Windows mostly notices by itself that the desktop is gone, and a second Explorer would open a folder.
    if !comes(Duration::from_secs(8)) {
        let folder = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
        let _ = Command::new(format!(r"{folder}\explorer.exe")).current_dir(folder).spawn();
        comes(Duration::from_secs(20));
    }
    // It takes the front when it comes up.
    sleep(CALM);
    show_taskbar();
    explain();
}

/// The same where Explorer was the desktop all along. Its taskbar stays hidden when the bar is gone, at the next
/// sign-in too.
pub fn bring_out_the_taskbar() {
    let Some(_only) = only_one() else { return };
    let is_gone = std::env::current_exe().is_ok_and(|own| is_gone(&own.with_file_name(BAR)));
    // Without its file the bar can still be running, and then it is the one to use.
    let is_running = || unsafe { FindWindowW(w!("ksuite"), w!("kshell start")) }.is_ok();
    if is_gone && comes(Duration::from_secs(60)) && !is_running() && show_taskbar() {
        explain();
    }
}

fn only_one() -> Option<Owned<HANDLE>> {
    let only = unsafe { Owned::new(CreateMutexW(None, true, w!("Local\\ksuite makes room")).ok()?) };
    (unsafe { GetLastError() } != ERROR_ALREADY_EXISTS).then_some(only)
}

fn explain() {
    shell::say("Windows has its taskbar back", "The bar of K Suite is missing. Most likely virus protection took it for something bad. If you trust it, bring it back in Windows Security under \"Protection history\", or install K Suite again.");
}

/// Waits for the taskbar of Windows.
fn comes(patience: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < patience {
        if unsafe { FindWindowW(TASKBAR, None) }.is_ok() {
            return true;
        }
        sleep(Duration::from_millis(100));
    }
    false
}

/// Next to the bar it hides at the edge of the screen. The installer has written down whether it did so before.
/// Returns whether there was anything to do.
fn show_taskbar() -> bool {
    let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
    let hides = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut bar) } as u32 & ABS_AUTOHIDE != 0 && registry::number(USER, INSTALLED, "TaskbarHides") != Some(1);
    if hides {
        unsafe { SHAppBarMessage(ABM_SETSTATE, &mut bar) };
    }
    let mut was_hidden = false;
    for class in [TASKBAR, w!("Shell_SecondaryTrayWnd")] {
        let mut last = None;
        while let Ok(taskbar) = unsafe { FindWindowExW(None, last, class, None) } {
            if !unsafe { IsWindowVisible(taskbar) }.as_bool() {
                was_hidden = true;
                let _ = unsafe { ShowWindowAsync(taskbar, SW_SHOWNOACTIVATE) };
            }
            last = Some(taskbar);
        }
    }
    hides || was_hidden
}

fn is_gone(bar: &Path) -> bool {
    is_taken(bar) && {
        sleep(CALM);
        is_taken(bar)
    }
}

/// Otherwise nothing at all would come up at the next sign-in.
fn leave_sign_in() {
    if registry::string(USER, SIGN_IN, "Shell").is_some_and(|shell| shell.to_lowercase().contains(BAR)) {
        registry::forget(SIGN_IN, "Shell");
    }
}

/// Waits for as long as the program that keeps the bar going is there. Returns false if it has ended before that.
fn lasts(time: Duration) -> bool {
    let mut id = 0;
    unsafe {
        let window = FindWindowW(TASKBAR, None).unwrap_or_default();
        GetWindowThreadProcessId(window, Some(&mut id));
        let Some(program) = OpenProcess(PROCESS_SYNCHRONIZE, false, id).ok().filter(|_| path_of(id).to_lowercase().ends_with(BAR)) else { return false };
        let has_ended = WaitForSingleObject(program, time.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(program);
        !has_ended
    }
}
