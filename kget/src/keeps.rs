//! Programs whose version the person wants to keep.

use crate::folder;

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
