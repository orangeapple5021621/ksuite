//! The drives and their parts, instead of the Disk Management.

use super::{ask, List};
use crate::admin::quietly;
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::wmi::{large, Directory, Thing};
use crate::worker;
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Variant::VARIANT;

pub const STORAGE: &str = r"root\Microsoft\Windows\Storage";
const GIGA: f64 = (1u64 << 30) as f64;
/// Less than this between two parts is only there for alignment.
const WORTH_USING: u64 = 1 << 30;

static LIST: List = List::new();
/// What is being done with a part right now, and what came out of it.
static WORK: Mutex<Vec<(char, String)>> = Mutex::new(Vec::new());

pub fn read() -> Vec<Group> {
    let Ok(groups) = groups() else { return vec![Group::new("", vec![Row::value("\u{EDA2}", "Windows does not say what drives there are", "")])] };
    groups
}

fn groups() -> Result<Vec<Group>> {
    let storage = Directory::open(STORAGE)?;
    let parts = storage.find("SELECT * FROM MSFT_Partition")?;
    let volumes = storage.find("SELECT * FROM MSFT_Volume")?;
    let kinds = storage.find("SELECT DeviceId, MediaType FROM MSFT_PhysicalDisk").unwrap_or_default();
    let mut disks = storage.find("SELECT * FROM MSFT_Disk")?;
    disks.sort_by_key(|disk| disk.number("Number"));
    Ok(disks.iter().map(|disk| {
        let number = disk.number("Number");
        let kind = kinds.iter().find(|kind| kind.text("DeviceId") == number.to_string()).map_or(0, |kind| kind.number("MediaType"));
        let kind = match kind {
            3 => "Hard drive",
            4 => "SSD",
            _ => "Drive",
        };
        let health = ["In good health", "Its health is getting worse, save what is on it", "It is failing, save what is on it"];
        let state = if disk.is("IsOffline") { "Switched off" } else { health.get(disk.number("HealthStatus") as usize).unwrap_or(&"") };
        let mut rows = vec![Row::value("\u{EDA2}", disk.text("FriendlyName"), size(disk.number("Size"))).note(format!("{kind}  \u{B7}  {state}"))];
        if disk.is("IsOffline") {
            rows.push(Row::button("", "Use it", "Switch on", move || ask(&["disk", &number.to_string(), "online"])));
        } else if disk.number("PartitionStyle") == 0 {
            rows.push(Row::careful("", "It is empty and not set up yet", "Set up", move || ask(&["disk", &number.to_string(), "set up"])));
        }
        let mut own: Vec<&Thing> = parts.iter().filter(|part| part.number("DiskNumber") == number).collect();
        own.sort_by_key(|part| part.number("Offset"));
        for part in own {
            rows.extend(match part.letter("DriveLetter") {
                Some(letter) => lettered(letter, part, volumes.iter().find(|volume| volume.letter("DriveLetter") == Some(letter))),
                None => vec![Row::value("\u{E72E}", "Used by Windows", size(part.number("Size"))).note(purpose(part))],
            });
        }
        let free = disk.number("LargestFreeExtent");
        if free > WORTH_USING && disk.number("PartitionStyle") != 0 {
            rows.push(Row::button("\u{E710}", format!("{} that nothing uses", size(free)), "Use it", move || ask(&["disk", &number.to_string(), "use rest"])).note("Becomes a drive with its own letter"));
        }
        Group::new(format!("Drive {}", number + 1), rows)
    }).collect())
}

fn purpose(part: &Thing) -> &'static str {
    match part.text("GptType").to_lowercase().as_str() {
        "{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}" => "The PC starts from here",
        "{e3c9e316-0b5c-4db8-817d-f92df00215ae}" => "Kept free for Windows",
        "{de94bba4-06d1-4d40-a16a-bfd50179d6ac}" => "The repair tools",
        _ => "Has no letter",
    }
}

