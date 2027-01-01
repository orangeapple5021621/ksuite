//! Our own guard: a service that lies where only administrators can change it, and the library that lets it
//! read scripts before they run.

use crate::change::{text, Change};
use crate::machine::folder;
use kguard::{talk, SERVICE};
use std::os::windows::process::CommandExt;
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::ERROR_SERVICE_EXISTS;
use windows::Win32::System::Services::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

const PROGRAM: &str = "kguard.exe";
const READER: &str = "kamsi.dll";
/// The same for programs with 32 bits.
const OLD_READER: &str = "kamsi32.dll";
pub const COPIES: [&str; 4] = [PROGRAM, "kscan.exe", READER, OLD_READER];
/// `CLASS` in `kamsi/src/lib.rs`.
const CLASS: &str = "{3D1F8A64-7B0E-4C55-9A53-2F6F5F4B8C21}";
const ABOUT: PCWSTR = w!("Looks after files, programs, scripts and connections. Settings, page Guard, says what it does.");

pub fn changes() -> Vec<Change> {
    // Programs with 32 bits have a list of their own.
    let lists = [r"SOFTWARE\Microsoft", r"SOFTWARE\WOW6432Node\Microsoft"];
    let mut changes = lists.map(|list| text(true, &format!(r"{list}\AMSI\Providers\{CLASS}"), "", "K Suite Guard")).to_vec();
    for (classes, file) in [(r"SOFTWARE\Classes\CLSID", READER), (r"SOFTWARE\Classes\WOW6432Node\CLSID", OLD_READER)] {
        changes.push(Change::Key(format!(r"{classes}\{CLASS}")));
        let key = format!(r"{classes}\{CLASS}\InprocServer32");
        changes.push(text(true, &key, "", &folder().join(file).to_string_lossy()));
        changes.push(text(true, &key, "ThreadingModel", "Both"));
    }
    changes
}

unsafe fn open(rights: u32) -> Result<Owned<SC_HANDLE>> {
    let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
    OpenServiceW(*manager, &HSTRING::from(SERVICE), rights).map(|service| Owned::new(service))
}

/// Before its files are exchanged.
pub fn halt() {
    unsafe {
        let Ok(service) = open(SERVICE_STOP | SERVICE_QUERY_STATUS) else { return };
        let mut status = SERVICE_STATUS::default();
        let _ = ControlService(*service, SERVICE_CONTROL_STOP, &mut status);
        for _ in 0..50 {
            if QueryServiceStatus(*service, &mut status).is_err() || status.dwCurrentState == SERVICE_STOPPED {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Sets the service up and starts it. Returns once it answers.
pub fn start() -> Result<()> {
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CREATE_SERVICE)?);
        let program = HSTRING::from(format!("\"{}\"", folder().join(PROGRAM).display()));
        let made = CreateServiceW(*manager, &HSTRING::from(SERVICE), w!("K Suite Guard"), SERVICE_ALL_ACCESS, SERVICE_WIN32_OWN_PROCESS, SERVICE_AUTO_START, SERVICE_ERROR_NORMAL, &program, None, None, w!("BFE\0"), None, None);
        let service = match made {
            Err(problem) if problem.code() == ERROR_SERVICE_EXISTS.to_hresult() => open(SERVICE_ALL_ACCESS)?,
            made => Owned::new(made?),
        };
        let about = SERVICE_DESCRIPTIONW { lpDescription: PWSTR(ABOUT.0 as *mut _) };
        ChangeServiceConfig2W(*service, SERVICE_CONFIG_DESCRIPTION, Some((&raw const about).cast()))?;
        // If something makes it fall over, it is back after a second.
        let mut again = [SC_ACTION { Type: SC_ACTION_RESTART, Delay: 1000 }; 3];
        let care = SERVICE_FAILURE_ACTIONSW { dwResetPeriod: 86_400, cActions: again.len() as u32, lpsaActions: again.as_mut_ptr(), ..Default::default() };
        ChangeServiceConfig2W(*service, SERVICE_CONFIG_FAILURE_ACTIONS, Some((&raw const care).cast()))?;
        StartServiceW(*service, None)?;
    }
    for _ in 0..50 {
        if talk::is_there() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Error::new(windows::Win32::Foundation::E_FAIL, "the guard does not answer"))
}

/// Takes the service away. What it wrote into Windows' filter for the network goes too, or nobody could
/// loosen it any more.
pub fn end() {
    halt();
    let _ = std::process::Command::new(folder().join(PROGRAM)).arg("--let-go").creation_flags(CREATE_NO_WINDOW.0).status();
    unsafe {
        if let Ok(service) = open(DELETE_RIGHT) {
            let _ = DeleteService(*service);
        }
    }
}

const DELETE_RIGHT: u32 = 0x0001_0000;

/// Takes away what it has written down. What it has put away stays with it, unless nobody is left who could bring it back.
pub fn forget(is_all: bool) {
    let home = folder().join("Guard");
    if is_all || std::fs::read_dir(home.join("Kept")).map_or(true, |mut kept| kept.next().is_none()) {
        let _ = std::fs::remove_dir_all(home);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_of_programs_find_the_reader() {
        let changes: Vec<String> = changes().iter().map(Change::place).collect();
        assert_eq!(changes.len(), 8);
        assert_eq!(changes.iter().filter(|place| place.contains("WOW6432Node")).count(), 4);
        assert_eq!(changes.iter().filter(|place| place.contains(r"AMSI\Providers\{3D1F8A64")).count(), 2);
    }
}
