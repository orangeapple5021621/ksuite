//! Reader: help files, mails, contacts, dates and XPS sheets. `kread [FILE [PAGE]]`, or what Windows' help was told.
#![windows_subsystem = "windows"]

mod book;
mod charset;
mod chm;
mod css;
mod dom;
mod help;
mod html;
mod letter;
mod lzx;
mod mime;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;
#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
mod people;
mod plans;
mod sheets;
mod view;
mod when;

use kit::{Event, Win};
use std::path::PathBuf;
use view::{Taste, View};
use windows::Win32::UI::Shell::DragAcceptFiles;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// The file, and where in it. Windows' help took `-mapid 5 a.chm`, `a.chm::/b.htm` and `mk:@MSITStore:C:\a.chm::/b.htm`.
fn wish(words: &[String]) -> Option<(PathBuf, Option<String>)> {
    let mut words = words.iter();
    let mut number = None;
    let mut file = None;
    let mut page = None;
    while let Some(word) = words.next() {
        match word.to_lowercase().as_str() {
            "-mapid" | "/mapid" => number = words.next().map(|number| format!("?{number}")),
            low if low.starts_with('-') => {}
            _ if file.is_none() => {
                let (path, inside) = word.split_once("::").map_or((word.as_str(), None), |(path, page)| (path, Some(page)));
                let low = path.to_lowercase();
                let start = ["mk:@msitstore:", "ms-its:", "its:"].iter().find(|start| low.starts_with(*start)).map_or(0, |start| start.len());
                file = Some(PathBuf::from(&path[start..]));
                page = inside.map(|page| format!("/{}", page.trim_start_matches(['/', '\\']).replace('\\', "/")));
            }
            _ => page = page.or(Some(word.clone())),
        }
    }
    file.map(|file| (file, number.or(page)))
}

fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    kit::window::init();
    kit::settings::Settings::load();
    #[cfg(windows)]
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
    if let ["--shot", file, w, h, scale, out] = words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        let number = |text: &str| text.parse().unwrap_or(1);
        let _ = view::picture(file, number(w), number(h), scale.parse().unwrap_or(1.0)).save(out);
        return;
    }
    kit::crash::recover(&[]);
    let taste = Taste::load();
    let (w, h) = taste.size;
    let mut view = View::new(taste);
    if let Some((path, page)) = wish(&words) {
        let path = std::path::absolute(&path).unwrap_or(path);
        if page.is_none() && kit::paper::go_to(view::SHOWS, &path) {
            return;
        }
        view.open(&path, page);
    }
    let Ok(win) = Win::framed("Reader", w, h, Box::new(view)) else { return };
    unsafe { DragAcceptFiles(win.hwnd, true) };
    win.show(SW_SHOWNORMAL);
    win.focus();
    // Last, because the keyboard belongs to the paper.
    win.tell(Event::User(view::START, 0, 0));
    kit::window::run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_windows_help_was_told_is_understood() {
        let wish = |line: &str| wish(&line.split(' ').map(String::from).collect::<Vec<_>>()).map(|(file, page)| (file.to_string_lossy().into_owned(), page));
        let told = |file: &str, page: Option<&str>| Some((file.to_string(), page.map(String::from)));
        assert_eq!(wish(r"C:\a.chm"), told(r"C:\a.chm", None));
        assert_eq!(wish(r"C:\a.chm::/b\c.htm"), told(r"C:\a.chm", Some("/b/c.htm")));
        assert_eq!(wish(r"mk:@MSITStore:C:\a.chm::b.htm#c"), told(r"C:\a.chm", Some("/b.htm#c")));
        assert_eq!(wish(r"-mapid 12 ms-its:C:\a.chm"), told(r"C:\a.chm", Some("?12")));
        assert_eq!(wish(r"C:\a.eml"), told(r"C:\a.eml", None));
        assert_eq!(wish("-x"), None);
    }
}
