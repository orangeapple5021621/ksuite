//! What the window asks of the programs around it.

use crate::native;
use kit::Win;
use kpick::files::Wish;
use std::path::{Path, PathBuf};

pub fn choose_picture(win: Win, folder: bool, near: Option<&Path>) -> Option<PathBuf> {
    const TYPES: [(&str, &str); 2] = [("Pictures", "*.gif;*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.heic;*.avif;*.tif;*.tiff"), ("Every file", "*.*")];
    let wish = Wish { mode: if folder { "folder" } else { "open" }, title: "Background", near, name: "", types: if folder { &[] } else { &TYPES }, kind: 0 };
    kit::window::modal(|| wish.ask(win.hwnd)).pop()
}

/// Opens an address in the browser. A program could print anything as a link, so files are only shown.
pub fn open_link(address: &str) {
    let lower = address.to_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|start| lower.starts_with(start)) {
        kit::open(address);
    } else if let Some(path) = native::desk::file_of(address) {
        match kit::sibling("kfiles.exe").filter(|_| path.exists()) {
            Some(files) => {
                let way: &[&str] = if path.is_dir() { &[] } else { &["--select"] };
                let _ = kit::begin(std::process::Command::new(files).args(way).arg(path));
            }
            None if path.exists() => kit::show_in_folder(&path),
            None => {}
        }
    }
}

/// Starts this program once more.
pub fn another(arguments: &[&str]) {
    if let Ok(own) = std::env::current_exe() {
        let _ = kit::begin(std::process::Command::new(own).args(arguments));
    }
}
