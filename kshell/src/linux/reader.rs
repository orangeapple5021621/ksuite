//! Reads what the bar shows from Linux.

use crate::apps;
pub use crate::players::watch_media;
use crate::status::{clock, Status};
pub use crate::volume::{mixer, Channel};
use kit::apps::App;
use kit::cpu::Processor;
use kit::gpu::Gpu;
use kit::settings::Settings;
use kit::tasks::{self, Task};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Reader {
    processor: Processor,
    pub browser: Option<App>,
    /// When the desktop was last asked for its browser, unless the settings name one.
    asked: Option<Instant>,
    /// Present only while the bar shows it.
    gpu: Option<Gpu>,
    half_day: bool,
}

impl Reader {
    pub fn new(settings: &Settings, with_gpu: bool) -> Self {
        let chosen = Some(settings.text("browser")).filter(|chosen| !chosen.is_empty()).and_then(|chosen| kit::apps::by_id(chosen).or_else(|| kit::apps::of_program(chosen)));
        Self {
            asked: chosen.is_none().then(Instant::now),
            browser: chosen.or_else(apps::browser),
            gpu: with_gpu.then(Gpu::find).flatten(),
            half_day: settings.text("clock") == "12",
            ..Default::default()
        }
    }

    pub fn read(&mut self, long_clock: bool) -> Status {
        if self.asked.is_some_and(|asked| asked.elapsed() > Duration::from_secs(60)) {
            (self.asked, self.browser) = (Some(Instant::now()), apps::browser());
        }
        let mut status = Status {
            cpu: (self.processor.load().unwrap_or(0.0) * 100.0).round() as u32,
            memory: memory(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()),
            gpu: self.gpu.as_mut().map_or(0, |gpu| (gpu.load() * 100.0).round() as u32),
            clock: clock(long_clock, self.half_day),
            browser: self.window().map(|window| page(&window.title)),
            ..Default::default()
        };
        status.catch_up();
        status
    }

    /// The browser window used last, if the desktop tells about windows.
    pub fn window(&self) -> Option<Task> {
        let browser = self.browser.as_ref()?;
        tasks::all().into_iter().find(|task| task.class == browser.id || kit::apps::of_window(&task.class).is_some_and(|app| app.id == browser.id))
    }
}

/// The title without the name of the program.
fn page(title: &str) -> String {
    let end = [" - ", " \u{2014} ", " \u{2013} "].iter().filter_map(|dash| title.rfind(dash)).max();
    end.map_or(title, |end| &title[..end]).into()
}

/// How much is in use, of a hundred.
fn memory(about: &str) -> u32 {
    let number = |name: &str| about.lines().find_map(|line| line.strip_prefix(name)?.trim().split(' ').next()?.parse::<u64>().ok());
    let (all, left) = (number("MemTotal:").unwrap_or(0), number("MemAvailable:").unwrap_or(0));
    (all.saturating_sub(left) * 100).checked_div(all).unwrap_or(0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_numbers_are_read() {
        assert_eq!([page("A - B - Chromium"), page("News \u{2014} Mozilla Firefox"), page("Plain")], ["A - B", "News", "Plain"]);
        assert_eq!((memory("MemTotal:  1000 kB\nMemFree: 1 kB\nMemAvailable:   250 kB\n"), memory("")), (75, 0));
    }
}
