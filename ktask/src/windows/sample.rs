//! What Windows says about itself and everything that runs.

use crate::sample::{Process, Program};
use kit::program::{description, path_of};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::*;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemInformation::*;

/// How much memory is in use, and how much there is.
pub fn memory() -> (u64, u64) {
    let mut state = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    let _ = unsafe { GlobalMemoryStatusEx(&mut state) };
    (state.ullTotalPhys - state.ullAvailPhys, state.ullTotalPhys)
}

/// How much is free on the disk that matters most, and how large it is.
pub fn disk() -> (u64, u64) {
    let (mut free, mut all) = (0, 0);
    let _ = unsafe { GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut all), Some(&mut free)) };
    (free, all)
}

/// For how many seconds the PC has been running.
pub fn uptime() -> u64 {
    unsafe { GetTickCount64() / 1000 }
}

/// How many bytes have come and gone over the network.
pub fn traffic() -> Option<(u64, u64)> {
    let (mut table, mut total) = (std::ptr::null_mut(), (0, 0));
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Bit 0 marks real adapters; VPN and filter layers would count traffic twice.
        for row in rows.iter().filter(|row| row.InterfaceAndOperStatusFlags._bitfield & 1 != 0) {
            total.0 += row.InOctets;
            total.1 += row.OutOctets;
        }
        FreeMibTable(table as *const c_void);
    }
    Some(total)
}

/// All that runs.
#[derive(Default)]
pub struct Source {
    /// Cycles each process had used, and what the whole processor could have done by then.
    used: HashMap<u32, u64>,
    capacity: u64,
    known: HashMap<(u32, u64), (String, String)>,
    users: Users,
    buffer: Vec<u64>,
}

impl Source {
    /// Reads every process in one call, without opening any of them.
    pub fn read(&mut self) -> bool {
        if self.buffer.is_empty() {
            self.buffer = vec![0; 64 * 1024];
        }
        loop {
            let size = (self.buffer.len() * 8) as u32;
            let status = unsafe {
                NtQuerySystemInformation(SystemProcessInformation, self.buffer.as_mut_ptr() as *mut _, size, &mut 0)
            };
            match status {
                STATUS_INFO_LENGTH_MISMATCH => self.buffer.resize(self.buffer.len() * 2, 0),
                status => return status.is_ok(),
            }
        }
    }

    /// The processes of the last reading, without the one that stands for an idle processor.
    fn entries(&self) -> impl Iterator<Item = &ProcessEntry> {
        let mut next = Some(self.buffer.as_ptr() as *const u8);
        std::iter::from_fn(move || {
            let at = next?;
            let process = unsafe { &*(at as *const ProcessEntry) };
            next = (process.next != 0).then(|| unsafe { at.add(process.next as usize) });
            Some(process)
        })
        .filter(|process| process.id != 0)
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.entries().count()
    }

    /// Starts counting anew what each of them does.
    pub fn forget(&mut self) {
        self.used.clear();
    }

    /// What every process does, from the last reading.
    pub fn measure(&mut self) -> Vec<Process> {
        let now = kit::cpu::capacity();
        let span = now.wrapping_sub(std::mem::replace(&mut self.capacity, now)) as f64;
        let mut used = HashMap::with_capacity(self.used.len());
        let measured = |process: &ProcessEntry| {
            let id = process.id as u32;
            let name = unsafe { std::slice::from_raw_parts(process.name.Buffer.0, process.name.Length as usize / 2) };
            let worked = self.used.get(&id).map_or(0, |before| process.cycles.saturating_sub(*before));
            used.insert(id, process.cycles);
            Process {
                id,
                parent: process.parent as u32,
                file: if name.is_empty() { "System".into() } else { String::from_utf16_lossy(name) },
                cpu: (worked as f64 / span) as f32,
                memory: process.private_working_set as u64,
                threads: process.threads,
                handles: process.handles,
                started: process.started as u64,
                is_paused: process.is_paused(),
                ..Default::default()
            }
        };
        let all = self.entries().map(measured).collect();
        self.used = used;
        all
    }

    /// Where each process comes from and who runs it. Neither ever changes, so each is asked about once.
    pub fn name(&mut self, all: &mut [Process]) {
        let mut known = HashMap::with_capacity(all.len());
        let fresh = all.iter().any(|process| !self.known.contains_key(&(process.id, process.started)));
        let owners = if fresh { self.users.owners() } else { HashMap::new() };
        for process in all {
            let key = (process.id, process.started);
            let about = self.known.remove(&key).unwrap_or_else(|| (path_of(process.id), owners.get(&process.id).cloned().unwrap_or_default()));
            (process.path, process.user) = about.clone();
            known.insert(key, about);
        }
        self.known = known;
    }
}

