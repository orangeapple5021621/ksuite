//! Readings for the overview and the process list, taken with a few cheap system calls.

use crate::native::sample::{describe, disk, memory, processor_name, traffic, uptime, Source};
use kit::cpu::Processor;
use kit::gpu::Gpu;
use std::collections::HashMap;
use std::time::Instant;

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
    /// The graphics card says how busy it is.
    pub gpu_is_known: bool,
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
    #[cfg(windows)]
    pub handles: u32,
    /// When it started, in steps of the system's own. With the id this tells every process apart.
    pub started: u64,
    pub is_paused: bool,
}

#[derive(Default)]
pub struct Sampler {
    pub overview: Overview,
    pub programs: Vec<Program>,
    pub processes: Vec<Process>,
    source: Source,
    processor: Processor,
    names: HashMap<String, (String, String)>,
    traffic: Option<(u64, u64)>,
    gpu: Option<Gpu>,
    last: Option<Instant>,
}

impl Sampler {
    pub fn new() -> Self {
        let mut sampler = Self { gpu: Gpu::find(), ..Default::default() };
        sampler.overview.processor = processor_name();
        sampler.overview.history = vec![0.0; HISTORY];
        sampler.overview.gpu_is_known = sampler.gpu.is_some();
        sampler
    }

    /// The graphics card takes longer to answer than everything else together.
    pub fn sample(&mut self, focus: Focus) {
        let now = Instant::now();
        let seconds = self.last.replace(now).map_or(0.0, |last| (now - last).as_secs_f32());
        self.load();
        self.network(seconds);
        let o = &mut self.overview;
        if let Some(gpu) = self.gpu.as_mut().filter(|_| focus == Focus::Overview) {
            (o.gpu, o.gpu_heat) = (gpu.load(), gpu.heat());
        }
        (o.memory_used, o.memory_total) = memory();
        (o.disk_free, o.disk_total) = disk();
        o.uptime = uptime();
        if !self.source.read() {
            return;
        }
        self.overview.processes = self.source.count();
        if matches!(focus, Focus::Programs | Focus::Processes) {
            self.processes = self.source.measure();
        } else {
            self.source.forget();
        }
        match focus {
            Focus::Programs => self.group(),
            Focus::Processes => self.source.name(&mut self.processes),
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

    fn network(&mut self, seconds: f32) {
        let Some(total) = traffic() else { return };
        if let Some(before) = self.traffic.replace(total).filter(|_| seconds > 0.0) {
            self.overview.down = (total.0.saturating_sub(before.0) as f32 / seconds) as u64;
            self.overview.up = (total.1.saturating_sub(before.1) as f32 / seconds) as u64;
        }
    }

    /// Adds the processes up by program.
    fn group(&mut self) {
        let mut found: HashMap<String, Program> = HashMap::new();
        for process in &self.processes {
            let new = || Program { file: process.file.clone(), path: process.path.clone(), ..Default::default() };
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
        time("processes", &mut |s| _ = s.source.read());
        time("measuring", &mut |s| s.processes = s.source.measure());
        time("groups", &mut |s| s.group());
        time("for the details", &mut |s| s.sample(Focus::Processes));
    }
}
