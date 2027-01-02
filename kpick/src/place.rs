//! What a folder window of the system would show.

use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug)]
pub enum Place {
    Folder(PathBuf),
    /// A file, which may have others in it.
    File(PathBuf),
    Start,
    Bin,
    /// The Control Panel, or the item of it with this class. Ours has the same.
    Panel(Option<String>),
    /// Something that only Explorer can show.
    Other,
}
