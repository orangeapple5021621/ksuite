//! Quick Help: lets somebody see this screen, or helps on another PC. `khelp [--get | --give]`
//! The picture goes straight from one PC to the other with Windows' own library, `rdpencom.dll`.
#![windows_subsystem = "windows"]

mod bar;
mod news;
mod pass;
mod router;
mod share;
mod view;
mod watch;

use kit::{Event, Win};
use view::{Page, View};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNORMAL, WM_APP};

/// Tells the window of this program from the others of the suite.
const OWN: PCWSTR = w!("ksuite quick help");
/// The window is there and can begin.
pub const START: u32 = WM_APP + 4;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    if let ["--shot", kind, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let ([w, h], scale) = ([w, h].map(|long| long.parse().unwrap_or(1)), scale.parse().unwrap_or(1.0));
        let picture = match kind.split_once(' ') {
            Some(("bar", kind)) => bar::picture(kind, scale),
            Some(("watch", kind)) => watch::picture(kind, w, h, scale),
            _ => view::picture(kind, w, h, scale),
        };
        let _ = picture.save(out);
        return;
    }
    let page = asked(&words);
    // Somebody may be looking right now, and that is not to be lost among several windows.
    if page == Page::Start && kit::window::hand_over(OWN, "") {
        return;
    }
    open(View::new(page));
    kit::window::run();
}

fn open(view: View) {
    let Ok(win) = Win::small("Quick Help", view::SIZE.0, view::SIZE.1, None, Box::new(view)) else { return };
    win.sign(OWN);
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    win.tell(Event::User(START, 0, 0));
}

/// Also in the words of the programs that Windows has for this.
fn asked(words: &[String]) -> Page {
    match words.first().map(|word| word.to_lowercase()).as_deref() {
        Some("--get" | "/novice" | "-novice") => Page::Get,
        Some("--give" | "/expert" | "-expert") => Page::Give,
        _ => Page::Start,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_of_the_old_programs_are_understood() {
        let ask = |word: &str| asked(&[word.to_string()]);
        assert_eq!([ask("/Novice"), ask("/expert"), ask("ms-quick-assist:"), asked(&[])], [Page::Get, Page::Give, Page::Start, Page::Start]);
    }
}
