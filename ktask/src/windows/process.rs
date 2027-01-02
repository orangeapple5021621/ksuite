//! Looks at one process and changes it.

use crate::process::{About, Change};
use crate::sample::Process;
use kit::program::description;
use windows::core::*;
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;

/// From patient to pushy. The one above "High" can freeze the mouse, so it is left out.
pub const PRIORITIES: [(&str, PROCESS_CREATION_FLAGS); 5] = [
    ("Lowest", IDLE_PRIORITY_CLASS),
    ("Low", BELOW_NORMAL_PRIORITY_CLASS),
    ("Normal", NORMAL_PRIORITY_CLASS),
    ("Raised", ABOVE_NORMAL_PRIORITY_CLASS),
    ("High", HIGH_PRIORITY_CLASS),
];

impl About {
    pub fn read(process: &Process, all: &[Process]) -> Self {
        let handle = open(process, PROCESS_QUERY_LIMITED_INFORMATION);
        let mut facts = vec![format!("Started {}", moment(process.started))];
        // The id of a parent that is gone may belong to a younger process by now.
        let parent = all.iter().find(|other| other.id == process.parent && other.started <= process.started);
        facts.extend(parent.map(|parent| format!("by {}", parent.file)));
        let mut about = Self { title: description(&process.path).unwrap_or_default(), ..Default::default() };
        if let Some(handle) = &handle {
            unsafe {
                about.command = command_line(**handle).unwrap_or_default();
                facts.extend(bits(**handle).map(String::from));
                facts.extend(is_elevated(**handle).filter(|yes| *yes).map(|_| "as administrator".into()));
            }
        }
        facts.push(format!("{} handles", process.handles));
        about.facts = facts.join("  \u{B7}  ");
        about.refresh(process);
        about
    }

    /// Reads again what can change while it is looked at.
    pub fn refresh(&mut self, process: &Process) {
        let Some(handle) = open(process, PROCESS_QUERY_LIMITED_INFORMATION) else { return };
        unsafe {
            let class = GetPriorityClass(*handle);
            self.priority = PRIORITIES.iter().position(|(_, one)| one.0 == class);
            let (mut mine, mut every) = (0, 0);
            let read = GetProcessAffinityMask(*handle, &mut mine, &mut every).is_ok();
            self.cores = cores().iter().position(|(_, mask)| read && mine == mask & every);
        }
    }
}

/// The kinds of core this processor has and which ones they are. Just one entry if they are all alike.
pub fn cores() -> &'static [(&'static str, usize)] {
    static CORES: std::sync::OnceLock<Vec<(&str, usize)>> = std::sync::OnceLock::new();
    CORES.get_or_init(|| {
        let classes = unsafe { classes() };
        let of = |class: u8| classes.iter().filter(|(_, own)| *own == class).fold(0, |mask, (core, _)| mask | 1 << core);
        let (low, high) = (classes.iter().map(|c| c.1).min().unwrap_or(0), classes.iter().map(|c| c.1).max().unwrap_or(0));
        let mut kinds = vec![("All", usize::MAX)];
        if low < high {
            kinds.extend([("Fast", of(high)), ("Frugal", of(low))]);
        }
        kinds
    })
}

/// Every core and how fast its kind is.
unsafe fn classes() -> Vec<(u8, u8)> {
    let mut size = 0;
    let _ = GetSystemCpuSetInformation(None, 0, &mut size, None, None);
    let mut sets = vec![0u64; size as usize / 8 + 1];
    if !GetSystemCpuSetInformation(Some(sets.as_mut_ptr().cast()), size, &mut size, None, None).as_bool() {
        return Vec::new();
    }
    let (mut found, mut at) = (Vec::new(), 0);
    while at < size as usize {
        let set = &*sets.as_ptr().cast::<u8>().add(at).cast::<SYSTEM_CPU_SET_INFORMATION>();
        let core = set.Anonymous.CpuSet;
        // A process lives in one group of 64 cores, and home PCs have only one.
        if core.Group == 0 && core.LogicalProcessorIndex < 64 {
            found.push((core.LogicalProcessorIndex, core.EfficiencyClass));
        }
        at += set.Size.max(8) as usize;
    }
    found
}

