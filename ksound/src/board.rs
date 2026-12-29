//! What is on the board and how everything is set, kept in `sounds.txt`.

use crate::apps::SPOTIFY;
use crate::tone::{Tone, BANDS, MOST_BASS, MOST_BOOST, REACH};
use std::fmt::Write;
use std::path::PathBuf;

/// The most a volume can be turned up: four times as loud.
pub const MOST: f32 = 4.0;

/// What a key press does when its sound is already playing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Again {
    #[default]
    Restart,
    Stop,
    Layer,
}

pub const AGAIN: [(Again, &str, &str); 3] =
    [(Again::Restart, "restart", "Start over"), (Again::Stop, "stop", "Stop"), (Again::Layer, "layer", "Play on top")];

/// A shortcut: a virtual key and its `HOT_KEY_MODIFIERS`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    pub code: u16,
    pub with: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Sound {
    pub path: PathBuf,
    pub name: String,
    pub key: Option<Key>,
    pub volume: f32,
    pub repeat: bool,
    pub again: Again,
    /// How long it plays; 0 until that is known.
    pub seconds: f32,
}

impl Sound {
    pub fn new(path: PathBuf) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().replace('_', " ");
        Self { path, name, key: None, volume: 1.0, repeat: false, again: Again::default(), seconds: 0.0 }
    }
}

/// A volume that remembers its place while it is switched off.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Level {
    pub volume: f32,
    pub on: bool,
}

impl Level {
    pub fn now(&self) -> f32 {
        if self.on { self.volume } else { 0.0 }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Board {
    /// Whether anything goes to the microphone.
    pub live: bool,
    /// The program that is shared, by file name.
    pub app: String,
    /// Whether that program is heard here with every change made to it, instead of as it is.
    pub hear_app: bool,
    /// The device sounds play on; empty follows Windows.
    pub speaker: String,
    /// Shared program, sounds, voice, headphones.
    pub levels: [Level; 4],
    pub tone: Tone,
    pub stop_key: Option<Key>,
    pub sounds: Vec<Sound>,
}

const LEVELS: [&str; 4] = ["app volume", "sounds volume", "voice volume", "headphones volume"];

impl Default for Board {
    fn default() -> Self {
        let full = Level { volume: 1.0, on: true };
        Self { live: false, app: SPOTIFY.into(), hear_app: true, speaker: String::new(), levels: [full; 4], tone: Tone::default(), stop_key: None, sounds: Vec::new() }
    }
}

fn file() -> PathBuf {
    kit::settings::folder().join("sounds.txt")
}

impl Board {
    pub fn load() -> Self {
        Self::parse(&std::fs::read_to_string(file()).unwrap_or_default())
    }

    /// Writes a new file first, so a crash halfway never costs the board.
    pub fn save(&self) -> std::io::Result<()> {
        let fresh = file().with_extension("new");
        std::fs::write(&fresh, self.to_text())?;
        std::fs::rename(fresh, file())
    }

    fn to_text(&self) -> String {
        let mut out = String::from("; The Soundboard's own file. Change it only while the app is closed.\r\n");
        let mut line = |name: &str, value: &dyn std::fmt::Display| _ = write!(out, "{name} = {value}\r\n");
        line("live", &yes(self.live));
        line("app", &self.app);
        line("hear app", &yes(self.hear_app));
        line("speaker", &self.speaker);
        for (name, level) in LEVELS.iter().zip(&self.levels) {
            line(name, &format!("{} {}", level.volume, if level.on { "on" } else { "off" }));
        }
        line("equaliser", &self.tone.bands.map(|db| db.to_string()).join(" "));
        line("bass", &self.tone.bass);
        line("boost", &self.tone.boost);
        line("stop key", &key_text(self.stop_key));
        for sound in &self.sounds {
            let again = AGAIN.iter().find(|(again, ..)| *again == sound.again).map_or("", |known| known.1);
            let _ = write!(
                out,
                "\r\n[{}]\r\nname = {}\r\nkey = {}\r\nvolume = {}\r\nrepeat = {}\r\nagain = {again}\r\nseconds = {}\r\n",
                sound.path.display(),
                sound.name,
                key_text(sound.key),
                sound.volume,
                yes(sound.repeat),
                sound.seconds
            );
        }
        out
    }

    /// Reads what it can; anything missing or broken keeps its default.
    fn parse(text: &str) -> Self {
        let mut board = Self::default();
        for line in text.lines().map(str::trim).filter(|line| !line.starts_with(';')) {
            if let Some(path) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                board.sounds.push(Sound::new(path.into()));
                continue;
            }
            let Some((name, value)) = line.split_once('=').map(|(name, value)| (name.trim(), value.trim())) else { continue };
            match board.sounds.last_mut() {
                Some(sound) => sound.take(name, value),
                None => board.take(name, value),
            }
        }
        board
    }

    fn take(&mut self, name: &str, value: &str) {
        match name {
            "live" => self.live = value == "yes",
            "app" if !value.is_empty() => self.app = value.to_lowercase(),
            "hear app" => self.hear_app = value != "no",
            "speaker" => self.speaker = value.into(),
            "equaliser" => {
                let bands: Vec<f32> = value.split_whitespace().map(|db| number(db, -REACH, REACH, 0.0)).collect();
                self.tone.bands = bands.try_into().unwrap_or([0.0; BANDS.len()]);
            }
            "bass" => self.tone.bass = number(value, 0.0, MOST_BASS, 0.0),
            "boost" => self.tone.boost = number(value, 0.0, MOST_BOOST, 0.0),
            "stop key" => self.stop_key = key(value),
            _ => {
                if let Some(i) = LEVELS.iter().position(|known| *known == name) {
                    let (volume, state) = value.split_once(' ').unwrap_or((value, "on"));
                    self.levels[i] = Level { volume: number(volume, 0.0, MOST, 1.0), on: state != "off" };
                }
            }
        }
    }
}

impl Sound {
    fn take(&mut self, name: &str, value: &str) {
        match name {
            "name" if !value.is_empty() => self.name = value.into(),
            "key" => self.key = key(value),
            "volume" => self.volume = number(value, 0.0, MOST, 1.0),
            "repeat" => self.repeat = value == "yes",
            "again" => self.again = AGAIN.iter().find(|known| known.1 == value).map_or(Again::default(), |known| known.0),
            "seconds" => self.seconds = number(value, 0.0, 1e6, 0.0),
            _ => {}
        }
    }
}

fn yes(on: bool) -> &'static str {
    if on { "yes" } else { "no" }
}

