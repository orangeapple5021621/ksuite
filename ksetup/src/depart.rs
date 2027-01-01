//! Takes files of Windows out of its folders, keeps them where only administrators can touch them, and puts
//! them back. They belong to Windows' own installer, so this uses the rights that programs for backups have,
//! which leave everything about the files as it is.

use crate::ban::claim_backup_rights;
use std::io::Read;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SHARING_VIOLATION, ERROR_VIRUS_DELETED, ERROR_VIRUS_INFECTED, HANDLE};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// What stands under the name of a file that is gone, so that asking for it leads to ours.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stand {
    Nothing,
    Program,
    /// A page of the Control Panel, for programs with 64 and with 32 bits.
    Panel,
    OldPanel,
    Console,
}

pub const PROGRAM: &str = "kway.exe";
pub const PANEL: &str = "kpanel.dll";
pub const OLD_PANEL: &str = "kpanel32.dll";
pub const CONSOLE: &str = "kway.msc";
/// How ours can be told from the files of Windows, also after another version of the suite.
const MARK: &str = "K Suite in place of Windows";

#[derive(PartialEq, Debug)]
enum There {
    Nothing,
    /// The stand of this version.
    Ours,
    /// One of an older version.
    Outdated,
    Theirs,
    /// Something keeps it from being read, as virus protection does with a file it does not like.
    Blocked,
}

impl Stand {
    pub const ALL: [Self; 5] = [Self::Nothing, Self::Program, Self::Panel, Self::OldPanel, Self::Console];

    fn file(self) -> Option<PathBuf> {
        let name = match self {
            Self::Nothing => return None,
            Self::Program => PROGRAM,
            Self::Panel => PANEL,
            Self::OldPanel => OLD_PANEL,
            Self::Console => CONSOLE,
        };
        Some(crate::machine::folder().join(name))
    }
}

fn kept() -> PathBuf {
    crate::machine::folder().join("Removed")
}

fn keep(file: &Path) -> PathBuf {
    kept().join(file.components().filter(|part| matches!(part, std::path::Component::Normal(_))).collect::<PathBuf>())
}

/// None if this Windows does not have it.
pub fn is_gone(file: &Path, stand: Stand) -> Option<bool> {
    match look(file, stand) {
        There::Theirs => Some(false),
        There::Ours => Some(true),
        There::Outdated | There::Blocked => Some(false),
        There::Nothing => keep(file).exists().then_some(stand == Stand::Nothing),
    }
}

fn look(file: &Path, stand: Stand) -> There {
    if !file.exists() {
        return There::Nothing;
    }
    match stand.file() {
        Some(ours) if is_same(file, &ours) => There::Ours,
        _ if !can_be_read(file) => There::Blocked,
        _ if is_ours(file) => There::Outdated,
        _ => There::Theirs,
    }
}

fn can_be_read(file: &Path) -> bool {
    file.is_dir() || read_one(file).is_ok()
}

fn read_one(file: &Path) -> std::io::Result<usize> {
    std::fs::File::open(file)?.read(&mut [0])
}

/// Virus protection has removed it or lets nobody have it. Somebody who only has it open at the moment does not count.
pub fn is_taken(file: &Path) -> bool {
    let is_about_a_virus = |code: i32| [ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED].iter().any(|known| known.0 as i32 == code);
    read_one(file).is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound || error.raw_os_error().is_some_and(is_about_a_virus))
}

/// Whether nothing of ours is under this name any more, although Windows' own had to leave it.
pub fn is_lost(file: &Path, stand: Stand) -> bool {
    stand != Stand::Nothing && keep(file).exists() && is_taken(file)
}

fn is_ours(file: &Path) -> bool {
    match file.extension() {
        Some(ending) if ending == "msc" => std::fs::read(file).is_ok_and(|text| text.windows(MARK.len()).any(|part| part == MARK.as_bytes())),
        _ if file.is_dir() => false,
        _ => kit::program::description(&file.to_string_lossy()).is_some_and(|text| text == MARK),
    }
}

