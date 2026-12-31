//! A stick that starts a PC whose Windows does not start any more, instead of Windows' "Recovery Drive".

use super::disks;
use crate::rows::{Group, Row};
use crate::pages::Page;
use crate::wmi::{large, Directory, Thing};
use crate::{admin, worker};
use kit::registry::{text, MACHINE};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::Variant::VARIANT;

const STORAGE: &str = r"root\microsoft\windows\storage";
const SERVICING: &str = r"SYSTEM\CurrentControlSet\Control\SecureBoot\Servicing";
const USB: u64 = 7;
const GIGA: u64 = 1 << 30;
/// Every PC starts from this kind, and Windows makes it no larger.
const LARGEST: u64 = 32 * GIGA - (1 << 20);
const FAT32_WITH_LBA: i32 = 12;
const MBR: i32 = 1;
/// The style of a disk on which nothing is set up.
const EMPTY: u64 = 0;

/// The stick that is being made, and what became of it.
static WORK: Mutex<Option<(u32, &str)>> = Mutex::new(None);

pub fn read() -> Group {
    let sticks = Directory::open(STORAGE).and_then(|storage| sticks(&storage)).unwrap_or_default();
    let work = *WORK.lock().unwrap();
    let mut rows: Vec<Row> = sticks.iter().map(|stick| {
        let number = stick.number("Number") as u32;
        let (name, size) = (stick.text("FriendlyName"), disks::size(stick.number("Size")));
        match work.filter(|(at, _)| *at == number) {
            Some((_, words)) if words.ends_with('\u{2026}') => Row::value("\u{E88E}", format!("{name}, {size}"), words),
            state => Row::careful("\u{E88E}", format!("{name}, {size}"), "Make it", move || start(number)).note(state.map_or("Everything on it is erased first", |(_, words)| words)),
        }
    }).collect();
    if rows.is_empty() {
        rows.push(Row::value("\u{E88E}", "Plug in a USB stick", "").note("One of at least 2 GB. From it, a PC starts whose Windows does not start any more"));
    }
    Group::new("A stick for the day when nothing starts", rows)
}

fn start(number: u32) {
    *WORK.lock().unwrap() = Some((number, "Being made\u{2026}"));
    std::thread::spawn(move || {
        let done = admin::ask(&["repair stick", &number.to_string()]);
        *WORK.lock().unwrap() = Some((number, if done { "Done. Keep it somewhere safe, and choose it when the PC starts" } else { "That did not work, or it was not allowed" }));
        worker::load(Page::Repairs);
    });
}

fn sticks(storage: &Directory) -> Result<Vec<Thing>> {
    let mut all = storage.find("SELECT * FROM MSFT_Disk")?;
    all.retain(|disk| disk.number("BusType") == USB && disk.number("Size") > 2 * GIGA * 9 / 10 && !disk.is("IsBoot") && !disk.is("IsSystem") && !disk.is("IsReadOnly"));
    Ok(all)
}

/// This runs with administrator rights.
pub fn make(number: &str) -> bool {
    worker::prepare();
    number.parse().map_err(|_| Error::empty()).and_then(|number| {
        let image = image().ok_or_else(Error::empty)?;
        // Nothing is erased before it is sure that everything for the stick is there.
        let parts = parts(&windows());
        if parts.iter().any(|(from, _)| !from.exists()) {
            return Err(Error::empty());
        }
        let stick = prepare(number)?;
        fill(&stick, &image, &parts).map_err(|_| Error::empty())
    }).is_ok()
}

fn windows() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()))
}

