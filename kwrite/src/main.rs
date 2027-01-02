//! Write: letters and other documents, in Word's files, LibreOffice's and rich text. `kwrite [--new] [/p] [FILE]`
#![windows_subsystem = "windows"]

use kit::{Event, Win};
use kwrite::view::{self, Taste, Write};
use kwrite::file;
use std::ffi::OsStr;
use std::path::PathBuf;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

#[derive(PartialEq, Debug)]
enum Wish {
    /// What was never saved, or an empty page.
    Continue,
    New,
    Open(PathBuf),
    Print(PathBuf),
    Draft(PathBuf),
}

/// Elsewhere a path begins like a switch of Windows.
fn is_switch(word: &str) -> bool {
    word.starts_with("--") || cfg!(windows) && word.starts_with('/')
}

/// `/p` and `/pt` are what WordPad was told for printing, the second with the name of a printer behind the file.
fn wish(words: &[String]) -> Wish {
    match words {
        [first, path, ..] if first == "--draft" => Wish::Draft(path.into()),
        [first, path, ..] if ["/p", "/pt"].contains(&first.to_lowercase().as_str()) => Wish::Print(path.into()),
        [first, ..] if first == "--new" => Wish::New,
        _ => words.iter().find(|word| !is_switch(word)).map_or(Wish::Continue, |path| Wish::Open(path.into())),
    }
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    if let ["--shot", kind, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let number = |text: &str| text.parse().unwrap_or(1);
        let _ = view::picture(kind, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        return;
    }
    #[cfg(windows)]
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
    kit::crash::recover(&[]);
    let taste = Taste::load();
    let (w, h) = taste.size;
    let mut write = Write::new(taste);
    let wish = wish(&words);
    match &wish {
        Wish::New => {}
        Wish::Print(path) => write.open_to_print(path),
        Wish::Open(path) => {
            let path = std::path::absolute(path).unwrap_or(path.clone());
            if kit::paper::go_to(view::SHOWS, &path) {
                return;
            }
            write.open(&path);
        }
        Wish::Draft(path) => _ = write.restore(path),
        Wish::Continue => {
            let mut left = file::left_behind().into_iter();
            left.by_ref().find(|draft| write.restore(draft));
            // Each of the others gets a window of its own.
            left.for_each(|draft| view::another(&[OsStr::new("--draft"), draft.as_os_str()]));
        }
    }
    let Ok(win) = Win::framed("Write", w, h, Box::new(write)) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    if !matches!(wish, Wish::Print(_)) {
        win.show(SW_SHOWNORMAL);
        win.focus();
    }
    // Last, because the keyboard belongs to the paper.
    win.tell(Event::User(view::START, 0, 0));
    kit::window::run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_start_it_is_understood() {
        let read = |line: &[&str]| wish(&line.iter().map(|word| word.to_string()).collect::<Vec<_>>());
        assert_eq!(read(&[]), Wish::Continue);
        assert_eq!(read(&["--new"]), Wish::New);
        assert_eq!(read(&["--draft", r"C:\a\1.rtf"]), Wish::Draft(r"C:\a\1.rtf".into()));
        assert_eq!(read(&[r"C:\my letters\a.docx"]), Wish::Open(r"C:\my letters\a.docx".into()));
        assert_eq!(read(&["/p", r"C:\a.rtf"]), Wish::Print(r"C:\a.rtf".into()));
        assert_eq!(read(&["/PT", r"C:\a.rtf", "Office", "driver", "port"]), Wish::Print(r"C:\a.rtf".into()));
    }
}
