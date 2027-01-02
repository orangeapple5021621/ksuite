//! What Write is made of. The Reader shows its own kinds of files on the same paper.

pub mod desk;
pub mod doc;
pub mod docx;
pub mod file;
pub mod lists;
pub mod model;
pub mod odt;
pub mod pack;
pub mod page;
pub mod picture;
pub mod print;
pub mod rtf;
pub mod tools;
pub mod view;

#[cfg(windows)]
#[path = "windows/mod.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/mod.rs"]
mod native;

pub use native::{clip, spell, store};
