#![cfg_attr(not(test), windows_subsystem = "windows")]
//! The guard: looks at files that are written and programs that start, keeps an eye on what starts by itself,
//! and decides who may go online. Windows starts it as a service.

mod burst;
mod cage;
mod changes;
mod clock;
mod connections;
mod events;
mod filters;
mod guard;
mod hooks;
mod journal;
mod kept;
mod known;
mod line;
mod news;
mod process;
mod scanner;
mod server;
mod sniff;
mod starts;
mod sweep;
mod wall;

use guard::Guard;
use kguard::SERVICE;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, OnceLock};
use windows::core::*;
use windows::Win32::System::Services::*;

static GUARD: OnceLock<Arc<Guard>> = OnceLock::new();

fn main() {
    #[cfg(feature = "rehearse")]
    if let [home] = &std::env::args().skip(1).collect::<Vec<_>>()[..] {
        return run(home.into(), folder().join("kscan.exe"));
    }
    if std::env::args().nth(1).as_deref() == Some("--let-go") {
        // The service is about to leave, and nobody could loosen its filters any more.
        let _ = filters::Engine::open().and_then(|engine| engine.set(&[]));
        return;
    }
    let mut name: Vec<u16> = SERVICE.encode_utf16().chain([0]).collect();
    let table = [SERVICE_TABLE_ENTRYW { lpServiceName: PWSTR(name.as_mut_ptr()), lpServiceProc: Some(service) }, SERVICE_TABLE_ENTRYW::default()];
    let _ = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
}

fn folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|own| own.parent().map(PathBuf::from)).unwrap_or_default()
}

/// Everything that watches, until the service ends.
fn run(home: PathBuf, engine: PathBuf) {
    let guard = GUARD.get_or_init(|| Guard::open(home, engine)).clone();
    guard.watch();
    let _ = server::serve(&guard);
}

unsafe extern "system" fn service(_: u32, _: *mut PWSTR) {
    let Ok(handle) = RegisterServiceCtrlHandlerExW(&HSTRING::from(SERVICE), Some(told), None) else { return };
    say(handle, SERVICE_RUNNING);
    let _ = HANDLE.set(handle.0 as usize);
    run(folder().join("Guard"), folder().join("kscan.exe"));
    say(handle, SERVICE_STOPPED);
}

static HANDLE: OnceLock<usize> = OnceLock::new();

unsafe fn say(handle: SERVICE_STATUS_HANDLE, state: SERVICE_STATUS_CURRENT_STATE) {
    let controls = if state == SERVICE_RUNNING { SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN } else { 0 };
    let status = SERVICE_STATUS { dwServiceType: SERVICE_WIN32_OWN_PROCESS, dwCurrentState: state, dwControlsAccepted: controls, ..Default::default() };
    let _ = SetServiceStatus(handle, &status);
}

fn end() {
    if let Some(guard) = GUARD.get() {
        guard.is_ending.store(true, Relaxed);
        let _ = guard.known.save(&guard::edition(&guard.home));
    }
    starts::stop();
    if let Some(handle) = HANDLE.get() {
        unsafe { say(SERVICE_STATUS_HANDLE(*handle as *mut _), SERVICE_STOPPED) };
    }
}

unsafe extern "system" fn told(control: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    if control == SERVICE_CONTROL_STOP || control == SERVICE_CONTROL_SHUTDOWN {
        // Whoever asked wants an answer first. `main` returns once the service says that it has stopped.
        std::thread::spawn(end);
    }
    0
}
