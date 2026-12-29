#![windows_subsystem = "windows"]

mod backdrop;
mod boxes;
mod glyphs;
mod import;
mod json;
mod keys;
mod look;
mod moving;
mod native;
mod pane;
mod panel;
mod pty;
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
                let words: Vec<String> = rest.by_ref().map(|word| quoted(word)).collect();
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
    let screen = kit::window::monitor_at(kit::window::pointer());
    let (w, h) = kit::scale::at(kit::scale::of_monitor(screen), || term.wanted());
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
        assert_eq!(wish(&[]), Wish::default());
        assert_eq!(wish(&[r"C:\Windows"]), Wish { folder: text(r"C:\Windows"), ..Default::default() });
        assert_eq!(wish(&["-d", "C:\\\"", "-p", "Git Bash"]), Wish { folder: text(r"C:\"), shell: text("Git Bash"), ..Default::default() });
        assert_eq!(wish(&["-e", "ping", "-n", "3", "127.0.0.1"]).command, text("ping -n 3 127.0.0.1"));
        assert_eq!(wish(&["-e", "cmd /k dir"]).command, text("cmd /k dir"));
    }
}
