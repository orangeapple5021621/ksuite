#![windows_subsystem = "windows"]

mod backdrop;
mod boxes;
mod desk;
mod glyphs;
mod import;
mod json;
mod keys;
mod look;
mod moving;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
mod pane;
mod panel;
mod schemes;
mod screen;
mod session;
mod shells;
mod tree;
mod view;

use kit::Win;
use look::Book;
use view::Term;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// What the command line asks for.
#[derive(Default, PartialEq, Debug)]
struct Wish {
    folder: Option<String>,
    shell: Option<String>,
    command: Option<String>,
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let ["--shot", layout, out] = words[..] {
        return view::shot(layout, out);
    }
    run(wish(&words));
}

/// `kterm [FOLDER] [-d FOLDER] [-p SHELL] [-e COMMAND…]`
fn wish(words: &[&str]) -> Wish {
    let mut wish = Wish::default();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        match *word {
            "-d" | "--folder" => wish.folder = rest.next().map(|folder| absolute(folder)),
            "-p" | "--shell" => wish.shell = rest.next().map(|name| name.to_string()),
            "-e" | "--command" => {
                let words: Vec<&str> = rest.by_ref().copied().collect();
                let is_whole = cfg!(windows) || words.len() == 1;
                let words: Vec<String> = words.iter().map(|word| if is_whole { quoted(word) } else { view::quoted(word) }).collect();
                wish.command = Some(words.join(" ")).filter(|command| !command.is_empty());
            }
            folder => wish.folder = Some(absolute(folder)),
        }
    }
    wish
}

/// A whole command can come as one word.
fn quoted(word: &str) -> String {
    if word.contains(' ') && std::path::Path::new(word).is_file() { format!("\"{word}\"") } else { word.into() }
}

fn absolute(folder: &str) -> String {
    // A quote mark is left over where the caller wrote `"C:\"`.
    let folder = folder.trim_end_matches('"');
    std::path::absolute(folder).map_or(folder.into(), |path| path.to_string_lossy().into_owned())
}

fn run(wish: Wish) {
    let _ = unsafe { OleInitialize(None) };
    kit::window::init();
    kit::settings::Settings::load();
    kit::crash::recover(&[]);
    let mut term = Term::new(Book::load().unwrap_or_else(first_book));
    let shell = term.shell(wish.shell.as_deref());
    term.open(shell, wish.folder, wish.command);
    let (w, h) = kit::scale::at(kit::window::work_at(kit::window::pointer()).1, || term.wanted());
    let Ok(win) = Win::framed("Terminal", w, h, Box::new(term)) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.lively(kit::act::HOME);
    win.show(SW_SHOWNORMAL);
    win.focus();
    kit::window::run();
}

/// Who comes from Windows Terminal keeps the letters and the shell that are familiar.
fn first_book() -> Book {
    let mut book = Book::default();
    let Some(old) = import::windows_terminal() else { return book };
    for name in ["font", "size", "shell"] {
        if let Some(value) = old.general.get(name) {
            book.set("", name, value);
        }
    }
    book
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_is_understood() {
        let text = |text: &str| Some(text.to_string());
        let (folder, top) = if cfg!(windows) { (r"C:\Windows", r"C:\") } else { ("/usr", "/") };
        assert_eq!(wish(&[]), Wish::default());
        assert_eq!(wish(&[folder]), Wish { folder: text(folder), ..Default::default() });
        assert_eq!(wish(&["-d", &format!("{top}\""), "-p", "Git Bash"]), Wish { folder: text(top), shell: text("Git Bash"), ..Default::default() });
        assert_eq!(wish(&["-e", "ping", "-n", "3", "127.0.0.1"]).command, text("ping -n 3 127.0.0.1"));
        assert_eq!(wish(&["-e", "cmd /k dir"]).command, text("cmd /k dir"));
        if !cfg!(windows) {
            assert_eq!(wish(&["-e", "sh", "-c", "echo a  b"]).command, text("sh -c 'echo a  b'"));
        }
    }
}
