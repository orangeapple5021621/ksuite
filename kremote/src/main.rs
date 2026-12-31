//! Remote Desktop: works on another PC, in a window or on the whole screen. `kremote [/v:PC] [/f] [FILE.rdp]`
//! What travels between the two is done by Windows' own library, `mstscax.dll`.
#![windows_subsystem = "windows"]

mod late;
mod session;
mod view;
mod wish;

use kit::window::Win;
use std::path::Path;
use view::View;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use wish::Wish;

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if let ["--shot", kind, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let number = |text: &str| text.parse().unwrap_or(1);
        let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        return;
    }
    let (wish, may_start) = asked(&words);
    // What a file asks for is shown first, as anybody can send one.
    if may_start {
        begin(wish);
    } else {
        open(View::new(wish, None));
    }
    kit::window::run();
}

/// Connects, and comes back with the form if that does not work.
fn begin(wish: Wish) {
    let again = wish.clone();
    session::start(wish, move |end| match end {
        Some(problem) => open(View::new(again, Some(problem))),
        None => kit::window::quit(),
    });
}

fn open(view: View) {
    let Ok(win) = Win::small("Remote Desktop", 460, 640, None, Box::new(view)) else { return };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
}

/// What the words ask for, and whether that can go ahead without a look at it.
fn asked(words: &[String]) -> (Wish, bool) {
    let mut wish = Wish::usual();
    let mut is_named = false;
    for word in words {
        let lower = word.to_lowercase();
        match lower.strip_prefix(['/', '-']) {
            Some("f") => wish.fills_screen = true,
            Some("admin" | "console") => wish.is_admin = true,
            Some(told) if told.starts_with("v:") && kit::far::is_address(&word[3..]) => {
                wish.pc = word[3..].into();
                wish.user = kit::far::user(&wish.pc);
                is_named = true;
            }
            Some(_) => {}
            None => {
                if let Some(file) = Wish::from_file(Path::new(word)) {
                    return (file, false);
                }
            }
        }
    }
    (wish, is_named)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(words: &[&str]) -> (Wish, bool) {
        asked(&words.iter().map(|word| word.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn words_of_the_old_program_are_understood() {
        let (wish, may_start) = ask(&["/v:Office-PC:3390", "/F"]);
        assert!(may_start && wish.fills_screen && wish.pc == "Office-PC:3390");
        assert!(ask(&["/v:192.0.2.1", "/admin"]).0.is_admin);
        assert!(!ask(&[]).1 && !ask(&["/v:a b"]).1 && !ask(&["C:/not there.rdp"]).1);
    }
}
