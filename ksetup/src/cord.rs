//! Kcord may show Discord's own app with Tangerine's engine, also while its window is closed. So that the engine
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

/// Those of `programs` that would be in the way. Kcord's engine is not, as long as nobody sees or hears it.
pub fn without_quiet(programs: Vec<Program>) -> Vec<Program> {
    let quiet: Vec<u32> = all().filter(|cord| !cord.has_window() && !is_calling(cord)).map(|cord| cord.id).collect();
    left_after(programs, &quiet)
}

/// `programs` without what the processes in `starters` have started, directly or not.
fn left_after(programs: Vec<Program>, starters: &[u32]) -> Vec<Program> {
    let mut gone = starters.to_vec();
    while let Some(next) = programs.iter().find(|program| gone.contains(&program.parent) && !gone.contains(&program.id)) {
        gone.push(next.id);
    }
    programs.into_iter().filter(|program| !gone.contains(&program.id)).collect()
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
    fn only_what_others_started_is_in_the_way() {
        let program = |id, parent| Program { id, parent, path: PathBuf::new() };
        // 10 is Kcord, 20 its engine with two processes, and 30 the browser.
        let all = || vec![program(21, 20), program(20, 10), program(22, 21), program(30, 1), program(31, 30)];
        let ids = |programs: Vec<Program>| programs.iter().map(|program| program.id).collect::<Vec<_>>();
        assert_eq!(ids(left_after(all(), &[10])), [30, 31]);
        assert_eq!(ids(left_after(all(), &[])), [21, 20, 22, 30, 31]);
    }
}
