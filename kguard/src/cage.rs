//! Starts the program that looks into files so that it can do nothing else. Whoever reads dangerous files
//! can be tricked by one, so it has no rights of its own, may not write anywhere or start anything, and ends
//! with the guard.

use std::fs::File;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::Path;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::*;

/// Enough for the largest files, and an end to those that unpack without one.
const MOST_MEMORY: usize = 1500 << 20;

pub struct Caged {
    pub to: File,
    pub from: File,
    process: OwnedHandle,
    _job: OwnedHandle,
}

unsafe fn own(handle: HANDLE) -> OwnedHandle {
    OwnedHandle::from_raw_handle(handle.0)
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    use std::os::windows::io::AsRawHandle;
    HANDLE(handle.as_raw_handle())
}

impl Caged {
    pub fn start(program: &Path, words: &[&str], priority: PROCESS_CREATION_FLAGS) -> Result<Self> {
        unsafe {
            let (theirs_in, to) = pipe(true)?;
            let (from, theirs_out) = pipe(false)?;
            let job = job()?;
            let token = token()?;
            let line = std::iter::once(program.to_string_lossy().as_ref()).chain(words.iter().copied()).map(|word| format!("\"{word}\"")).collect::<Vec<_>>().join(" ");
            let mut line: Vec<u16> = line.encode_utf16().chain([0]).collect();

            let mut size = 0;
            let _ = InitializeProcThreadAttributeList(None, 2, None, &mut size);
            let mut room = vec![0usize; size.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(room.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), 2, None, &mut size)?;
            // Nothing else that happens to be open here goes along.
            let handles = [raw(&theirs_in), raw(&theirs_out)];
            UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, Some(handles.as_ptr().cast()), size_of_val(&handles), None, None)?;
            let policy = POLICY;
            UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize, Some((&raw const policy).cast()), size_of_val(&policy), None, None)?;
            let start = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW { cb: size_of::<STARTUPINFOEXW>() as u32, dwFlags: STARTF_USESTDHANDLES, hStdInput: handles[0], hStdOutput: handles[1], hStdError: handles[1], ..Default::default() },
                lpAttributeList: list,
            };
            let mut made = PROCESS_INFORMATION::default();
            let flags = CREATE_NO_WINDOW | CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT | priority;
            let started = CreateProcessAsUserW(Some(raw(&token)), &HSTRING::from(program.as_os_str()), Some(PWSTR(line.as_mut_ptr())), None, None, true, flags, None, None, &start.StartupInfo, &mut made);
            DeleteProcThreadAttributeList(list);
            started?;
            let (process, thread) = (own(made.hProcess), own(made.hThread));
            if let Err(problem) = AssignProcessToJobObject(raw(&job), raw(&process)) {
                let _ = TerminateProcess(raw(&process), 1);
                return Err(problem);
            }
            ResumeThread(raw(&thread));
            Ok(Self { to: File::from(to), from: File::from(from), process, _job: job })
        }
    }

    pub fn end(&self) {
        let _ = unsafe { TerminateProcess(raw(&self.process), 1) };
    }
}

/// No old plug-ins of other programs, no libraries from the network or from places where anybody may write.
const POLICY: u64 = 1 << 32 | 1 << 52 | 1 << 56 | 1 << 60;

/// The end that goes to the other program, and ours, in the order in which bytes run.
unsafe fn pipe(is_input: bool) -> Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    CreatePipe(&mut read, &mut write, None, 1 << 16)?;
    let ends = (own(read), own(write));
    SetHandleInformation(raw(if is_input { &ends.0 } else { &ends.1 }), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
    Ok(ends)
}

unsafe fn job() -> Result<OwnedHandle> {
    let job = own(CreateJobObjectW(None, None)?);
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.ProcessMemoryLimit = MOST_MEMORY;
    SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32)?;
    Ok(job)
}

/// The guard's own rights without any privilege, and marked as the least trusted.
unsafe fn token() -> Result<OwnedHandle> {
    let mut whole = HANDLE::default();
    OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT, &mut whole)?;
    let (whole, mut less) = (own(whole), HANDLE::default());
    CreateRestrictedToken(raw(&whole), DISABLE_MAX_PRIVILEGE, None, None, None, &mut less)?;
    let less = own(less);
    let mut low = [0u64; 9];
    let (low, mut size) = (PSID(low.as_mut_ptr().cast()), size_of::<[u64; 9]>() as u32);
    CreateWellKnownSid(WinLowLabelSid, None, Some(low), &mut size)?;
    let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: low, Attributes: SE_GROUP_INTEGRITY as u32 } };
    SetTokenInformation(raw(&less), TokenIntegrityLevel, (&raw const label).cast(), size_of_val(&label) as u32 + GetLengthSid(low))?;
    Ok(less)
}