/// Erases the stick and gives its drive back, such as `E:\`.
fn prepare(number: u32) -> Result<PathBuf> {
    let storage = Directory::open(STORAGE)?;
    let find = || sticks(&storage)?.into_iter().find(|stick| stick.number("Number") == number as u64).ok_or_else(Error::empty);
    let yes = || VARIANT::from(true);
    // Windows refuses to clear one that is empty already.
    let stick = find()?;
    if stick.number("PartitionStyle") != EMPTY {
        storage.have(&stick, "Clear", &[("RemoveData", yes()), ("RemoveOEM", yes())])?;
    }
    storage.have(&find()?, "Initialize", &[("PartitionStyle", VARIANT::from(MBR))])?;
    let stick = find()?;
    let size = match stick.number("LargestFreeExtent") {
        free if free > LARGEST => ("Size", large(LARGEST)),
        _ => ("UseMaximumSize", yes()),
    };
    storage.have(&stick, "CreatePartition", &[size, ("MbrType", VARIANT::from(FAT32_WITH_LBA)), ("IsActive", yes()), ("AssignDriveLetter", yes())])?;
    let part = storage.find("SELECT * FROM MSFT_Partition")?.into_iter().find(|part| part.number("DiskNumber") == number as u64).ok_or_else(Error::empty)?;
    let letter = part.letter("DriveLetter").ok_or_else(Error::empty)?;
    let volume = storage.find("SELECT * FROM MSFT_Volume")?.into_iter().find(|volume| volume.letter("DriveLetter") == Some(letter)).ok_or_else(Error::empty)?;
    storage.have(&volume, "Format", &[("FileSystem", VARIANT::from("FAT32")), ("FileSystemLabel", VARIANT::from("REPAIR")), ("Full", VARIANT::from(false)), ("Force", yes())])?;
    Ok(PathBuf::from(format!(r"{letter}:\")))
}

/// Windows' own repair tools. They lie on a part of the drive without a letter.
fn image() -> Option<PathBuf> {
    let said = Command::new("reagentc.exe").arg("/info").output().map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
    let places = place(&said).into_iter().chain([windows().join(r"System32\Recovery")]);
    places.map(|folder| folder.join("winre.wim")).find(|file| fs::metadata(file).is_ok())
}

/// The line has another name in every language, but the path always looks the same.
fn place(said: &str) -> Option<PathBuf> {
    said.lines().find_map(|line| line.find(r"\\?\").map(|at| PathBuf::from(line[at..].trim())))
}

/// What a stick needs to start, for old and new PCs: from where, and to where.
fn parts(windows: &Path) -> Vec<(PathBuf, &'static str)> {
    let boot = windows.join("Boot");
    // PCs that trust only Microsoft's newer signature do not start with the older one.
    let is_new = text(MACHINE, SERVICING, "UEFICA2023Status").is_some_and(|state| state == "Updated");
    let newer = boot.join(r"EFI_EX\bootmgfw_EX.efi");
    let starter = if is_new && newer.exists() { newer } else { boot.join(r"EFI\bootmgfw.efi") };
    vec![
        (starter, if cfg!(target_arch = "aarch64") { r"EFI\Boot\bootaa64.efi" } else { r"EFI\Boot\bootx64.efi" }),
        (boot.join(r"DVD\EFI\BCD"), r"EFI\Microsoft\Boot\BCD"),
        (boot.join(r"DVD\PCAT\BCD"), r"Boot\BCD"),
        (boot.join(r"DVD\EFI\boot.sdi"), r"Boot\boot.sdi"),
        (boot.join(r"PCAT\bootmgr"), "bootmgr"),
        (boot.join("Fonts"), r"EFI\Microsoft\Boot\Fonts"),
        (boot.join("Fonts"), r"Boot\Fonts"),
        (boot.join("Resources"), r"EFI\Microsoft\Boot\Resources"),
    ]
}

fn fill(stick: &Path, image: &Path, parts: &[(PathBuf, &str)]) -> std::io::Result<()> {
    for (from, to) in parts {
        copy(from, &stick.join(to))?;
    }
    copy(image, &stick.join(r"sources\boot.wim"))?;
    // The stick may be pulled out as soon as it is said to be done.
    fs::OpenOptions::new().write(true).open(stick.join(r"sources\boot.wim"))?.sync_all()
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        return fs::read_dir(from)?.flatten().try_for_each(|entry| copy(&entry.path(), &to.join(entry.file_name())));
    }
    to.parent().map_or(Ok(()), fs::create_dir_all)?;
    let (mut source, mut target) = (fs::File::open(from)?, fs::File::create(to)?);
    std::io::copy(&mut source, &mut target).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_place_of_the_tools_is_found_in_any_language() {
        let said = "    Windows RE-Status:  Enabled\r\n    Windows RE-Speicherort:   \\\\?\\GLOBALROOT\\device\\harddisk0\\partition5\\Recovery\\WindowsRE\r\n    Index: 0";
        assert_eq!(place(said), Some(PathBuf::from(r"\\?\GLOBALROOT\device\harddisk0\partition5\Recovery\WindowsRE")));
        assert_eq!(place("nothing"), None);
    }

    #[test]
    fn everything_for_a_stick_is_in_windows() {
        assert!(parts(&windows()).iter().all(|(from, _)| from.exists()));
    }

    #[test]
    fn a_drive_of_this_pc_is_never_taken() {
        worker::prepare();
        let own = Directory::open(STORAGE).unwrap().find("SELECT * FROM MSFT_Disk WHERE IsBoot = TRUE").unwrap()[0].number("Number") as u32;
        assert!(prepare(own).is_err() && prepare(99).is_err());
    }
}
