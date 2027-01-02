//! The screens, and the ways in which each desktop lets programs change them.

mod hyprland;
mod mutter;
mod name;
mod plasma;
mod xrandr;

use kit::looks::is_desktop;
use windows::core::Result;

#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    /// What the desktop knows it by.
    pub id: String,
    pub size: (i32, i32),
    /// Pictures in a second.
    pub rate: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The socket it is plugged into, such as `DP-1`.
    pub id: String,
    pub name: String,
    pub modes: Vec<Mode>,
    /// Which of the modes is in use.
    pub now: usize,
    pub scale: f64,
    /// Empty where the desktop has one for all screens together.
    pub scales: Vec<f64>,
    /// Quarters of a turn to the left.
    pub turned: u32,
    pub at: (i32, i32),
    pub is_main: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum Way {
    Mutter(mutter::Desktop),
    Plasma,
    Hyprland,
    Xrandr,
}

/// All screens that show something, and how to tell the desktop about changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    way: Way,
    pub screens: Vec<Screen>,
}

/// Nothing where the desktop has no way that is known here.
pub fn read() -> Option<Desk> {
    if let Some((desktop, screens)) = mutter::read() {
        return Some(Desk { way: Way::Mutter(desktop), screens });
    }
    let (way, screens) = if is_desktop("KDE") {
        (Way::Plasma, plasma::read()?)
    } else if kit::hypr::is_here() {
        (Way::Hyprland, hyprland::read()?)
    } else if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        (Way::Xrandr, xrandr::read()?)
    } else {
        return None;
    };
    (!screens.is_empty()).then_some(Desk { way, screens })
}

impl Screen {
    pub fn mode(&self) -> &Mode {
        &self.modes[self.now]
    }

    /// The room it takes beside the others.
    fn room(&self, counts_scale: bool) -> (i32, i32) {
        let (w, h) = self.mode().size;
        let (w, h) = if self.turned % 2 == 1 { (h, w) } else { (w, h) };
        let part = |side: i32| if counts_scale { (side as f64 / self.scale).round() as i32 } else { side };
        (part(w), part(h))
    }
}

impl Desk {
    /// The same with one screen changed, and the others moved so that they still touch it.
    pub fn with(&self, which: usize, how: impl FnOnce(&mut Screen)) -> Self {
        let counts_scale = match &self.way {
            Way::Mutter(desktop) => desktop.counts_scale,
            Way::Plasma | Way::Hyprland => true,
            Way::Xrandr => false,
        };
        let mut all = self.screens.clone();
        let (at, before) = (all[which].at, all[which].room(counts_scale));
        how(&mut all[which]);
        let after = all[which].room(counts_scale);
        let meet = |a: i32, long: i32, b: i32, other: i32| a < b + other && b < a + long;
        for (i, other) in all.iter_mut().enumerate().filter(|(i, _)| *i != which) {
            let (there, room) = (other.at, self.screens[i].room(counts_scale));
            if there.0 >= at.0 + before.0 && meet(at.1, before.1, there.1, room.1) {
                other.at.0 += after.0 - before.0;
            }
            if there.1 >= at.1 + before.1 && meet(at.0, before.0, there.0, room.0) {
                other.at.1 += after.1 - before.1;
            }
        }
        Self { way: self.way.clone(), screens: all }
    }

    pub fn apply(&self) -> Result<()> {
        match &self.way {
            Way::Mutter(desktop) => mutter::apply(desktop, &self.screens),
            Way::Plasma => plasma::apply(&self.screens),
            Way::Hyprland => hyprland::apply(&self.screens),
            Way::Xrandr => xrandr::apply(&self.screens),
        }
    }

    /// Whether the desktop asks by itself if a new picture is to stay.
    pub fn asks_itself(&self) -> bool {
        matches!(self.way, Way::Mutter(_))
    }

    /// What somebody has to do to have the changes stay, and the file that is for that.
    pub fn stays_by(&self, which: usize) -> Option<(String, std::path::PathBuf)> {
        (self.way == Way::Hyprland).then(|| hyprland::line(&self.screens[which]))
    }
}

/// Runs a program of the desktop that changes screens.
fn run(program: &str, words: &[String]) -> Result<()> {
    let done = std::process::Command::new(program).args(words).output()?;
    let said = String::from_utf8_lossy(&done.stderr).trim().to_string();
    if done.status.success() { Ok(()) } else { Err(if said.is_empty() { format!("{program} could not do that") } else { said }.into()) }
}

fn output_of(program: &str, words: &[&str]) -> Option<String> {
    let done = std::process::Command::new(program).args(words).stderr(std::process::Stdio::null()).output().ok()?;
    done.status.success().then(|| String::from_utf8_lossy(&done.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_stands_beside_a_screen_still_does_when_it_changes() {
        let screen = |id: &str, at| Screen {
            id: id.into(), name: id.into(), modes: vec![Mode { id: "a".into(), size: (1920, 1080), rate: 60.0 }, Mode { id: "b".into(), size: (2560, 1440), rate: 60.0 }],
            now: 0, scale: 1.0, scales: Vec::new(), turned: 0, at, is_main: false,
        };
        let desk = Desk { way: Way::Plasma, screens: vec![screen("left", (0, 0)), screen("right", (1920, 0)), screen("below", (0, 1080))] };
        let places = |desk: &Desk| desk.screens.iter().map(|screen| screen.at).collect::<Vec<_>>();
        assert_eq!(places(&desk.with(0, |screen| screen.now = 1)), [(0, 0), (2560, 0), (0, 1440)]);
        assert_eq!(places(&desk.with(0, |screen| screen.scale = 1.5)), [(0, 0), (1280, 0), (0, 720)]);
        assert_eq!(places(&desk.with(0, |screen| screen.turned = 1)), [(0, 0), (1080, 0), (0, 1920)]);
        assert_eq!(places(&desk.with(1, |screen| screen.now = 1)), places(&desk));
    }

    /// Changes the real screens and puts them back.
    #[test]
    #[ignore = "changes the real screens"]
    fn a_change_is_done_and_undone() {
        let before = read().unwrap();
        println!("{:?}", before.screens.iter().map(|one| (&one.id, &one.name, one.mode(), one.scale, one.modes.len())).collect::<Vec<_>>());
        let other = before.screens[0].modes.iter().position(|mode| mode.size == (1024, 768)).unwrap();
        before.with(0, |screen| screen.now = other).apply().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        let now = read().unwrap();
        before.apply().unwrap();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert_eq!(now.screens[0].mode().size, (1024, 768));
        assert_eq!(read().unwrap().screens[0].mode(), before.screens[0].mode());
    }
}
