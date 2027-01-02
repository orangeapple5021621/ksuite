//! Programs as Linux has them: from the system's own tool, with what AppStream says about them, and from Flatpak.

mod apt;
pub mod catalogue;
mod flatpak;
pub mod known;
pub mod offer;
mod pacman;
mod root;
pub mod store;
mod stream;
pub mod there;
mod tool;
pub mod work;

/// What every thread does first.
pub fn begin() {}

/// Whether this is the part that runs with the rights of the whole computer. It has no window.
pub fn serves(words: &[&str]) -> bool {
    match words {
        [root::WORD, rest @ ..] => std::process::exit(root::run(rest)),
        // This is done for anybody, so nothing may come along with it.
        [root::LOOK, rest @ ..] => std::process::exit(root::run(if rest.is_empty() { &["look"] } else { &[] })),
        _ => false,
    }
}

/// What brings further lists along.
pub const ADDS_MORE: &str = catalogue::FLATHUB;

/// For `Shelf`: what programs look like that have no icon of their own.
pub fn picture_of_programs() -> String {
    "package-x-generic".into()
}
