//! What a program of the suite gets where Files is not installed: Windows' own window. Writes the answers to a file.
//! `without <folder> <report>`

use kpick::files::Wish;
use std::path::Path;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (Some(folder), Some(report)) = (arguments.next(), arguments.next()) else { return };
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let near = Path::new(&folder).join("any");
    let mut answers = String::new();
    for (mode, name) in [("many", ""), ("save", "new.txt"), ("folder", "")] {
        let wish = Wish { mode, title: "Without Files", near: Some(&near), name, types: &[("Texts", "*.txt"), ("Every file", "*.*")], kind: 1 };
        answers += &format!("{mode}: {:?}\n", wish.ask(HWND::default()));
        let _ = std::fs::write(&report, &answers);
    }
}
