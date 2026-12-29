//! Readings for the overview and the process list, taken with a few cheap system calls.

use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Instant;
use kit::cpu::Processor;
use kit::gpu::Gpu;
use kit::program::{description, path_of};
use windows::core::*;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::SystemInformation::*;

pub const HISTORY: usize = 60;

#[derive(Default)]
pub struct Overview {
    pub processor: String,
    pub cpu: f32,
    pub history: Vec<f32>,
    pub memory_used: u64,
    pub memory_total: u64,
    pub gpu: f32,
    pub gpu_heat: Option<f32>,
    pub disk_free: u64,
    pub disk_total: u64,
    pub down: u64,
    pub up: u64,
    pub uptime: u64,
    pub processes: usize,
}

/// What the window is looking at. Everything else is left unread.
#[derive(Clone, Copy, PartialEq)]
pub enum Focus {
    Overview,
    Programs,
    Processes,
    Nothing,
}

/// All processes that share a program name.
#[derive(Clone, Default)]
pub struct Program {
    pub file: String,
    pub path: String,
    pub name: String,
    pub ids: Vec<u32>,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Clone, Default)]
pub struct Process {
    pub id: u32,
    pub parent: u32,
    pub file: String,
    pub path: String,
    pub user: String,
    pub cpu: f32,
    pub memory: u64,
    pub threads: u32,
    pub handles: u32,
    /// When it started, in the units of a FILETIME. With the id this tells every process apart.
    pub started: u64,
    pub is_paused: bool,
}

#[derive(Default)]
pub struct Sampler {
    pub overview: Overview,
    pub programs: Vec<Program>,
    pub processes: Vec<Process>,
    processor: Processor,
    /// Cycles each process had used, and what the whole processor could have done by then.
    used: HashMap<u32, u64>,
    capacity: u64,
    names: HashMap<String, (String, String)>,
    known: HashMap<(u32, u64), (String, String)>,
    users: Users,
    traffic: Option<(u64, u64)>,
    gpu: Option<Gpu>,
    last: Option<Instant>,
    buffer: Vec<u64>,
}

impl Sampler {
    pub fn new() -> Self {
        let mut sampler = Self { gpu: Gpu::find(), ..Default::default() };
        sampler.overview.processor = processor_name();
        sampler.overview.history = vec![0.0; HISTORY];
        sampler
    }

    /// The graphics card takes longer to answer than everything else together.
    pub fn sample(&mut self, focus: Focus) {
        let now = Instant::now();
        let seconds = self.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
        self.load();
        self.memory();
        self.network(seconds);
        let o = &mut self.overview;
        if let Some(gpu) = self.gpu.as_mut().filter(|_| focus == Focus::Overview) {
            (o.gpu, o.gpu_heat) = (gpu.load(), gpu.heat());
        }
        let _ = unsafe { GetDiskFreeSpaceExW(w!("C:\\"), None, Some(&mut o.disk_total), Some(&mut o.disk_free)) };
        o.uptime = unsafe { GetTickCount64() } / 1000;
        if !self.read_processes() {
            return;
        }
        self.overview.processes = self.entries().count();
        if matches!(focus, Focus::Programs | Focus::Processes) {
            self.measure();
        } else {
            self.used.clear();
        }
        match focus {
            Focus::Programs => self.group(),
            Focus::Processes => self.name(),
            _ => {}
        }
    }

    fn load(&mut self) {
        if let Some(load) = self.processor.load() {
            self.overview.cpu = load;
            self.overview.history.remove(0);
            self.overview.history.push(load);
        }
    }

    fn memory(&mut self) {
        let mut state = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        let _ = unsafe { GlobalMemoryStatusEx(&mut state) };
        self.overview.memory_total = state.ullTotalPhys;
        self.overview.memory_used = state.ullTotalPhys - state.ullAvailPhys;
    }

    fn network(&mut self, seconds: f32) {
        let mut table = std::ptr::null_mut();
        let mut total = (0, 0);
        unsafe {
            if GetIfTable2(&mut table).is_err() {
                return;
            }
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            // Bit 0 marks real adapters; VPN and filter layers would count traffic twice.
            for row in rows.iter().filter(|row| row.InterfaceAndOperStatusFlags._bitfield & 1 != 0) {
                total.0 += row.InOctets;
                total.1 += row.OutOctets;
            }
            FreeMibTable(table as *const c_void);
        }
        if let Some(before) = self.traffic.replace(total).filter(|_| seconds > 0.0) {
            self.overview.down = (total.0.saturating_sub(before.0) as f32 / seconds) as u64;
            self.overview.up = (total.1.saturating_sub(before.1) as f32 / seconds) as u64;
        }
    }

