//! Any other desktop on X11, through the program that comes with the display. It is forgotten at the end of the session.

use super::{output_of, run, Mode, Screen};
use windows::core::Result;

const PROGRAM: &str = "xrandr";
const TURNS: [&str; 4] = ["normal", "left", "inverted", "right"];

pub fn read() -> Option<Vec<Screen>> {
    Some(understand(&output_of(PROGRAM, &["--query"])?))
}

fn understand(text: &str) -> Vec<Screen> {
    let mut all: Vec<Screen> = Vec::new();
    let mut is_shown = false;
    for line in text.lines() {
        if let Some(mode) = line.strip_prefix("   ") {
            if let Some(screen) = all.last_mut().filter(|_| is_shown) {
                add_modes(screen, mode);
            }
            continue;
        }
        let (about, mut words) = (line.split(" (").next().unwrap_or_default(), line.split_whitespace());
        let place = about.split(' ').find_map(place);
        is_shown = words.nth(1) == Some("connected") && place.is_some();
        if let (true, Some(at)) = (is_shown, place) {
            let id = line.split(' ').next().unwrap_or_default().to_string();
            let turned = TURNS.iter().position(|turn| about.ends_with(&format!(" {turn}"))).unwrap_or(0) as u32;
            all.push(Screen { name: super::name::of(&id), id, modes: Vec::new(), now: usize::MAX, scale: 1.0, scales: Vec::new(), turned, at, is_main: about.contains(" primary ") });
        }
    }
    all.retain(|screen| screen.now < screen.modes.len());
    all
}

/// Where a screen lies, from something like `1280x800+1920+0`.
fn place(word: &str) -> Option<(i32, i32)> {
    let mut parts = word.split('+');
    let size = parts.next()?;
    size.split_once('x').filter(|(w, h)| w.parse::<i32>().is_ok() && h.parse::<i32>().is_ok())?;
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

/// A size and all its rates: `1920x1080     60.00*+  59.96`.
fn add_modes(screen: &mut Screen, line: &str) {
    let mut words = line.split_whitespace();
    let Some(id) = words.next() else { return };
    let Some(size) = id.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.trim_end_matches('i').parse().ok()?))) else { return };
    for word in words {
        let Ok(rate) = word.trim_end_matches(['*', '+']).parse() else { continue };
        if word.contains('*') {
            screen.now = screen.modes.len();
        }
        screen.modes.push(Mode { id: id.into(), size, rate });
    }
}

pub fn apply(screens: &[Screen]) -> Result<()> {
    run(PROGRAM, &words(screens))
}

fn words(screens: &[Screen]) -> Vec<String> {
    screens.iter().flat_map(|screen| {
        let mode = screen.mode();
        ["--output".into(), screen.id.clone(), "--mode".into(), mode.id.clone(), "--rate".into(), format!("{:.2}", mode.rate), "--pos".into(), format!("{}x{}", screen.at.0, screen.at.1), "--rotate".into(), TURNS[screen.turned as usize % 4].into()]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_list_is_understood() {
        let text = "Screen 0: minimum 320 x 200, current 3000 x 1920, maximum 16384 x 16384\n\
            DP-8 connected primary 1920x1080+1080+0 (normal left inverted right x axis y axis) 527mm x 296mm\n   1920x1080     60.00 +  74.97*   50.00  \n   1280x720      60.00    59.94  \n\
            HDMI-8 connected 1080x1920+0+0 left (normal left inverted right x axis y axis) 527mm x 296mm\n   1920x1080     60.00*+\n\
            DP-9 connected (normal left inverted right x axis y axis)\n   1920x1080     60.00 +\nVGA-1 disconnected (normal left inverted right x axis y axis)\n";
        let all = understand(text);
        assert_eq!(all.iter().map(|one| (&*one.id, one.mode().rate, one.turned, one.at, one.is_main)).collect::<Vec<_>>(), [("DP-8", 74.97, 0, (1080, 0), true), ("HDMI-8", 60.0, 1, (0, 0), false)]);
        assert_eq!(all[0].modes.len(), 5);
        assert_eq!(words(&all[1..]).join(" "), "--output HDMI-8 --mode 1920x1080 --rate 60.00 --pos 0x0 --rotate left");
    }
}