fn lettered(letter: char, part: &Thing, volume: Option<&Thing>) -> Vec<Row> {
    let whole = part.number("Size");
    let (name, system, free) = volume.map_or(Default::default(), |volume| (volume.text("FileSystemLabel"), volume.text("FileSystem"), volume.number("SizeRemaining")));
    let title = if name.is_empty() { format!("{letter}:") } else { format!("{letter}:  {name}") };
    let is_windows = part.is("IsBoot") || part.is("IsSystem");
    let work = WORK.lock().unwrap().iter().find(|(at, _)| *at == letter).map(|(_, words)| words.clone());
    let note = work.clone().unwrap_or_else(|| format!("{}, {} of {} free", if system.is_empty() { "Not formatted" } else { &system }, size(free), size(whole)));
    LIST.entry(&letter.to_string(), if is_windows { "\u{E977}" } else { "\u{E8B7}" }, title, note, || {
        let at = letter.to_string();
        let act = |what: &'static str| {
            let at = at.clone();
            move || ask(&["part", &at, what, ""])
        };
        let taken = unsafe { GetLogicalDrives() };
        let letters: Vec<char> = ('A'..='Z').filter(|other| *other == letter || taken & 1 << (*other as u32 - 65) == 0).collect();
        let chosen = letters.iter().position(|other| *other == letter).unwrap_or(0);
        let mut rows = vec![Row::field("", "Name", name.clone(), "A name for it", {
            let at = at.clone();
            move |name| ask(&["part", &at, "name", name])
        })];
        if !is_windows {
            let at = at.clone();
            rows.push(Row::pick("", "Letter", letters.iter().map(|letter| format!("{letter}:")).collect(), chosen, move |i| {
                ask(&["part", &at, "letter", &letters[i].to_string()]);
            }).note("Programs on it look for it under the old letter"));
        }
        rows.push(Row::field("", "Size in GB", format!("{:.0}", whole as f64 / GIGA), "A number", {
            let at = at.clone();
            move |to| ask(&["part", &at, "size", to])
        }).note("Nothing on it is lost. It grows only into free space right behind it"));
        if work.as_ref().is_none_or(|words| !words.ends_with('\u{2026}')) {
            rows.push(Row::button("", "Keep it fast", "Optimise", move || start(letter, "Optimising\u{2026}", "optimise", "It is optimised")));
            rows.push(Row::button("", "Look for faults", "Check", move || start(letter, "Looking for faults\u{2026}", "check", "No faults found")).note("It can be used meanwhile"));
        }
        if !is_windows {
            rows.push(Row::careful("", "Erase everything on it", "Format", act("format")));
            rows.push(Row::careful("", "Take it apart", "Delete", act("delete")).note("Everything on it is lost, and its space becomes free"));
        }
        rows
    })
}

/// Does what takes minutes while the page goes on.
fn start(letter: char, meanwhile: &str, what: &'static str, after: &'static str) {
    note(letter, meanwhile);
    std::thread::spawn(move || {
        let done = crate::admin::ask(&["part", &letter.to_string(), what, ""]);
        note(letter, if done { after } else { "That did not work, or it was not allowed" });
        worker::load(Page::Disks);
    });
}

fn note(letter: char, words: &str) {
    let mut work = WORK.lock().unwrap();
    work.retain(|(at, _)| *at != letter);
    work.push((letter, words.into()));
}

pub fn size(bytes: u64) -> String {
    match bytes as f64 / GIGA {
        giga if giga >= 1000.0 => format!("{:.1} TB", giga / 1024.0),
        giga if giga >= 10.0 => format!("{giga:.0} GB"),
        giga if giga >= 1.0 => format!("{giga:.1} GB"),
        giga => format!("{:.0} MB", giga * 1024.0),
    }
}

/// These run with administrator rights.
pub fn set_disk(number: &str, what: &str) -> Result<()> {
    let number: u32 = number.parse().map_err(|_| Error::empty())?;
    let storage = Directory::open(STORAGE)?;
    let find = || storage.find(&format!("SELECT * FROM MSFT_Disk WHERE Number = {number}"))?.into_iter().next().ok_or_else(Error::empty);
    let disk = find()?;
    match what {
        "online" => {
            storage.have(&disk, "Online", &[])?;
            storage.have(&disk, "SetAttributes", &[("IsReadOnly", VARIANT::from(false))]).map(|_| ())
        }
        // Only what holds nothing at all.
        "set up" if disk.number("PartitionStyle") == 0 => {
            storage.have(&disk, "Initialize", &[("PartitionStyle", VARIANT::from(2))])?;
            use_rest(&storage, &find()?)
        }
        "use rest" => use_rest(&storage, &disk),
        _ => Err(Error::empty()),
    }
}