    /// Reads every process in one call, without opening any of them.
    fn read_processes(&mut self) -> bool {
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

    /// What every process does, from the last reading.
    fn measure(&mut self) {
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
        self.processes = self.entries().map(measured).collect();
        self.used = used;
    }

    /// Where each process comes from and who runs it. Neither ever changes, so each is asked about once.
    fn name(&mut self) {
        let mut known = HashMap::with_capacity(self.processes.len());
        let fresh = self.processes.iter().any(|process| !self.known.contains_key(&(process.id, process.started)));
        let owners = if fresh { self.users.owners() } else { HashMap::new() };
        for process in &mut self.processes {
            let key = (process.id, process.started);
            let about = self.known.remove(&key).unwrap_or_else(|| (path_of(process.id), owners.get(&process.id).cloned().unwrap_or_default()));
            (process.path, process.user) = about.clone();
            known.insert(key, about);
        }
        self.known = known;
    }

    /// Adds the processes up by program.
    fn group(&mut self) {
        let mut found: HashMap<String, Program> = HashMap::new();
        for process in &self.processes {
            let new = || Program { file: process.file.clone(), ..Default::default() };
            let program = found.entry(process.file.to_lowercase()).or_insert_with(new);
            program.ids.push(process.id);
            program.memory += process.memory;
            program.cpu += process.cpu;
        }
        self.programs = found.into_values().collect();
        // Looking a program up reads its file. The largest go first and the rest follow in
        // the next readings, so the window never waits for all of them.
        let start = Instant::now();
        self.programs.sort_by_key(|program| std::cmp::Reverse(program.memory));
        for program in &mut self.programs {
            if let Some(known) = self.names.get(&program.file) {
                (program.name, program.path) = known.clone();
            } else if start.elapsed().as_millis() < 25 {
                (program.name, program.path) = describe(program);
                self.names.insert(program.file.clone(), (program.name.clone(), program.path.clone()));
            } else {
                program.name = program.file.trim_end_matches(".exe").to_string();
            }
        }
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
fn describe(program: &Program) -> (String, String) {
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

fn processor_name() -> String {
    let (mut text, mut size) = ([0u16; 128], 256);
    let key = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    let into = Some(text.as_mut_ptr() as *mut _);
    let _ = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("ProcessorNameString"), RRF_RT_REG_SZ, None, into, Some(&mut size)) };
    let full = String::from_utf16_lossy(&text[..(size as usize / 2).saturating_sub(1).min(128)]);
    let short = full.replace("(R)", "").replace("(TM)", "").replace("12th Gen ", "").replace("Intel ", "").replace("AMD ", "");
    short.split(" CPU").next().unwrap_or(&short).split(" @").next().unwrap_or(&short).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_make_sense() {
        let _alone = crate::ALONE.lock();
        let mut sampler = Sampler::new();
        let start = Instant::now();
        sampler.sample(Focus::Programs);
        println!("the first reading takes {} ms", start.elapsed().as_millis());
        let work = std::thread::spawn(|| {
            let start = Instant::now();
            while start.elapsed().as_millis() < 600 {
                std::hint::spin_loop();
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(500));
        sampler.sample(Focus::Programs);
        work.join().unwrap();
        let o = &sampler.overview;
        assert!((0.0..=1.0).contains(&o.cpu) && (0.0..=1.0).contains(&o.gpu));
        assert!(o.memory_used > 0 && o.memory_used < o.memory_total);
        assert!(o.disk_free > 0 && o.disk_free < o.disk_total);
        assert!(!o.processor.is_empty());
        assert!(sampler.programs.len() > 20);
        let listed: usize = sampler.programs.iter().map(|p| p.ids.len()).sum();
        assert_eq!(o.processes, listed);
        let me = std::process::id();
        let own = sampler.programs.iter().find(|p| p.ids.contains(&me)).expect("this test is a process too");
        assert!(own.memory > 100_000 && own.memory < 500_000_000);
        let one_core = 1.0 / std::thread::available_parallelism().unwrap().get() as f32;
        println!("{:.2} cores for one busy thread", own.cpu / one_core);
        assert!((0.7..1.6).contains(&(own.cpu / one_core)), "one busy core shows as {} cores", own.cpu / one_core);
        assert!(o.cpu > 0.7 * one_core, "the processor shows {}", o.cpu);
        let total: f32 = sampler.programs.iter().map(|p| p.cpu).sum();
        assert!(total <= 1.05, "programs use {total} of the processor");
        println!("{} | gpu {:.0}% {:?} | {} programs, {} processes", o.processor, o.gpu * 100.0, o.gpu_heat, sampler.programs.len(), o.processes);
    }

    #[test]
    fn every_program_gets_its_name_within_a_few_readings() {
        let _alone = crate::ALONE.lock();
        let mut sampler = Sampler::new();
        let me = std::process::id();
        let known = (1..=60).find(|_| {
            sampler.sample(Focus::Programs);
            sampler.programs.iter().all(|p| sampler.names.contains_key(&p.file))
        });
        println!("all names after {known:?} readings");
        let own = sampler.programs.iter().find(|p| p.ids.contains(&me)).unwrap();
        assert!(known.is_some() && own.path.ends_with(&own.file));
    }

    /// `cargo test --release -p ktask cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn reading_cost() {
        let _alone = crate::ALONE.lock();
        let mut sampler = Sampler::new();
        (0..60).for_each(|_| sampler.sample(Focus::Programs));
        let mut time = |name: &str, work: &mut dyn FnMut(&mut Sampler)| {
            let start = Instant::now();
            (0..30).for_each(|_| work(&mut sampler));
            println!("{name}: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0 / 30.0);
        };
        time("for the overview", &mut |s| s.sample(Focus::Overview));
        time("for the programs", &mut |s| s.sample(Focus::Programs));
        time("for the rest", &mut |s| s.sample(Focus::Nothing));
        time("network", &mut |s| s.network(1.0));
        time("graphics load", &mut |s| _ = s.gpu.as_mut().map(|gpu| gpu.load()));
        time("graphics heat", &mut |s| _ = s.gpu.as_ref().map(|gpu| gpu.heat()));
        time("processes", &mut |s| _ = s.read_processes());
        time("measuring", &mut |s| s.measure());
        time("groups", &mut |s| s.group());
        time("for the details", &mut |s| s.sample(Focus::Processes));
    }
}
