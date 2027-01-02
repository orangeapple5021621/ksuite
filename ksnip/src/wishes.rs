//! What the user chose: `snip.txt`, one `name = value` per line. The settings change it too.

use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug)]
pub struct Wishes {
    /// Puts every picture into a file at once, and on the clipboard.
    pub saves: bool,
    pub copies: bool,
    /// What a film has besides its picture.
    pub sound: bool,
    pub microphone: bool,
    /// The pictures a second.
    pub speed: u32,
    /// Seconds between choosing and the picture.
    pub delay: u32,
    pub folder: Option<PathBuf>,
}

impl Default for Wishes {
    fn default() -> Self {
        Self { saves: true, copies: true, sound: true, microphone: false, speed: 60, delay: 0, folder: None }
    }
}

fn path() -> PathBuf {
    kit::settings::folder().join("snip.txt")
}

impl Wishes {
    pub fn load() -> Self {
        Self::read(&std::fs::read_to_string(path()).unwrap_or_default())
    }

    pub fn keep(&self) {
        let _ = std::fs::write(path(), self.written());
    }

    pub fn pictures(&self) -> PathBuf {
        self.folder.clone().unwrap_or_else(crate::save::pictures)
    }

    fn read(text: &str) -> Self {
        let mut wishes = Self::default();
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')).map(|(name, value)| (name.trim(), value.trim())) {
            let on = value == "on";
            match name {
                "saves" => wishes.saves = on,
                "copies" => wishes.copies = on,
                "sound" => wishes.sound = on,
                "microphone" => wishes.microphone = on,
                "speed" => wishes.speed = value.parse().unwrap_or(wishes.speed).clamp(5, 240),
                "delay" => wishes.delay = value.parse().unwrap_or(0).min(60),
                "folder" => wishes.folder = Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
                _ => {}
            }
        }
        wishes
    }

    fn written(&self) -> String {
        let word = |on: bool| if on { "on" } else { "off" };
        let folder = self.folder.as_ref().map(|path| path.display().to_string()).unwrap_or_default();
        format!(
            "saves = {}\ncopies = {}\nsound = {}\nmicrophone = {}\nspeed = {}\ndelay = {}\nfolder = {folder}\n",
            word(self.saves), word(self.copies), word(self.sound), word(self.microphone), self.speed, self.delay,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_kept_is_read_again() {
        let wishes = Wishes { saves: false, microphone: true, speed: 30, delay: 3, folder: Some(std::env::temp_dir().join("My pictures")), ..Default::default() };
        assert_eq!(Wishes::read(&wishes.written()), wishes);
        assert_eq!(Wishes::read(&Wishes::default().written()), Wishes::default());
        assert_eq!(Wishes::read("speed = 9999\nfolder = here\nnonsense"), Wishes { speed: 240, ..Default::default() });
    }
}
