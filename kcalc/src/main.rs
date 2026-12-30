#![windows_subsystem = "windows"]

//! The calculator: `kcalc [MODE]`, such as `kcalc converter`.

mod dates;
mod graph;
mod math;
mod number;
mod units;
mod view;
mod whole;

use kit::{Event, Win};
use math::Angle;
use std::path::PathBuf;
use view::{Calc, Mode, MODES};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP};

/// The window is there, and the view may talk to it.
pub const START: u32 = WM_APP + 80;
const ANGLES: [(Angle, &str); 3] = [(Angle::Degrees, "degrees"), (Angle::Radians, "radians"), (Angle::Gradians, "gradians")];

fn file() -> PathBuf {
    kit::settings::folder().join("calculator.txt")
}

/// Keeps how it was left for the next time.
fn remember(mode: Mode, angle: Angle) {
    if cfg!(test) {
        return;
    }
    let angle = ANGLES.iter().find(|(own, _)| *own == angle).map_or("", |(_, name)| name);
    let _ = std::fs::write(file(), format!("{mode:?} {angle}"));
}

fn mode(name: &str) -> Option<Mode> {
    MODES.iter().find(|(_, own, _)| own.eq_ignore_ascii_case(name)).map(|(mode, ..)| *mode)
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if let [shot, kind, w, h, scale, out] = &words[..] {
        if shot == "--shot" {
            let number = |text: &str| text.parse().unwrap_or(1);
            let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
            return;
        }
    }
    let kept = std::fs::read_to_string(file()).unwrap_or_default();
    let (kept_mode, kept_angle) = kept.split_once(' ').unwrap_or_default();
    let mode = words.first().and_then(|word| mode(word)).or_else(|| mode(kept_mode)).unwrap_or(Mode::Standard);
    let mut calc = Calc::new(mode);
    if let Some((angle, _)) = ANGLES.iter().find(|(_, name)| *name == kept_angle) {
        calc.use_angle(*angle);
    }
    let Ok(win) = Win::framed("Calculator", 360, 580, Box::new(calc)) else { return };
    win.tell(Event::User(START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}