/// Whether it is still there, and its id belongs to nobody else by now.
pub fn is_still(process: &Process) -> bool {
    open(process, PROCESS_QUERY_LIMITED_INFORMATION).is_some()
}

/// Opens a process, unless its id belongs to another one by now.
fn open(process: &Process, rights: PROCESS_ACCESS_RIGHTS) -> Option<Owned<HANDLE>> {
    unsafe {
        let handle = Owned::new(OpenProcess(rights | PROCESS_QUERY_LIMITED_INFORMATION, false, process.id).ok()?);
        (started(*handle)? == process.started).then_some(handle)
    }
}

unsafe fn started(process: HANDLE) -> Option<u64> {
    let mut times = [FILETIME::default(); 4];
    let [made, ended, kernel, user] = &mut times;
    GetProcessTimes(process, made, ended, kernel, user).ok()?;
    Some((made.dwHighDateTime as u64) << 32 | made.dwLowDateTime as u64)
}

unsafe fn command_line(process: HANDLE) -> Option<String> {
    let mut buffer = vec![0u64; 8 * 1024 + 2];
    let size = (buffer.len() * 8) as u32;
    NtQueryInformationProcess(process, ProcessCommandLineInformation, buffer.as_mut_ptr().cast(), size, &mut 0).ok().ok()?;
    let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
    let units = std::slice::from_raw_parts(text.Buffer.0, text.Length as usize / 2);
    Some(String::from_utf16_lossy(units).trim().to_string())
}

unsafe fn bits(process: HANDLE) -> Option<&'static str> {
    let (mut guest, mut host) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
    IsWow64Process2(process, &mut guest, Some(&mut host)).ok()?;
    Some(if guest == IMAGE_FILE_MACHINE_UNKNOWN { "64-bit" } else { "32-bit" })
}

unsafe fn is_elevated(process: HANDLE) -> Option<bool> {
    let mut token = Owned::new(HANDLE::default());
    OpenProcessToken(process, TOKEN_QUERY, &mut *token).ok()?;
    let (mut rights, mut size) = (TOKEN_ELEVATION::default(), 0);
    GetTokenInformation(*token, TokenElevation, Some((&raw mut rights).cast()), size_of::<TOKEN_ELEVATION>() as u32, &mut size).ok()?;
    Some(rights.TokenIsElevated != 0)
}

/// The day and time, or only the time if it is from today.
fn moment(time: u64) -> String {
    let file = FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 };
    let (mut world, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        let _ = windows::Win32::System::Time::FileTimeToSystemTime(&file, &mut world);
        let _ = windows::Win32::System::Time::SystemTimeToTzSpecificLocalTime(None, &world, &mut here);
        crate::view::moment(&here, &GetLocalTime())
    }
}

/// False if that needs more rights.
pub fn make(process: &Process, change: Change) -> bool {
    windows::core::link!("ntdll.dll" "system" fn NtSuspendProcess(process: HANDLE) -> NTSTATUS);
    windows::core::link!("ntdll.dll" "system" fn NtResumeProcess(process: HANDLE) -> NTSTATUS);
    let right = if matches!(change, Change::Pause(_)) { PROCESS_SUSPEND_RESUME } else { PROCESS_SET_INFORMATION };
    let Some(handle) = open(process, right) else { return false };
    unsafe {
        match change {
            Change::Priority(to) => PRIORITIES.get(to).is_some_and(|(_, class)| SetPriorityClass(*handle, *class).is_ok()),
            Change::Cores(to) => {
                let (mut mine, mut every) = (0, 0);
                let read = GetProcessAffinityMask(*handle, &mut mine, &mut every).is_ok();
                cores().get(to).is_some_and(|(_, mask)| read && SetProcessAffinityMask(*handle, mask & every).is_ok())
            }
            Change::Pause(true) => NtSuspendProcess(*handle).is_ok(),
            Change::Pause(false) => NtResumeProcess(*handle).is_ok(),
        }
    }
}
