//! Notepad, and the sticky notes that are written with the same editor.

mod document;
mod file;
mod list;
mod native;
mod page;
#[cfg(windows)]
mod plum;
mod print;
mod stick;
mod view;

use kit::{Event, Win};
use std::path::PathBuf;
use view::{Note, Taste};
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(PartialEq, Debug)]
enum Wish {
    /// Whatever was left unsaved, or an empty page.
    Continue,
    New,
    Draft(PathBuf),
    Open(PathBuf),
    Print(PathBuf),
}

pub fn notepad() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let ["--shot", path, layout, out] = arguments[..] {
        return view::shot(path.as_ref(), layout, out);
    }
    run(asked(&arguments));
}

#[cfg(windows)]
fn asked(_: &[&str]) -> Wish {
    use windows::{core::PCWSTR, Win32::System::Environment::GetCommandLineW};
    wish(&unsafe { String::from_utf16_lossy(PCWSTR(GetCommandLineW().0).as_wide()) })
}

#[cfg(not(windows))]
fn asked(arguments: &[&str]) -> Wish {
    match arguments {
        [] => Wish::Continue,
        ["--new"] => Wish::New,
        ["--draft", path] => Wish::Draft(path.into()),
        ["--print", path] => Wish::Print(path.into()),
        [path, ..] => Wish::Open(path.into()),
    }
}

pub fn sticky() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    if let [shot, kind, out] = &words[..] {
        if shot == "--shot" {
            return view::shot_of_stick(kind, out);
        }
    }
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    stick::run(words.first().map_or("", String::as_str));
}

/// What the command line asks for. When it stands in for Windows' Notepad, it is told so, and the name of
/// that program follows in whatever way it was called; and like that one, it takes paths with spaces
/// without quote marks.
#[cfg(windows)]
fn wish(line: &str) -> Wish {
    let mut rest = without_first(line.trim());
    if first_of(rest) == "--instead" {
        rest = without_first(without_first(rest));
    }
    let mut print = false;
    loop {
        match first_of(rest).to_lowercase().as_str() {
            "--new" => return Wish::New,
            "--draft" => return Wish::Draft(without_first(rest).trim_matches('"').into()),
            "/p" | "/pt" => print = true,
            // Says how the file is written, which is found out anyway.
            "/a" | "/w" => {}
            _ => break,
        }
        rest = without_first(rest);
    }
    match rest.trim_matches('"') {
        "" => Wish::Continue,
        path if print => Wish::Print(first_path(rest, path)),
        path => Wish::Open(first_path(rest, path)),
    }
}

/// A quoted path ends at its quote mark, whatever follows it.
#[cfg(windows)]
fn first_path(rest: &str, whole: &str) -> PathBuf {
    if rest.starts_with('"') { first_of(rest).into() } else { whole.into() }
}

#[cfg(windows)]
fn first_of(line: &str) -> &str {
    match line.strip_prefix('"') {
        Some(quoted) => quoted.split('"').next().unwrap_or_default(),
        None => line.split_whitespace().next().unwrap_or_default(),
    }
}

#[cfg(windows)]
fn without_first(line: &str) -> &str {
    let long = first_of(line).len() + if line.starts_with('"') { 2 } else { 0 };
    line.get(long..).unwrap_or_default().trim()
}

fn run(wish: Wish) {
    if let Wish::Print(path) = &wish {
        if print::file(path).is_none() {
            return;
        }
    }
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    kit::crash::recover(&[]);
    let mut left = match &wish {
        Wish::Continue => file::left_behind(),
        Wish::Draft(path) => vec![path.clone()],
        _ => Vec::new(),
    };
    let taste = Taste::load();
    let (w, h) = taste.size;
    let mut note = Note::new(taste);
    match &wish {
        Wish::Open(path) | Wish::Print(path) => {
            let path = std::path::absolute(path).unwrap_or(path.clone());
            if kit::paper::go_to(view::SHOWS, &path) {
                return;
            }
            note.open(&path);
        }
        _ => {
            while let Some(draft) = (!left.is_empty()).then(|| left.remove(0)) {
                if note.restore(&draft) {
                    break;
                }
            }
            // Each of the others gets a window of its own.
            left.iter().for_each(|draft| view::another(&["--draft".as_ref(), draft.as_os_str()]));
        }
    }
    let Ok(win) = Win::framed("Notepad", w, h, Box::new(note)) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.tell(Event::User(view::START, 0, 0));
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_start_notepad_is_understood() {
        let own = r#""C:\Program Files\K Suite\knote.exe""#;
        assert_eq!(wish(&format!("{own} notepad")), Wish::Open("notepad".into()));
        for (line, wanted) in [
            ("", Wish::Continue),
            ("notepad", Wish::Continue),
            ("notepad  my list", Wish::Open("my list".into())),
            (r"C:\Windows\System32\notepad.exe", Wish::Continue),
            (r#""C:\Windows\System32\notepad.exe" "#, Wish::Continue),
            (r"C:\Windows\System32\notepad.exe C:\my notes\a b.txt", Wish::Open(r"C:\my notes\a b.txt".into())),
            (r#""C:\WINDOWS\system32\NOTEPAD.EXE" "C:\my notes\a.txt""#, Wish::Open(r"C:\my notes\a.txt".into())),
            (r#"notepad.exe "C:\my notes\a.txt" /x"#, Wish::Open(r"C:\my notes\a.txt".into())),
            (r"notepad.exe /p C:\a b.txt", Wish::Print(r"C:\a b.txt".into())),
            (r"notepad.exe /A C:\a.txt", Wish::Open(r"C:\a.txt".into())),
        ] {
            assert_eq!(wish(&format!("{own} --instead {line}")), wanted, "{line}");
        }
        for (line, wanted) in [("", Wish::Continue), ("--new", Wish::New), (r"C:\a b.txt", Wish::Open(r"C:\a b.txt".into())), (r#"--draft "C:\x y\1.txt""#, Wish::Draft(r"C:\x y\1.txt".into()))] {
            assert_eq!(wish(&format!("knote.exe {line}")), wanted, "{line}");
        }
    }
}
