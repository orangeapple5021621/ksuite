//! Programs whose version the person wants to keep.

use crate::catalogue::folder;

const FILE: &str = "keep.txt";

pub fn all() -> Vec<String> {
    std::fs::read_to_string(folder().join(FILE)).unwrap_or_default().lines().map(|line| line.trim().to_string()).filter(|line| !line.is_empty()).collect()
}

pub fn change(id: &str, on: bool) {
    let mut kept = all();
    kept.retain(|own| !own.eq_ignore_ascii_case(id));
    if on {
        kept.push(id.into());
    }
    let _ = std::fs::write(folder().join(FILE), kept.join("\n"));
}

/// Why a program must not be renewed, whatever the person wants.
pub fn reason(id: &str) -> Option<&'static str> {
    let is_dressed = || kit::settings::folder().join("music").join("xpui.spa").exists();
    (id.eq_ignore_ascii_case("Spotify.Spotify") && is_dressed()).then_some("Kify is made for the version you have")
}
