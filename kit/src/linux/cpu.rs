//! Processor load from the times that the kernel keeps.

/// The share of the processor in use between two calls of `load`.
#[derive(Default)]
pub struct Processor {
    idle: u64,
    all: u64,
}

impl Processor {
    /// 0 to 1, or none on the first call.
    pub fn load(&mut self) -> Option<f32> {
        let now = read(&std::fs::read_to_string("/proc/stat").ok()?)?;
        let before = std::mem::replace(self, now);
        if before.all == 0 || self.all <= before.all {
            return None;
        }
        let idle = self.idle.saturating_sub(before.idle) as f32;
        Some((1.0 - idle / (self.all - before.all) as f32).clamp(0.0, 1.0))
    }
}

fn read(text: &str) -> Option<Processor> {
    let times: Vec<u64> = text.lines().next()?.strip_prefix("cpu ")?.split_whitespace().map_while(|time| time.parse().ok()).collect();
    // User, nice, system, idle, waiting, two kinds of interruptions and what other machines took. The rest is counted in those.
    Some(Processor { idle: times.get(3)? + times.get(4).unwrap_or(&0), all: times.iter().take(8).sum() })
}

/// What the processor calls itself.
pub fn name() -> String {
    let text = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    text.lines().find_map(|line| line.strip_prefix("model name")).and_then(|line| line.split_once(':')).map_or("", |(_, name)| name.trim()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_cores_are_counted() {
        let text = "cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 2 3\n";
        let first = read(text).unwrap();
        assert_eq!((first.idle, first.all), (850, 1000));
        let mut processor = Processor::default();
        assert!(processor.load().is_none());
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 300 {
            std::hint::spin_loop();
        }
        let load = processor.load().unwrap();
        let one = 1.0 / std::thread::available_parallelism().unwrap().get() as f32;
        assert!(load > one * 0.7, "one busy core shows as {}", load / one);
    }
}
