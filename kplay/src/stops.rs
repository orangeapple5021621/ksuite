//! Where long films were left, so that they go on from there. Only a number stands for each film, not its name.

use std::path::{Path, PathBuf};
use std::time::Duration;

const MOST: usize = 60;
/// Shorter ones start over.
const LONG: Duration = Duration::from_secs(300);

#[derive(Default)]
pub struct Stops(Vec<(u64, u64)>);

fn note() -> PathBuf {
    kit::settings::folder().join("player stops.txt")
}

fn number(film: &Path) -> u64 {
    film.to_string_lossy().to_lowercase().bytes().fold(0xCBF2_9CE4_8422_2325, |sum, byte| (sum ^ byte as u64).wrapping_mul(0x100_0000_01B3))
}

impl Stops {
    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(note()).unwrap_or_default())
    }

    fn parse(text: &str) -> Self {
        Self(text.lines().filter_map(|line| line.split_once(' ').and_then(|(film, at)| Some((film.parse().ok()?, at.parse().ok()?)))).collect())
    }

    fn write(&self) -> String {
        self.0.iter().map(|(film, at)| format!("{film} {at}\n")).collect()
    }

    pub fn of(&self, film: &Path) -> Option<Duration> {
        let film = number(film);
        self.0.iter().find(|(other, _)| *other == film).map(|(_, at)| Duration::from_millis(*at))
    }

    /// Returns whether that changed anything.
    fn note(&mut self, film: &Path, at: Duration, length: Duration) -> bool {
        let film = number(film);
        let count = self.0.len();
        self.0.retain(|(other, _)| *other != film);
        let is_within = length > LONG && at > Duration::from_secs(20) && at.as_secs_f32() < length.as_secs_f32() * 0.95;
        if is_within {
            self.0.insert(0, (film, at.as_millis() as u64));
            self.0.truncate(MOST);
        }
        is_within || self.0.len() != count
    }

    pub fn keep(&mut self, film: &Path, at: Duration, length: Duration) {
        if self.note(film, at, length) {
            let _ = std::fs::write(note(), self.write());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_films_go_on_where_they_were_left() {
        let (film, mut stops) = (Path::new(r"C:\Films\A.mkv"), Stops::default());
        let secs = Duration::from_secs;
        assert!(stops.note(film, secs(600), secs(6000)) && !stops.note(Path::new("short"), secs(60), secs(200)));
        let mut again = Stops::parse(&stops.write());
        assert_eq!((again.of(Path::new(r"c:\films\a.MKV")), again.of(Path::new("short"))), (Some(secs(600)), None));
        assert!(again.note(film, secs(5900), secs(6000)), "it was seen to its end");
        assert_eq!(again.of(film), None);
        (0..100).for_each(|i| _ = again.note(Path::new(&i.to_string()), secs(600), secs(6000)));
        assert_eq!(again.0.len(), MOST);
    }
}
