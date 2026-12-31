//! Processor load from cycle counters.
//!
//! The usual tick-based times (`GetSystemTimes`, `GetProcessTimes`) miss most short bursts
//! on PCs with a raised timer resolution: a fully busy core can show up as a fifth of one.

use std::arch::x86_64::_rdtsc;
use windows::Win32::System::WindowsProgramming::QueryIdleProcessorCycleTime;

/// Cycles all cores together could have spent since the PC started.
pub fn capacity() -> u64 {
    unsafe { _rdtsc() }.wrapping_mul(cores())
}

fn cores() -> u64 {
    std::thread::available_parallelism().map_or(1, |n| n.get() as u64)
}

/// The share of the processor in use between two calls of `load`.
#[derive(Default)]
pub struct Processor {
    idle: u64,
    capacity: u64,
}

impl Processor {
    /// 0 to 1, or none on the first call.
    pub fn load(&mut self) -> Option<f32> {
        let mut idle = [0u64; 64];
        let mut size = size_of_val(&idle) as u32;
        unsafe { QueryIdleProcessorCycleTime(&mut size, Some(idle.as_mut_ptr())) }.ok()?;
        let now = Self { idle: idle[..size as usize / 8].iter().sum(), capacity: capacity() };
        let before = std::mem::replace(self, now);
        if before.capacity == 0 || self.capacity <= before.capacity {
            return None;
        }
        let idle = self.idle.saturating_sub(before.idle) as f64;
        Some((1.0 - idle / (self.capacity - before.capacity) as f64).clamp(0.0, 1.0) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn busy_cores_are_counted_in_full() {
        const WHILE: Duration = Duration::from_millis(400);
        // As many as surely find a free core, also on a small PC that has something else to do.
        let threads = (cores() / 2).clamp(1, 4);
        let mut processor = Processor::default();
        processor.load();
        let mut busy = |work: u64| {
            let work: Vec<_> = (0..work).map(|_| std::thread::spawn(|| {
                let start = Instant::now();
                while start.elapsed() < WHILE {
                    std::hint::spin_loop();
                }
            })).collect();
            std::thread::sleep(WHILE);
            work.into_iter().for_each(|thread| thread.join().unwrap());
            processor.load().unwrap() * cores() as f32
        };
        let (before, during, after) = (busy(0), busy(threads), busy(0));
        println!("{before:.2} cores, {during:.2} with {threads} busy threads, then {after:.2}");
        assert!(during > threads as f32 * 0.75, "{threads} busy threads show as {during} cores");
        // Other tests may run beside this one. Only in peace can one say that it is not too much either.
        if before.max(after) < 0.5 {
            assert!(during < threads as f32 * 1.4 + 0.5, "{threads} busy threads show as {during} cores");
        }
    }
}
