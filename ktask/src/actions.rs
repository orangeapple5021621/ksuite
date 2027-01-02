//! Ending programs.

use crate::native::{ask_as_admin, NEEDED};
use crate::sample::Program;
pub use kit::program::end;

/// The computer stops working or signs out without it.
pub fn is_needed(file: &str) -> bool {
    NEEDED.contains(&file.to_lowercase().as_str())
}

/// Ends every process of a program.
pub fn end_all(program: &Program) {
    end_each(program.ids.iter().copied());
}

/// Ends processes, as administrator where that is needed.
pub fn end_each(ids: impl Iterator<Item = u32>) {
    let left: Vec<String> = ids.filter(|id| !end(*id)).map(|id| id.to_string()).collect();
    if !left.is_empty() {
        ask_as_admin(["--end".into()].into_iter().chain(left));
    }
}
