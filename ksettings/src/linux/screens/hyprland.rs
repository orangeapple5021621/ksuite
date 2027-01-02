//! Hyprland, which forgets what programs tell it as soon as it reads its settings again.

use super::{Mode, Screen};
use kit::{homes, hypr};
use serde_json::Value;
use std::path::PathBuf;
use windows::core::Result;

const SCALES: [f64; 8] = [1.0, 1.25, 1.5, 1.6, 2.0, 2.4, 2.5, 3.0];

pub fn read() -> Option<Vec<Screen>> {
    understand(&hypr::ask_for_json("monitors")?)
}

fn understand(text: &str) -> Option<Vec<Screen>> {
    let all: Value = serde_json::from_str(text).ok()?;
    Some(all.as_array()?.iter().filter(|one| one["disabled"] != true).filter_map(|one| {
        let number = |name: &str| one[name].as_f64().unwrap_or(0.0);
        let id = one["name"].as_str()?.to_string();
        let (size, rate) = ((number("width") as i32, number("height") as i32), number("refreshRate"));
        let mut modes: Vec<Mode> = one["availableModes"].as_array()?.iter().filter_map(|mode| mode_of(mode.as_str()?)).collect();
        let found = (0..modes.len()).filter(|i| modes[*i].size == size).min_by(|a, b| (modes[*a].rate - rate).abs().total_cmp(&(modes[*b].rate - rate).abs()));
        let now = found.unwrap_or_else(|| {
            modes.push(Mode { id: format!("{}x{}@{rate:.2}", size.0, size.1), size, rate });
            modes.len() - 1
        });
        let scale = number("scale").max(0.25);
        Some(Screen {
            name: super::name::of(&id), modes, now, scale,
            scales: SCALES.into_iter().filter(|scale| fits(size, *scale)).collect(),
            turned: number("transform") as u32 % 4,
            at: (number("x") as i32, number("y") as i32),
            is_main: one["focused"] == true,
            id,
        })
    }).collect())
}

/// It only takes scales that leave no part of a point over.
fn fits((w, h): (i32, i32), scale: f64) -> bool {
    let is_whole = |side: i32| (side as f64 / scale).fract().abs() < 0.001;
    is_whole(w) && is_whole(h)
}

/// Such as `1920x1080@60.00Hz`.
fn mode_of(text: &str) -> Option<Mode> {
    let id = text.strip_suffix("Hz")?;
    let (size, rate) = id.split_once('@')?;
    let (w, h) = size.split_once('x')?;
    Some(Mode { id: id.into(), size: (w.parse().ok()?, h.parse().ok()?), rate: rate.parse().ok()? })
}

fn in_lua(screen: &Screen) -> String {
    format!(r#"hl.monitor({{ output = "{}", mode = "{}", position = "{}x{}", scale = "{}", transform = {} }})"#, screen.id, screen.mode().id, screen.at.0, screen.at.1, screen.scale, screen.turned)
}

fn in_old_words(screen: &Screen) -> String {
    format!("{},{},{}x{},{},transform,{}", screen.id, screen.mode().id, screen.at.0, screen.at.1, screen.scale, screen.turned)
}

pub fn apply(screens: &[Screen]) -> Result<()> {
    let new = screens.iter().map(in_lua).collect::<Vec<_>>().join("\n");
    let answer = hypr::ask(&format!("eval {new}")).unwrap_or_default();
    if answer.starts_with("ok") {
        return Ok(());
    }
    // With the settings of earlier versions it says so, and those did not know the word at all.
    let has_old_words = ["only supported", "unknown"].iter().any(|part| answer.contains(part));
    if !has_old_words && !answer.is_empty() {
        return Err(answer.into());
    }
    for screen in screens {
        let answer = hypr::ask(&format!("keyword monitor {}", in_old_words(screen))).unwrap_or_default();
        if !answer.starts_with("ok") {
            return Err(if answer.is_empty() { "Hyprland does not answer".into() } else { answer.into() });
        }
    }
    Ok(())
}

/// The line that has it remember, and the file for it.
pub fn line(screen: &Screen) -> (String, PathBuf) {
    let folder = homes::config().join("hypr");
    let new = folder.join("hyprland.lua");
    if new.exists() { (in_lua(screen), new) } else { (format!("monitor = {}", in_old_words(screen)), folder.join("hyprland.conf")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_answer_is_understood() {
        let text = r#"[{"id":0,"name":"DP-7","width":2560,"height":1440,"refreshRate":164.99899,"x":1920,"y":0,"scale":1.25,"transform":1,"focused":true,"disabled":false,"availableModes":["2560x1440@59.95Hz","2560x1440@165.00Hz","1920x1080@60.00Hz"]}]"#;
        let screen = &understand(text).unwrap()[0];
        assert_eq!((screen.now, screen.turned, screen.at, screen.scales.contains(&1.5)), (1, 1, (1920, 0), false));
        assert_eq!(in_lua(screen), r#"hl.monitor({ output = "DP-7", mode = "2560x1440@165.00", position = "1920x0", scale = "1.25", transform = 1 })"#);
        assert_eq!(in_old_words(screen), "DP-7,2560x1440@165.00,1920x0,1.25,transform,1");
    }
}
