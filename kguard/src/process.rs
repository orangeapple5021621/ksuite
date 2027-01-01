//! Holds, lets go and ends running programs.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Threading::*;

windows::core::link!("ntdll.dll" "system" fn NtSuspendProcess(process: HANDLE) -> NTSTATUS);
windows::core::link!("ntdll.dll" "system" fn NtResumeProcess(process: HANDLE) -> NTSTATUS);

type CreateChange = unsafe extern "system" fn(*mut HANDLE, u32, *const c_void, HANDLE, u64) -> NTSTATUS;
type Change = unsafe extern "system" fn(HANDLE, HANDLE, u32, *const c_void, usize, u64) -> NTSTATUS;

pub fn path(id: u32) -> Option<PathBuf> {
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?);
        let (mut name, mut size) = ([0u16; 1024], 1024);
        QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(name.as_mut_ptr()), &mut size).ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&name[..size as usize])))
    }
}

/// How many bytes it has written so far.
pub fn written(id: u32) -> Option<u64> {
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?);
        let mut counts = IO_COUNTERS::default();
        GetProcessIoCounters(*process, &mut counts).ok()?;
        Some(counts.WriteTransferCount)
    }
}

pub fn all() -> Vec<u32> {
    let mut ids = Vec::new();
    unsafe {
        let Ok(list) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map(|list| Owned::new(list)) else { return ids };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*list, &mut entry);
        while more.is_ok() {
            ids.push(entry.th32ProcessID);
            more = Process32NextW(*list, &mut entry);
        }
    }
    ids
}

/// Whether this lies where the guard itself does. Only administrators can put something there.
pub fn is_ours(program: &Path) -> bool {
    std::env::current_exe().is_ok_and(|own| own.parent() == program.parent())
}

/// Whether the PC would crash or stand still without it.
unsafe fn is_needed(id: u32, process: HANDLE) -> bool {
    let mut is_critical = BOOL(1);
    id == std::process::id() || IsProcessCritical(process, &mut is_critical).is_err() || is_critical.as_bool()
}

/// Ends every process of this program, except those that are needed. Returns how many there were.
pub fn end(program: &Path) -> usize {
    let is_it = |id: &u32| path(*id).is_some_and(|path| path.as_os_str().eq_ignore_ascii_case(program.as_os_str()));
    all().into_iter().filter(is_it).filter(|id| unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, false, *id).map(|process| Owned::new(process)) else { return false };
        !is_needed(*id, *process) && TerminateProcess(*process, 1).is_ok()
    }).count()
}

/// Stands still as long as this exists.
pub struct Held {
    process: Owned<HANDLE>,
    /// Windows 11 lets it go on by itself once this is closed, also if the guard falls over.
    change: Option<Owned<HANDLE>>,
}

unsafe impl Send for Held {}

impl Held {
    pub fn new(id: u32) -> Option<Self> {
        unsafe {
            let process = Owned::new(OpenProcess(PROCESS_SUSPEND_RESUME | PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?);
            if is_needed(id, *process) {
                return None;
            }
            if let Some(change) = suspend(*process) {
                return Some(Self { process, change: Some(change) });
            }
            NtSuspendProcess(*process).is_ok().then_some(Self { process, change: None })
        }
    }
}

unsafe fn suspend(process: HANDLE) -> Option<Owned<HANDLE>> {
    const SUSPEND: u32 = 0;
    const ALL_OF_IT: u32 = 0x0200_0000;
    let ntdll = GetModuleHandleW(w!("ntdll.dll")).ok()?;
    let create: CreateChange = std::mem::transmute(GetProcAddress(ntdll, s!("NtCreateProcessStateChange"))?);
    let make: Change = std::mem::transmute(GetProcAddress(ntdll, s!("NtChangeProcessState"))?);
    let mut change = HANDLE::default();
    create(&mut change, ALL_OF_IT, std::ptr::null(), process, 0).ok().ok()?;
    let change = Owned::new(change);
    make(*change, process, SUSPEND, std::ptr::null(), 0, 0).is_ok().then_some(change)
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.change.is_none() {
            let _ = unsafe { NtResumeProcess(*self.process) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_never_holds_or_ends_itself() {
        assert!(Held::new(std::process::id()).is_none());
        assert_eq!(end(&std::env::current_exe().unwrap()), 0);
        assert!(is_ours(&std::env::current_exe().unwrap().with_file_name("other.exe")) && !is_ours(Path::new(r"C:\Windows\explorer.exe")));
    }
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc::channel;
    use std::time::Duration;

    #[test]
    fn whoever_is_held_stands_still_and_goes_on() {
        let mut child = Command::new("cmd").args(["/q", "/k", "prompt $s"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let (mut to, from) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        let (said, hears) = channel();
        std::thread::spawn(move || from.lines().map_while(|line| line.ok()).filter(|line| line.contains("heard")).for_each(|line| _ = said.send(line)));
        writeln!(to, "echo heard").unwrap();
        hears.recv_timeout(Duration::from_secs(10)).unwrap();
        let held = Held::new(child.id()).unwrap();
        writeln!(to, "echo heard again").unwrap();
        assert!(hears.recv_timeout(Duration::from_millis(400)).is_err());
        drop(held);
        assert!(hears.recv_timeout(Duration::from_secs(10)).unwrap().contains("again"));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    fn only_the_program_that_is_meant_ends() {
        let place = std::env::temp_dir().join(format!("kguard end {}.exe", std::process::id()));
        std::fs::copy(r"C:\Windows\System32\cmd.exe", &place).unwrap();
        let start = |program: &Path| Command::new(program).arg("/k").stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let (mut meant, mut other) = (start(&place), start(Path::new("cmd")));
        assert_eq!(end(&place), 1);
        assert!(meant.wait().is_ok() && other.try_wait().unwrap().is_none());
        assert_eq!(end(&std::env::current_exe().unwrap()), 0, "never itself");
        other.kill().unwrap();
        other.wait().unwrap();
        std::fs::remove_file(place).unwrap();
    }
}
