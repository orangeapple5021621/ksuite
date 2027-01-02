//! How files are replaced and held here.

use std::fs::{File, OpenOptions};
use std::io::{Error, ErrorKind, Result};
use std::path::Path;

pub use kit::paper::is_letter_country;

/// Puts a new file in the place of an old one, which keeps its rights.
pub fn replace(path: &Path, new: &Path) -> Result<()> {
    // What a link leads to is replaced, and not the link.
    let path = path.canonicalize()?;
    std::fs::set_permissions(new, std::fs::metadata(&path)?.permissions())?;
    if new.parent() != path.parent() {
        return Err(ErrorKind::CrossesDevices.into());
    }
    std::fs::rename(new, path)
}

/// Opens a draft for this program alone.
pub fn hold(path: &Path, is_new: bool) -> Result<File> {
    let file = OpenOptions::new().write(true).create(is_new).truncate(false).open(path)?;
    file.try_lock().map_err(Error::from)?;
    Ok(file)
}
