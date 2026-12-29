//! Choosing files in Files.

use kit::Win;
use kpick::files::Wish;
use std::path::{Path, PathBuf};

const TYPES: [(&str, &str); 2] = [("Text", "*.txt"), ("Every file", "*.*")];

pub fn choose_files(win: Win, near: Option<&Path>) -> Vec<PathBuf> {
    let wish = Wish { mode: "many", title: "Open", near, name: "", types: &TYPES, kind: 0 };
    kit::window::modal(|| wish.ask(win.hwnd))
}

pub fn choose_place(win: Win, near: Option<&Path>, name: &str) -> Option<PathBuf> {
    let kind = !Path::new(name).extension().is_some_and(|ending| ending.eq_ignore_ascii_case("txt")) as usize;
    let wish = Wish { mode: "save", title: "Save as", near, name, types: &TYPES, kind };
    kit::window::modal(|| wish.ask(win.hwnd)).pop()
}