/// Two names of one file.
fn is_same(one: &Path, other: &Path) -> bool {
    let number = |file: &Path| unsafe {
        let open = open(file, FILE_READ_ATTRIBUTES.0).ok()?;
        let mut about = BY_HANDLE_FILE_INFORMATION::default();
        GetFileInformationByHandle(*open, &mut about).ok()?;
        Some((about.dwVolumeSerialNumber, about.nFileIndexHigh, about.nFileIndexLow))
    };
    number(one).is_some_and(|number_of_one| number(other) == Some(number_of_one))
}

pub fn leave(file: &Path, stand: Stand) -> Result<()> {
    claim_backup_rights()?;
    let ours = stand.file();
    if ours.as_ref().is_some_and(|ours| !can_be_read(ours)) {
        return Err(ERROR_FILE_NOT_FOUND.into());
    }
    match look(file, stand) {
        There::Ours => return Ok(()),
        There::Theirs => carry(file, &keep(file))?,
        There::Outdated => wipe(file)?,
        There::Blocked if keep(file).exists() => wipe(file)?,
        There::Blocked => return Err(ERROR_SHARING_VIOLATION.into()),
        There::Nothing => {}
    }
    let Some(ours) = ours else { return Ok(()) };
    let put = std::fs::hard_link(&ours, file).or_else(|_| std::fs::copy(&ours, file).map(|_| ())).map_err(Error::from);
    if put.is_err() {
        let _ = carry(&keep(file), file);
    }
    put
}

pub fn come_back(file: &Path) -> Result<()> {
    claim_backup_rights()?;
    let kept_as = keep(file);
    let was_ours = is_stand(file, &kept_as);
    if was_ours {
        wipe(file)?;
    }
    if was_ours && !kept_as.exists() {
        repair(file);
    }
    if kept_as.exists() {
        // An update of Windows may have brought a newer one in the meantime.
        if file.exists() && !file.is_dir() { wipe(&kept_as)? } else { carry(&kept_as, file)? }
    }
    let mut folder = kept_as.parent();
    while let Some(empty) = folder.filter(|folder| folder.starts_with(kept()) && std::fs::remove_dir(folder).is_ok()) {
        folder = empty.parent();
    }
    Ok(())
}

/// What is kept is the only one left, so it must not go for a file that merely could not be read.
fn is_stand(file: &Path, kept_as: &Path) -> bool {
    let is_one = || Stand::ALL.iter().filter_map(|stand| stand.file()).any(|ours| is_same(file, &ours));
    file.exists() && !file.is_dir() && (is_one() || if can_be_read(file) { is_ours(file) } else { kept_as.exists() })
}

/// Windows has another copy of everything and puts it back itself.
fn repair(file: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("sfc.exe").arg(format!("/scanfile={}", file.display())).creation_flags(CREATE_NO_WINDOW.0).status();
}

/// Moves a file or a folder. What is there already in the other place gives way, and folders are joined.
fn carry(from: &Path, to: &Path) -> Result<()> {
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // A folder does not move while anything in it is open. Its files do.
    if from.is_dir() && (to.is_dir() || rename(from, to).is_err()) {
        std::fs::create_dir_all(to)?;
        for child in std::fs::read_dir(from)?.flatten() {
            carry(&child.path(), &to.join(child.file_name()))?;
        }
        return wipe(from);
    }
    if !from.exists() {
        return Ok(());
    }
    if to.exists() {
        wipe(to)?;
    }
    rename(from, to)
}

fn rename(from: &Path, to: &Path) -> Result<()> {
    let name: Vec<u16> = HSTRING::from(to.as_os_str()).iter().copied().collect();
    let size = std::mem::offset_of!(FILE_RENAME_INFO, FileName) + (name.len() + 1) * 2;
    let mut buffer = vec![0u64; size.div_ceil(8)];
    unsafe {
        let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        (*info).FileNameLength = name.len() as u32 * 2;
        (&raw mut (*info).FileName).cast::<u16>().copy_from(name.as_ptr(), name.len());
        SetFileInformationByHandle(*open(from, DELETE.0 | SYNCHRONIZE.0)?, FileRenameInfo, info.cast(), size as u32)
    }
}

