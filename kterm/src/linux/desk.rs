//! What the window needs from the desktop around it.

use crate::backdrop::Picture;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use windows::Win32::Foundation::HWND;

/// The program that somebody would lose with this shell: the one that has the keyboard now, if it is not the shell itself.
pub fn busy(shell: u32) -> Option<String> {
    let about = std::fs::read_to_string(format!("/proc/{shell}/stat")).ok()?;
    // Its own name stands in brackets and may have anything in it.
    let rest: Vec<&str> = about.rsplit_once(')')?.1.split_whitespace().collect();
    let (own, front) = (rest.get(2)?, rest.get(5)?);
    if own == front || front.starts_with('-') {
        return None;
    }
    Some(std::fs::read_to_string(format!("/proc/{front}/comm")).ok()?.trim().to_string())
}

/// Whether a setting does anything here.
pub fn follows(setting: &str) -> bool {
    match setting {
        "letter edges" => false,
        "always on top" => kit::window::can_stay_on_top(),
        _ => true,
    }
}

/// Whether a shell only says with this that it is a shell of this computer, as in `who@computer: folder`.
pub fn is_own_title(title: &str) -> bool {
    let who = std::env::var("USER").unwrap_or_default();
    title.split_once(':').and_then(|(own, _)| own.split_once('@')).is_some_and(|(name, computer)| name == who && computer == own_name())
}

fn own_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default().trim().into()
}

/// Whether Ctrl + V puts in the clipboard: not where a program has a use of its own for it.
pub fn pastes(shell: u32) -> bool {
    busy(shell).is_none()
}

/// The path in a `file:` address of this computer.
pub fn file_of(address: &str) -> Option<PathBuf> {
    let host = address.strip_prefix("file://")?.split('/').next()?;
    (host.is_empty() || host == "localhost" || host == own_name()).then(|| kit::uri::to_path(address)).flatten()
}

/// The list of an input method finds its own place here.
pub fn write_at(_: HWND, _: (i32, i32, i32)) {}

pub fn ring() {
    let play = |program: &str, what: &[&str]| kit::begin(Command::new(program).args(what).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())).is_ok();
    let _ = play("canberra-gtk-play", &["-i", "bell"]) || play("paplay", &["/usr/share/sounds/freedesktop/stereo/bell.oga"]);
}

/// The picture of the desktop.
pub fn wallpaper() -> Option<PathBuf> {
    kit::looks::wallpaper()
}

/// Reads any kind of picture. One that is larger than `largest` becomes smaller.
pub fn still(bytes: &[u8], largest: u32) -> Option<Picture> {
    let flat = kit::pictures::small(bytes, largest)?;
    let px = flat.px.iter().map(|p| {
        let a = p >> 24;
        [16, 8, 0].iter().fold(a, |all, shift| all << 8 | ((p >> shift & 255) * a + 127) / 255)
    }).collect();
    Some(Picture { w: flat.w, h: flat.h, px })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_this_computer_are_shown() {
        assert_eq!((file_of("file:///home/me/My%20files/a.txt"), file_of("file://server/share/a"), file_of("https://a.example")), (Some("/home/me/My files/a.txt".into()), None, None));
    }
}
