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
        let mut processor = Processor::default();
        processor.load();
        std::thread::sleep(Duration::from_millis(400));
        let rest = processor.load().unwrap();
        let work: Vec<_> = (0..4).map(|_| std::thread::spawn(|| {
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(400) {
                std::hint::spin_loop();
            }
        })).collect();
        work.into_iter().for_each(|w| w.join().unwrap());
        let busy = (processor.load().unwrap() - rest) * cores() as f32;
        println!("at rest {:.1}%, four busy threads add {busy:.2} cores", rest * 100.0);
        assert!((3.0..5.5).contains(&busy), "four busy threads show as {busy} cores");
    }
}