/// Removes it for good. A program that runs only loses its name here, and goes when it ends.
fn wipe(path: &Path) -> Result<()> {
    if path.is_dir() {
        for child in std::fs::read_dir(path)?.flatten() {
            wipe(&child.path())?;
        }
    }
    let flags = [FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE].iter().fold(0, |all, flag| all | flag.0);
    let how = FILE_DISPOSITION_INFO_EX { Flags: FILE_DISPOSITION_INFO_EX_FLAGS(flags) };
    unsafe { SetFileInformationByHandle(*open(path, DELETE.0 | SYNCHRONIZE.0)?, FileDispositionInfoEx, (&raw const how).cast(), size_of_val(&how) as u32) }
}

unsafe fn open(path: &Path, rights: u32) -> Result<Owned<HANDLE>> {
    let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
    Ok(Owned::new(CreateFileW(&HSTRING::from(path.as_os_str()), rights, share, None, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT, None)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_in_use_is_not_taken() {
        use std::os::windows::fs::OpenOptionsExt;
        let file = std::env::temp_dir().join(format!("ksetup taken {}", std::process::id()));
        assert!(is_taken(&file));
        std::fs::write(&file, "x").unwrap();
        assert!(!is_taken(&file));
        let used = std::fs::OpenOptions::new().read(true).share_mode(0).open(&file).unwrap();
        assert!(!can_be_read(&file) && !is_taken(&file));
        drop(used);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn only_a_stand_that_is_gone_is_lost() {
        let notepad = Path::new(r"C:\Windows\notepad.exe");
        assert!(!is_lost(notepad, Stand::Program), "it is there, whoever it belongs to");
        let nowhere = Path::new(r"C:\Windows\ksetup nowhere.exe");
        assert!(!is_lost(nowhere, Stand::Program), "this Windows never had it");
    }

    #[test]
    fn files_and_folders_move_and_join() {
        let place = std::env::temp_dir().join(format!("ksetup carry {}", std::process::id()));
        let (from, to) = (place.join("from"), place.join("deep").join("to"));
        std::fs::create_dir_all(from.join("inner")).unwrap();
        std::fs::write(from.join("inner").join("a.txt"), "new").unwrap();
        std::fs::write(from.join("b.txt"), "b").unwrap();
        carry(&from, &to).unwrap();
        assert!(!from.exists() && to.join("b.txt").exists());
        // Once more with something newer, as after an update.
        std::fs::create_dir_all(from.join("inner")).unwrap();
        std::fs::write(from.join("inner").join("a.txt"), "newer").unwrap();
        carry(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("inner").join("a.txt")).unwrap(), "newer");
        assert!(!from.exists() && to.join("b.txt").exists());
        wipe(&place).unwrap();
        assert!(!place.exists());
    }

    #[test]
    fn a_file_is_itself_under_both_names() {
        let (one, other) = (std::env::temp_dir().join(format!("ksetup one {}", std::process::id())), std::env::temp_dir().join(format!("ksetup other {}", std::process::id())));
        std::fs::write(&one, "x").unwrap();
        std::fs::hard_link(&one, &other).unwrap();
        assert!(is_same(&one, &other));
        std::fs::remove_file(&other).unwrap();
        std::fs::copy(&one, &other).unwrap();
        assert!(!is_same(&one, &other));
        std::fs::remove_file(one).unwrap();
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn a_blocked_stand_does_not_cost_the_original() {
        use std::os::windows::fs::OpenOptionsExt;
        let place = std::env::temp_dir().join(format!("ksetup blocked {}", std::process::id()));
        let (file, kept) = (place.join("a.exe"), place.join("kept.exe"));
        std::fs::create_dir_all(&place).unwrap();
        std::fs::write(&file, "x").unwrap();
        std::fs::write(&kept, "original").unwrap();
        assert!(!is_stand(&file, &kept), "a file of Windows that an update brought");
        let block = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_DELETE.0).open(&file).unwrap();
        assert!(!can_be_read(&file) && is_stand(&file, &kept));
        assert!(!is_stand(&file, &place.join("nothing.exe")), "without the original it has to stay");
        drop(block);
        std::fs::remove_dir_all(place).unwrap();
    }

    #[test]
    fn files_of_windows_are_not_ours() {
        assert!(!is_ours(Path::new(r"C:\Windows\System32\hostname.exe")) && !is_ours(Path::new(r"C:\Windows\System32\azman.msc")));
    }
}
