//! Unpacks archives, which are folders for Windows' own Explorer.

use crate::history::{self, Step};
use std::path::{Path, PathBuf};

const ENDINGS: [&str; 10] = ["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "zst", "cab"];

pub fn knows(file: &Path) -> bool {
    file.extension().is_some_and(|ending| ENDINGS.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

/// Unpacks a file with others in it into a new folder beside it, while that folder is already on show.
pub fn beside(archive: PathBuf) -> Option<PathBuf> {
    let name = archive.file_stem()?.to_string_lossy().trim_end_matches(".tar").to_string();
    let names = (1..).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") });
    let folder = names.map(|name| archive.with_file_name(name)).find(|folder| !folder.exists())?;
    std::fs::create_dir(&folder).ok()?;
    let into = folder.clone();
    crate::shell::finish_later(std::thread::spawn(move || {
        if crate::shell::tar(&archive, &into) {
            history::keep(vec![Step::Made(into.clone())]);
        } else {
            // It has a password, or is damaged.
            let _ = std::fs::remove_dir(&into);
            crate::shell::say("This file cannot be unpacked", &archive.to_string_lossy());
        }
        // Files from the internet stay marked as such, so Windows keeps asking before it runs them.
        if let Ok(mark) = std::fs::read(format!("{}:Zone.Identifier", archive.display())) {
            mark_all(&into, &mark);
        }
    }));
    Some(folder)
}

fn mark_all(folder: &Path, mark: &[u8]) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => mark_all(&entry.path(), mark),
            Ok(kind) if kind.is_file() => _ = std::fs::write(format!("{}:Zone.Identifier", entry.path().display()), mark),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_become_a_folder_beside_them() {
        let place = std::env::temp_dir().join(format!("kfiles unpack {}", std::process::id()));
        std::fs::create_dir_all(place.join("in/sub")).unwrap();
        std::fs::write(place.join("in/sub/a b.txt"), "hello").unwrap();
        let archive = place.join("my things.zip");
        let made = std::process::Command::new(crate::shell::tar_program()).args(["-a", "-cf"]).arg(&archive).arg("-C").arg(place.join("in")).arg("sub").status();
        assert!(made.unwrap().success());
        std::fs::write(format!("{}:Zone.Identifier", archive.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        for name in ["my things", "my things 2"] {
            let folder = beside(archive.clone()).unwrap();
            crate::shell::finish_opening();
            assert_eq!(folder, place.join(name));
            assert_eq!(std::fs::read_to_string(folder.join("sub/a b.txt")).unwrap(), "hello");
            assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", folder.join("sub/a b.txt").display())).unwrap().contains("ZoneId=3"));
        }
        std::fs::remove_dir_all(place).unwrap();
    }
}
