//! Drags of files that only come once somebody takes hold of them.

use crate::native::shell;
use kit::Win;
use std::path::{Path, PathBuf};

/// Lets the user drag files that are not in this folder yet. `come` brings them there, before the drag begins: programs
/// here look at what is dragged while it is still on its way.
pub fn drag_later(win: Win, folder: &Path, picks: Vec<(String, bool)>, come: impl Fn() -> bool + 'static) {
    if come() {
        let paths: Vec<PathBuf> = picks.iter().map(|(name, _)| folder.join(name)).collect();
        shell::drag(win, &paths);
    }
}
