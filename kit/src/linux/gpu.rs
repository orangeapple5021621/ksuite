//! Load and temperature of the graphics card, as far as its driver tells.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct Gpu {
    source: Source,
    heat: Option<PathBuf>,
}

enum Source {
    /// AMD writes the load in percent.
    Percent(PathBuf),
    /// Intel writes for how many milliseconds the card has rested.
    Rest(PathBuf, Option<(u64, Instant)>),
    /// Nvidia has a program for it, which goes on writing both numbers.
    Told(Arc<Mutex<(f32, Option<f32>)>>, Child),
}

fn number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|one| one.path()).collect();
    all.sort();
    all
}

impl Gpu {
    /// The card that says most about itself.
    pub fn find() -> Option<Self> {
        let is_card = |path: &PathBuf| path.file_name().and_then(|name| name.to_str()?.strip_prefix("card")).is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()));
        let cards: Vec<PathBuf> = inside(Path::new("/sys/class/drm")).into_iter().filter(is_card).collect();
        let known = |card: &PathBuf| {
            let device = card.join("device");
            let heat = inside(&device.join("hwmon")).into_iter().map(|one| one.join("temp1_input")).find(|path| path.exists());
            let percent = device.join("gpu_busy_percent");
            // Two drivers, and an older name.
            let rest = ["gt/gt0/rc6_residency_ms", "device/tile0/gt0/gtidle/idle_residency_ms", "power/rc6_residency_ms"].map(|path| card.join(path)).into_iter().find(|path| number(path).is_some());
            let source = if number(&percent).is_some() { Source::Percent(percent) } else { Source::Rest(rest?, None) };
            Some(Self { source, heat })
        };
        nvidia().or_else(|| {
            let mut all: Vec<Self> = cards.iter().filter_map(known).collect();
            // A card of its own is the one that matters, and only those of AMD have a load in percent.
            all.sort_by_key(|gpu| (!matches!(gpu.source, Source::Percent(_)), gpu.heat.is_none()));
            all.into_iter().next()
        })
    }

    /// The share of the time since the last call that it was busy.
    pub fn load(&mut self) -> f32 {
        match &mut self.source {
            Source::Percent(path) => number(path).unwrap_or(0) as f32 / 100.0,
            Source::Rest(path, before) => {
                let (Some(rested), now) = (number(path), Instant::now()) else { return 0.0 };
                let Some((last, since)) = before.replace((rested, now)) else { return 0.0 };
                let passed = (now - since).as_secs_f32() * 1000.0;
                if passed < 1.0 { 0.0 } else { (1.0 - rested.saturating_sub(last) as f32 / passed).clamp(0.0, 1.0) }
            }
            Source::Told(said, _) => said.lock().map_or(0.0, |said| said.0),
        }
    }

    pub fn heat(&self) -> Option<f32> {
        match &self.source {
            Source::Told(said, _) => said.lock().ok()?.1,
            _ => Some(number(self.heat.as_ref()?)? as f32 / 1000.0),
        }
    }
}

fn nvidia() -> Option<Gpu> {
    if !Path::new("/proc/driver/nvidia/version").exists() {
        return None;
    }
    let what = ["--query-gpu=utilization.gpu,temperature.gpu", "--format=csv,noheader,nounits", "--loop=1", "--id=0"];
    let mut child = Command::new("nvidia-smi").args(what).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let said = Arc::new(Mutex::new((0.0, None)));
    let (lines, into) = (BufReader::new(child.stdout.take()?).lines(), said.clone());
    std::thread::spawn(move || {
        for line in lines.map_while(Result::ok) {
            if let (Some(now), Ok(mut into)) = (pair(&line), into.lock()) {
                *into = now;
            }
        }
    });
    Some(Gpu { source: Source::Told(said, child), heat: None })
}

fn pair(line: &str) -> Option<(f32, Option<f32>)> {
    let (load, heat) = line.split_once(',')?;
    Some((load.trim().parse::<f32>().ok()? / 100.0, heat.trim().parse().ok()))
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Source::Told(_, child) = &mut self.source {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_card_says_is_understood() {
        assert_eq!((pair("37, 61"), pair("5, [N/A]"), pair("No devices were found")), (Some((0.37, Some(61.0))), Some((0.05, None)), None));
        if let Some(mut gpu) = Gpu::find() {
            assert!((0.0..=1.0).contains(&gpu.load()));
        }
    }
}
