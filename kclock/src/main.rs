//! Clock: alarms, timers, a stopwatch and the time elsewhere. `kclock [alarms|timers|stopwatch|world]`, and
//! `kclock --ring` when something is due, which the bar does.
#![windows_subsystem = "windows"]

mod look;
mod ring;
mod tune;
mod view;

use kit::{Event, Win};
use view::{Page, View, PAGES};
use windows::core::{w, PCWSTR};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite clock window");

/// The page of a word, or of a link that Windows and other programs open: `ms-clock:timers`.
fn page(word: &str) -> Option<Page> {
    let word = word.trim_start_matches("ms-clock:").trim_matches('/').to_lowercase();
    let word = word.split(['?', '/']).next()?;
    let first = word.get(..4).unwrap_or(word);
    PAGES.iter().find(|(_, name, _)| !first.is_empty() && name.to_lowercase().starts_with(first)).map(|(page, ..)| *page)
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--ring"] => return ring::run(),
        ["--shot", kind, w, h, scale, out] => {
            let number = |text: &str| text.parse().unwrap_or(1);
            let scale = scale.parse().unwrap_or(1.0);
            let canvas = if kind == "ring" { ring::picture(scale) } else { view::picture(kind, number(w), number(h), scale) };
            let _ = canvas.save(out);
            return;
        }
        _ => {}
    }
    let word = words.first().cloned().unwrap_or_default();
    if kit::window::hand_over(OWN, &word) {
        return;
    }
    let Ok(win) = Win::framed("Clock", 440, 660, Box::new(View::new(page(&word)))) else { return };
    win.sign(OWN);
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_lead_to_pages() {
        for (word, wanted) in [("timers", Page::Timers), ("ms-clock:timer", Page::Timers), ("ms-clock://stopwatch", Page::Stopwatch), ("ms-clock:worldclock?x=1", Page::World), ("Alarms", Page::Alarms)] {
            assert_eq!(page(word), Some(wanted), "{word}");
        }
        assert_eq!((page(""), page("ms-clock:"), page("focus")), (None, None, None));
    }
}
