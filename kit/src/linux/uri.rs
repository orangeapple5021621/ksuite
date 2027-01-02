//! Files as links, which is how programs of a Linux desktop name them to each other.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// The file behind "file:///home/me/a%20b.txt".
pub fn to_path(link: &str) -> Option<PathBuf> {
    let path = link.trim().strip_prefix("file://")?;
    // The name of this computer may stand in front.
    let mut bytes = path[path.find('/')?..].bytes();
    let mut plain = Vec::new();
    while let Some(byte) = bytes.next() {
        let digit = |byte: Option<u8>| (byte? as char).to_digit(16);
        plain.push(if byte == b'%' { (digit(bytes.next())? * 16 + digit(bytes.next())?) as u8 } else { byte });
    }
    Some(OsString::from_vec(plain).into())
}

pub fn of_path(path: &Path) -> String {
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"/-._~".contains(byte);
    let rest: String = path.as_os_str().as_bytes().iter().map(|byte| if plain(byte) { (*byte as char).to_string() } else { format!("%{byte:02X}") }).collect();
    format!("file://{rest}")
}

/// A list of them, as it comes with what is dragged or copied.
pub fn to_paths(list: &str) -> Vec<PathBuf> {
    list.lines().filter(|line| !line.starts_with('#')).filter_map(to_path).collect()
}

pub fn of_paths(paths: &[PathBuf]) -> String {
    paths.iter().map(|path| of_path(path) + "\r\n").collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_files_and_back() {
        let list = "# a note\r\nfile:///home/me/a%20b%C3%BC.txt\r\nhttps://example.org/c\r\nfile://here/tmp/d\r\n";
        let paths = [PathBuf::from("/home/me/a b\u{FC}.txt"), PathBuf::from("/tmp/d")];
        assert_eq!(to_paths(list), paths);
        assert_eq!(to_paths(&of_paths(&paths)), paths);
    }
}
