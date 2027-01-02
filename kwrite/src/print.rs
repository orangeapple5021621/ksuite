//! Hands whole sheets to the suite's own printing.

use crate::model::Sheet;
pub use crate::native::print::{draw, draw_picture};
use crate::page::Page;
use std::path::Path;
use windows::core::Result;

/// Returns what went wrong, if anything did.
pub fn print(page: Page, sheet: &Sheet, name: &str) -> Option<&'static str> {
    hand_in(name, |folder| draw(page, sheet, folder).map(|_| ()))
}

/// Has sheets drawn into a folder, and gives them to what prints.
pub fn hand_in(name: &str, draw: impl FnOnce(&Path) -> Result<()>) -> Option<&'static str> {
    const FAILED: Option<&str> = Some("It could not be printed");
    let Some(program) = kit::sibling("kprint.exe") else { return Some("The part of K Suite that prints is missing") };
    let moment = std::time::SystemTime::now().duration_since(std::time::SystemTime::UNIX_EPOCH).unwrap_or_default().as_millis();
    let all = std::env::temp_dir().join("K Suite print");
    sweep(&all);
    let folder = all.join(format!("{moment}-{}", std::process::id()));
    if std::fs::create_dir_all(&folder).is_err() || draw(&folder).is_err() {
        let _ = std::fs::remove_dir_all(&folder);
        return FAILED;
    }
    let started = kit::begin(std::process::Command::new(program).args(["--once", "--name", name]).arg(&folder));
    if started.is_err() { FAILED } else { None }
}

/// The printing deletes its sheets itself, unless it came to a sudden end. Nobody prints for a whole day.
fn sweep(all: &Path) {
    let is_old = |entry: &std::fs::DirEntry| {
        let changed = entry.metadata().and_then(|about| about.modified()).ok();
        changed.and_then(|moment| moment.elapsed().ok()).is_some_and(|age| age.as_secs() > 24 * 60 * 60)
    };
    let old = std::fs::read_dir(all).into_iter().flatten().flatten().filter(is_old);
    old.for_each(|entry| _ = std::fs::remove_dir_all(entry.path()));
}
