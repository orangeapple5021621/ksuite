//! KDE Plasma, through the program that it has for it.

use super::{output_of, run, Mode, Screen};
use serde_json::Value;
use windows::core::Result;

const PROGRAM: &str = "kscreen-doctor";
const SCALES: [f64; 9] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.25, 2.5, 2.75, 3.0];
/// What it calls quarters of a turn to the left, and their numbers.
const TURNS: [(&str, u64); 4] = [("normal", 1), ("left", 2), ("inverted", 4), ("right", 8)];

pub fn read() -> Option<Vec<Screen>> {
    understand(&output_of(PROGRAM, &["-j"])?)
}

fn understand(text: &str) -> Option<Vec<Screen>> {
    let all: Value = serde_json::from_str(&text[text.find('{')?..]).ok()?;
    let is_x11 = std::env::var_os("WAYLAND_DISPLAY").is_none();
    Some(all["outputs"].as_array()?.iter().filter(|one| one["connected"] == true && one["enabled"] == true).filter_map(|one| {
        let number = |value: &Value| value.as_f64().unwrap_or(0.0) as i32;
        let (id, current) = (one["name"].as_str()?.to_string(), one["currentModeId"].as_str()?);
        let modes: Vec<Mode> = one["modes"].as_array()?.iter().filter_map(|mode| {
            Some(Mode { id: mode["id"].as_str()?.into(), size: (number(&mode["size"]["width"]), number(&mode["size"]["height"])), rate: mode["refreshRate"].as_f64()? })
        }).collect();
        Some(Screen {
            name: super::name::of(&id),
            now: modes.iter().position(|mode| mode.id == current)?,
            modes,
            scale: one["scale"].as_f64().filter(|scale| *scale > 0.0).unwrap_or(1.0),
            scales: if is_x11 { Vec::new() } else { SCALES.to_vec() },
            turned: TURNS.iter().position(|(_, number)| one["rotation"].as_u64() == Some(*number)).unwrap_or(0) as u32,
            at: (number(&one["pos"]["x"]), number(&one["pos"]["y"])),
            is_main: one["priority"].as_u64() == Some(1),
            id,
        })
    }).collect())
}

pub fn apply(screens: &[Screen]) -> Result<()> {
    run(PROGRAM, &words(screens))
}

fn words(screens: &[Screen]) -> Vec<String> {
    screens.iter().flat_map(|screen| {
        let say = |what: String| format!("output.{}.{what}", screen.id);
        let scale = (!screen.scales.is_empty()).then(|| say(format!("scale.{}", screen.scale)));
        [say(format!("mode.{}", screen.mode().id)), say(format!("position.{},{}", screen.at.0, screen.at.1)), say(format!("rotation.{}", TURNS[screen.turned as usize % 4].0))].into_iter().chain(scale)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_answer_is_understood() {
        let text = r#"{"outputs":[{"connected":true,"enabled":true,"currentModeId":"2","name":"HDMI-A-9","modes":[{"id":"1","refreshRate":60,"size":{"width":1280,"height":800}},{"id":"2","refreshRate":59.95,"size":{"width":1920,"height":1200}}],"pos":{"x":0,"y":5},"rotation":8,"scale":1.25,"priority":1},{"connected":false,"enabled":false,"name":"DP-1","modes":[]}]}"#;
        let screens = understand(text).unwrap();
        assert_eq!((screens.len(), screens[0].mode().size, screens[0].turned, screens[0].at, screens[0].is_main), (1, (1920, 1200), 3, (0, 5), true));
        let said = words(&screens).join(" ");
        assert!(said.starts_with("output.HDMI-A-9.mode.2 output.HDMI-A-9.position.0,5 output.HDMI-A-9.rotation.right"));
    }
}