/// SYSTEM_PROCESS_INFORMATION, whose fields the public headers leave out. Its threads follow it.
#[repr(C)]
struct ProcessEntry {
    next: u32,
    threads: u32,
    private_working_set: i64,
    _faults: [u32; 2],
    cycles: u64,
    started: i64,
    _times: [i64; 2],
    name: UNICODE_STRING,
    _priority: i32,
    id: usize,
    parent: usize,
    handles: u32,
    _session: u32,
    _sizes: [usize; 13],
    _traffic: [i64; 6],
}

/// SYSTEM_THREAD_INFORMATION.
#[repr(C)]
struct ThreadEntry {
    _times: [i64; 3],
    _waited: u32,
    _start: usize,
    _ids: [usize; 2],
    _priorities: [i32; 2],
    _switches: u32,
    state: u32,
    reason: u32,
}

const _: () = assert!(size_of::<ProcessEntry>() == 0x100 && size_of::<ThreadEntry>() == 0x50);

impl ProcessEntry {
    /// True if every thread waits because somebody told it to.
    fn is_paused(&self) -> bool {
        const WAITS: u32 = 5;
        const SUSPENDED: u32 = 5;
        let first = (&raw const *self).wrapping_add(1).cast::<ThreadEntry>();
        let threads = unsafe { std::slice::from_raw_parts(first, self.threads as usize) };
        !threads.is_empty() && threads.iter().all(|thread| thread.state == WAITS && thread.reason == SUSPENDED)
    }
}

/// The names of the people and services that run processes.
#[derive(Default)]
struct Users(HashMap<Vec<u8>, String>);

impl Users {
    /// Who runs which process. Windows keeps its own ones to itself.
    fn owners(&mut self) -> HashMap<u32, String> {
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        unsafe {
            if WTSEnumerateProcessesW(None, 0, 1, &mut list, &mut count).is_err() {
                return HashMap::new();
            }
            let known = std::slice::from_raw_parts(list, count as usize).iter().filter(|process| !process.pUserSid.is_invalid());
            let owners = known.map(|process| (process.ProcessId, self.name_of(process.pUserSid))).collect();
            WTSFreeMemory(list.cast());
            owners
        }
    }

    unsafe fn name_of(&mut self, user: PSID) -> String {
        let id = std::slice::from_raw_parts(user.0.cast::<u8>(), GetLengthSid(user) as usize).to_vec();
        self.0.entry(id).or_insert_with(|| {
            let (mut name, mut length) = ([0u16; 256], 256);
            let (mut domain, mut domain_length) = ([0u16; 256], 256);
            let (name_out, domain_out) = (Some(PWSTR(name.as_mut_ptr())), Some(PWSTR(domain.as_mut_ptr())));
            let found = LookupAccountSidW(None, user, name_out, &mut length, domain_out, &mut domain_length, &mut SID_NAME_USE::default());
            if found.is_ok() { String::from_utf16_lossy(&name[..length as usize]) } else { String::new() }
        }).clone()
    }
}

/// A readable name and the path of a program.
pub fn describe(program: &Program) -> (String, String) {
    let path = program.ids.iter().map(|id| path_of(*id)).find(|path| !path.is_empty()).unwrap_or_default();
    let plain = program.file.strip_suffix(".exe").unwrap_or(&program.file);
    let known = match plain.to_lowercase().as_str() {
        "svchost" => Some("Windows services"),
        "memcompression" => Some("Compressed memory"),
        "dwm" => Some("Desktop compositor"),
        "csrss" => Some("Windows session"),
        "conhost" | "openconsole" => Some("Console host"),
        _ => None,
    };
    let name = known.map(String::from).or_else(|| description(&path)).unwrap_or_else(|| plain.to_string());
    (name, path)
}

pub fn processor_name() -> String {
    let (mut text, mut size) = ([0u16; 128], 256);
    let key = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let into = Some(text.as_mut_ptr() as *mut _);
    let _ = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("ProcessorNameString"), RRF_RT_REG_SZ, None, into, Some(&mut size)) };
    let full = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1).min(128)]);
    let short = full.replace("(R)", "").replace("(TM)", "").replace("12th Gen ", "").replace("Intel ", "").replace("AMD ", "");
    short.split(" CPU").next().unwrap_or(&short).split(" @").next().unwrap_or(&short).trim().to_string()
}