/// Makes a drive out of the free space of a disk.
pub fn use_rest(storage: &Directory, disk: &Thing) -> Result<()> {
    let letters = || -> Result<Vec<char>> { Ok(storage.find("SELECT DriveLetter FROM MSFT_Partition")?.iter().filter_map(|part| part.letter("DriveLetter")).collect()) };
    let before = letters()?;
    storage.have(disk, "CreatePartition", &[("UseMaximumSize", VARIANT::from(true)), ("AssignDriveLetter", VARIANT::from(true))])?;
    let new = letters()?.into_iter().find(|letter| !before.contains(letter)).ok_or_else(Error::empty)?;
    format(storage, new)
}

fn format(storage: &Directory, letter: char) -> Result<()> {
    let volume = find(storage, "MSFT_Volume", letter)?;
    storage.have(&volume, "Format", &[("FileSystem", VARIANT::from("NTFS")), ("Full", VARIANT::from(false)), ("Force", VARIANT::from(true))]).map(|_| ())
}

fn find(storage: &Directory, kind: &str, letter: char) -> Result<Thing> {
    storage.find(&format!("SELECT * FROM {kind}"))?.into_iter().find(|thing| thing.letter("DriveLetter") == Some(letter)).ok_or_else(Error::empty)
}

pub fn set_part(letter: &str, what: &str, to: &str) -> Result<()> {
    let one = |text: &str| text.chars().next().filter(|letter| text.len() == 1 && letter.is_ascii_uppercase()).ok_or_else(Error::empty);
    let letter = one(letter)?;
    let root = HSTRING::from(format!(r"{letter}:\"));
    match what {
        "name" => return unsafe { SetVolumeLabelW(&root, &HSTRING::from(to)) },
        "optimise" => return quietly("defrag.exe", &[&format!("{letter}:"), "/O"]).then_some(()).ok_or_else(Error::empty),
        "check" => return quietly("chkdsk.exe", &[&format!("{letter}:"), "/scan"]).then_some(()).ok_or_else(Error::empty),
        _ => {}
    }
    let storage = Directory::open(STORAGE)?;
    let part = find(&storage, "MSFT_Partition", letter)?;
    if what == "size" {
        let wanted = to.trim().replace(',', ".").parse::<f64>().ok().filter(|giga| *giga >= 1.0).ok_or_else(Error::empty)? * GIGA;
        let limits = storage.have(&part, "GetSupportedSize", &[])?;
        let size = (wanted as u64).clamp(limits.number("SizeMin"), limits.number("SizeMax"));
        return storage.have(&part, "Resize", &[("Size", large(size))]).map(|_| ());
    }
    if part.is("IsBoot") || part.is("IsSystem") {
        return Err(Error::empty());
    }
    match what {
        "letter" => unsafe {
            let new = HSTRING::from(format!(r"{}:\", one(to)?));
            let mut volume = [0u16; 64];
            GetVolumeNameForVolumeMountPointW(&root, &mut volume)?;
            DeleteVolumeMountPointW(&root)?;
            let volume = PCWSTR(volume.as_ptr());
            SetVolumeMountPointW(&new, volume).or_else(|error| SetVolumeMountPointW(&root, volume).and(Err(error)))
        },
        "format" => format(&storage, letter),
        "delete" => storage.have(&part, "DeleteObject", &[]).map(|_| ()),
        _ => Err(Error::empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_own_drive_is_found_and_safe() {
        crate::worker::prepare();
        let storage = Directory::open(STORAGE).unwrap();
        let own = find(&storage, "MSFT_Partition", 'C').unwrap();
        assert!(own.is("IsBoot") && own.number("Size") > 20 << 30);
        assert!(set_part("C", "format", "").is_err() && set_part("C", "delete", "").is_err() && set_part("C", "letter", "X").is_err());
        assert!(set_part("CD", "name", "").is_err() && set_disk("0", "set up").is_err() && set_disk("x", "online").is_err());
        assert!(groups().unwrap().iter().flat_map(|group| &group.rows).any(|row| row.title.starts_with("C:")));
    }

    #[test]
    fn sizes_read_well() {
        assert_eq!([500 << 20, 3 << 29, 250 << 30, 2 << 40].map(size), ["500 MB", "1.5 GB", "250 GB", "2.0 TB"]);
    }
}
