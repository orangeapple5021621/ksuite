//! Kcord may show Discord's own app as a page of Tangerine, also while its window is closed. So that Tangerine
//! can be exchanged, Kcord ends for a moment and comes back as it was.

use crate::running::{self, Program};
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use windows::core::w;

const NAME: &str = "kcord.exe";
/// Writing down what the page keeps takes a moment.
const PATIENCE: usize = 80;

/// How Kcord was before it ended.
pub struct Cord {
    path: PathBuf,
    was_shown: bool,
}

fn all() -> impl Iterator<Item = Program> {
    running::all().into_iter().filter(|program| program.path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(NAME)))
}

fn is_calling(cord: &Program) -> bool {
    cord.is_marked("Kcord", w!("ksuite busy"))
}

/// Whether somebody is in a call right now.
pub fn is_busy() -> bool {
    all().any(|cord| is_calling(&cord))
}

/// Whether Kcord runs and nobody sees or hears it, so that nobody would miss it for a moment.
pub fn is_quiet() -> bool {
    are_quiet(&all().map(|cord| (cord.has_window(), is_calling(&cord))).collect::<Vec<_>>())
}

/// `cords` tells of each Kcord whether it shows a window and whether somebody is in a call.
fn are_quiet(cords: &[(bool, bool)]) -> bool {
    !cords.is_empty() && cords.iter().all(|(is_shown, calls)| !is_shown && !calls)
}

/// Ends Kcord and tells how to bring it back.
pub fn end() -> Option<Cord> {
    let cord = all().next()?;
    let was = Cord { path: cord.path.clone(), was_shown: cord.has_window() };
    let _ = Command::new(&was.path).arg("--quit").spawn();
    let is_gone = (0..PATIENCE).any(|_| {
        std::thread::sleep(Duration::from_millis(100));
        !all().any(|other| other.id == cord.id)
    });
    if !is_gone {
        cord.end();
    }
    Some(was)
}

impl Cord {
    /// The program and what to start it with.
    pub fn back(&self) -> (&PathBuf, &'static str) {
        (&self.path, if self.was_shown { "" } else { "--away" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_kcord_that_nobody_sees_or_hears_is_quiet() {
        assert!(are_quiet(&[(false, false)]));
        // Without Kcord, whatever runs of Tangerine is somebody's browser.
        assert!(!are_quiet(&[]) && !are_quiet(&[(true, false)]) && !are_quiet(&[(false, true)]) && !are_quiet(&[(false, false), (true, false)]));
    }
}