fn number(text: &str, low: f32, high: f32, or: f32) -> f32 {
    text.parse().ok().filter(|v: &f32| v.is_finite()).map_or(or, |v| v.clamp(low, high))
}

fn key_text(key: Option<Key>) -> String {
    key.map_or(String::new(), |key| format!("{} {}", key.code, key.with))
}

fn key(text: &str) -> Option<Key> {
    let (code, with) = text.split_once(' ')?;
    Some(Key { code: code.parse().ok()?, with: with.parse().ok()? })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_as_it_was_saved() {
        let mut board = Board { live: true, app: "chrome.exe".into(), hear_app: false, speaker: "{0.0.0}.{abc}".into(), ..Default::default() };
        board.levels[1] = Level { volume: 2.5, on: false };
        board.tone = Tone { bands: [1.5, 0.0, -3.0, 0.0, 0.0, 12.0, -12.0], bass: 9.0, boost: 12.0 };
        board.stop_key = Some(Key { code: 0x7B, with: 2 });
        let odd = Sound { name: "a = b ; c".into(), key: Some(Key { code: 97, with: 0 }), volume: 0.5, repeat: true, again: Again::Layer, seconds: 3.25, ..Sound::new("C:\\my [best] sounds\\é = x.mp3".into()) };
        board.sounds = vec![Sound::new("D:\\air_horn.wav".into()), odd];
        assert_eq!(board.sounds[0].name, "air horn");
        assert_eq!(Board::parse(&board.to_text()), board);
    }

    #[test]
    fn broken_lines_keep_the_defaults() {
        let board = Board::parse("bass = loud\nboost = 900\nequaliser = 1 2\nvoice volume = NaN off\nrubbish\n[x.mp3]\nvolume = -3\nkey = F5");
        assert_eq!((board.tone.bass, board.tone.boost, board.tone.bands), (0.0, MOST_BOOST, [0.0; 7]));
        assert_eq!(board.levels[2], Level { volume: 1.0, on: false });
        assert_eq!((board.sounds[0].volume, board.sounds[0].key), (0.0, None));
        assert_eq!(Board::parse(""), Board::default());
    }
}
