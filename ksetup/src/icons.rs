//! Icons of one's own: `kcord.ico` in the suite's folder `icons` takes the place of Kcord's icon, and so on for every other program.
//! They stay through updates. All other programs stay byte for byte the way they were published, so that virus protection can get to
//! know them. The icons that Windows has for the same things are only drawn where the suite shows its programs (`kit::dress`).

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::LibraryLoader::*;

const ICON: PCWSTR = PCWSTR(3 as _);
const GROUP: PCWSTR = PCWSTR(14 as _);
/// What `icons/resources.py` writes: the programs show the group with this number, in this language.
const FIRST: PCWSTR = PCWSTR(1 as _);
const LANGUAGE: u16 = 0x409;

/// Gives the programs in `folder` the icons that lie in `own`.
pub fn dress(folder: &Path, own: &Path) {
    let icons: Vec<PathBuf> = std::fs::read_dir(own).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    for icon in icons.iter().filter(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("ico"))) {
        let program = folder.join(icon.file_stem().unwrap_or_default()).with_extension("exe");
        // The installer has to stay the way it was signed.
        if program.exists() && !program.ends_with("ksetup.exe") {
            let _ = std::fs::read(icon).and_then(|icon| change(&program, &icon));
        }
    }
}

/// Works on a copy, so that the program stays whole whatever happens.
fn change(program: &Path, icon: &[u8]) -> Result<()> {
    let (group, pictures) = parts(icon).ok_or(Error::other("this is no icon"))?;
    let copy = program.with_extension("dressed");
    std::fs::copy(program, &copy)?;
    let changed = unsafe {
        BeginUpdateResourceW(&HSTRING::from(copy.as_os_str()), false).and_then(|update| {
            let put = |kind, name, data: &[u8]| UpdateResourceW(update, kind, name, LANGUAGE, Some(data.as_ptr().cast()), data.len() as u32);
            let all = pictures.iter().enumerate().try_for_each(|(i, picture)| put(ICON, PCWSTR((i + 1) as _), picture)).and_then(|_| put(GROUP, FIRST, &group));
            EndUpdateResourceW(update, all.is_err()).and(all)
        })
    };
    let done = changed.map_err(Error::from).and_then(|_| std::fs::rename(&copy, program));
    let _ = std::fs::remove_file(copy);
    done
}

/// Splits an icon file into the list that programs have of their pictures, and the pictures.
fn parts(icon: &[u8]) -> Option<(Vec<u8>, Vec<&[u8]>)> {
    const HEAD: usize = 6;
    const ENTRY: usize = 16;
    let count = u16::from_le_bytes(icon.get(4..HEAD)?.try_into().ok()?);
    let (mut group, mut pictures) = (icon[..HEAD].to_vec(), Vec::new());
    for i in 0..count {
        let entry = icon.get(HEAD + i as usize * ENTRY..)?.get(..ENTRY)?;
        let number = |at: usize| u32::from_le_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]) as usize;
        pictures.push(icon.get(number(12)..)?.get(..number(8))?);
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    (icon.starts_with(&[0, 0, 1, 0]) && count > 0).then_some((group, pictures))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_shows_another_icon_and_still_runs() {
        let folder = std::env::temp_dir().join(format!("ksetup icons {}", std::process::id()));
        std::fs::create_dir_all(folder.join("own")).unwrap();
        let program = folder.join("hostname.exe");
        std::fs::copy(r"C:\Windows\System32\hostname.exe", &program).unwrap();
        let picture = [7u8; 40];
        let icon = [&[0, 0, 1, 0, 1, 0][..], &[16, 16, 0, 0, 1, 0, 32, 0], &40u32.to_le_bytes(), &22u32.to_le_bytes(), &picture].concat();
        std::fs::write(folder.join(r"own\hostname.ico"), icon).unwrap();
        std::fs::write(folder.join(r"own\other.ico"), "no icon").unwrap();
        let before = std::fs::read(&program).unwrap();
        dress(&folder, &folder.join("own"));
        let after = std::fs::read(&program).unwrap();
        assert!(before != after && after.windows(40).any(|bytes| bytes == picture));
        assert!(std::process::Command::new(&program).output().unwrap().status.success());
        assert_eq!(parts(b"no icon"), None);
        let program = folder.join("ktask.exe");
        std::fs::write(&program, &before).unwrap();
        dress(&folder, &folder.join("own"));
        assert!(std::fs::read(program).unwrap() == before, "nobody gave it another");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
