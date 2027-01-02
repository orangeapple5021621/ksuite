//! Runs Files to let the user choose, while the program that asked keeps drawing.

#[cfg(windows)]
pub use crate::native::{ask, WINDOWS_OWN};

#[cfg(not(windows))]
use crate::linux::ask;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::HWND;

pub enum Answer {
    /// The number of the chosen file type and the files.
    Picked(u32, Vec<PathBuf>),
    Cancelled,
    /// Files is missing, does not want to, or broke down.
    None,
}

/// What a program of the suite wants, which needs no window of Windows in between.
pub struct Wish<'a> {
    /// "open", "many", "folder" or "save".
    pub mode: &'a str,
    pub title: &'a str,
    pub near: Option<&'a Path>,
    pub name: &'a str,
    /// What each kind of file is called, and its patterns.
    pub types: &'a [(&'a str, &'a str)],
    pub kind: usize,
}

impl Wish<'_> {
    /// Shows Files and returns what was chosen, which is nothing if the user changed their mind.
    pub fn ask(&self, owner: HWND) -> Vec<PathBuf> {
        match ask(owner, &self.request(owner)) {
            Answer::Picked(_, paths) => paths,
            Answer::Cancelled => Vec::new(),
            Answer::None => self.ask_system(owner).unwrap_or_default(),
        }
    }

    fn request(&self, owner: HWND) -> String {
        let program = std::env::current_exe().ok().and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
        let mut request = format!("ours\tyes\nmode\t{}\nowner\t{}\nprogram\t{program}\ntitle\t{}\nname\t{}\nkind\t{}\n", self.mode, owner.0 as isize, self.title, self.name, self.kind);
        if let Some(folder) = self.near.and_then(Path::parent) {
            request += &format!("folder\t{}\n", folder.display());
        }
        if self.mode == "save" {
            request += "overwrite\tyes\n";
            request += &format!("ending\t{}\n", Path::new(self.name).extension().unwrap_or_default().to_string_lossy());
        }
        self.types.iter().for_each(|(label, patterns)| request += &format!("type\t{label}\t{patterns}\n"));
        request
    }
}

pub(crate) fn read(text: &str) -> Answer {
    let mut lines = text.lines();
    match lines.next() {
        Some("cancelled") => Answer::Cancelled,
        Some("picked") => {
            let kind = lines.next().and_then(|kind| kind.parse().ok()).unwrap_or(0);
            let paths: Vec<PathBuf> = lines.map(PathBuf::from).collect();
            if paths.is_empty() { Answer::None } else { Answer::Picked(kind, paths) }
        }
        _ => Answer::None,
    }
}
