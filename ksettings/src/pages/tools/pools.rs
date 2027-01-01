//! Several drives that work as one, or keep everything twice, instead of "Storage Spaces".

use super::disks::{size, STORAGE};
use super::{ask, List};
use crate::rows::{Group, Row};
use crate::wmi::{several, Directory, Thing};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::Variant::VARIANT;

/// What to do with the drives: how it is called, what Windows calls it, how many it takes, and what it means.
const KINDS: [(&str, &str, usize, &str); 3] = [
    ("Keep everything twice", "Mirror", 2, "Half of the space is for the copies. One drive can fail and nothing is lost"),
    ("Spread it with a safety part", "Parity", 3, "One drive can fail and nothing is lost. Writing is slow, so rather for films and archives"),
    ("Just join them", "Simple", 1, "All of the space and the most speed. If one drive fails, everything is lost"),
];
const GPT: i32 = 2;
const RESERVED: &str = "{e3c9e316-0b5c-4db8-817d-f92df00215ae}";
/// Everything at once instead of a promise that the drives may not be able to keep.
const FIXED: i32 = 2;
const GROWS: u64 = 1;
/// Gets nothing new, and its part goes to the others.
const RETIRED: i32 = 4;
const NAME: &str = "Pool";

static LIST: List = List::new();
/// The free drives that are chosen, and the kind.
static DRAFT: Mutex<(Vec<String>, usize)> = Mutex::new((Vec::new(), 0));

pub fn read() -> Vec<Group> {
    let Ok(groups) = groups() else { return vec![Group::new("", vec![Row::value("\u{EDA2}", "Windows does not say what drives there are", "")])] };
    groups
}

fn groups() -> Result<Vec<Group>> {
    let storage = Directory::open(STORAGE)?;
    let free = free(&storage)?;
    let mut groups = Vec::new();
    for pool in pools(&storage)? {
        groups.push(Group::new(pool.text("FriendlyName"), about(&storage, &pool, !free.is_empty())?));
    }
    groups.push(Group::new("A new one", draft(&free)));
    Ok(groups)
}

fn pools(storage: &Directory) -> Result<Vec<Thing>> {
    storage.find("SELECT * FROM MSFT_StoragePool WHERE IsPrimordial = FALSE")
}

/// Drives that belong to nothing and have nothing on them. Windows would also take full ones, and empty them for it.
fn free(storage: &Directory) -> Result<Vec<Thing>> {
    let used = used(storage)?;
    let drives = storage.find("SELECT * FROM MSFT_PhysicalDisk WHERE CanPool = TRUE")?;
    Ok(drives.into_iter().filter(|drive| drive.text("DeviceId").parse().is_ok_and(|number| !used.contains(&number))).collect())
}

/// The numbers of the disks with something on them. The empty part that Windows keeps for itself on every disk is nothing.
fn used(storage: &Directory) -> Result<Vec<u64>> {
    let parts = storage.find("SELECT DiskNumber, GptType FROM MSFT_Partition")?;
    Ok(parts.iter().filter(|part| !part.text("GptType").eq_ignore_ascii_case(RESERVED)).map(|part| part.number("DiskNumber")).collect())
}

/// The number that Windows gives a drive. Its own one is the same for every drive of some makers.
fn mark(drive: &Thing) -> String {
    last_in_braces(&drive.text("ObjectId")).to_string()
}

fn last_in_braces(text: &str) -> &str {
    text.rsplit_once('{').and_then(|(_, rest)| rest.split_once('}')).map_or("", |(inside, _)| inside)
}

fn joined(storage: &Directory, thing: &Thing, by: &str) -> Vec<Thing> {
    storage.find(&format!("ASSOCIATORS OF {{{}}} WHERE AssocClass = {by}", thing.text("__RELPATH"))).unwrap_or_default()
}

fn about(storage: &Directory, pool: &Thing, has_free: bool) -> Result<Vec<Row>> {
    let (full, used) = (pool.number("Size"), pool.number("AllocatedSize"));
    let spaces = joined(storage, pool, "MSFT_StoragePoolToVirtualDisk");
    // A drive that grows with what is on it can find the pool full. Any other took its share at the start.
    let mut rows = vec![if spaces.iter().any(|space| space.number("ProvisioningType") == GROWS) {
        Row::meter("\u{EDA2}", health(pool), used as f32 / full.max(1) as f32, format!("{} of {}", size(used), size(full)))
    } else {
        Row::value("\u{EDA2}", health(pool), size(full))
    }];
    let drives = joined(storage, pool, "MSFT_StoragePoolToPhysicalDisk");
    let waits = drives.iter().any(|drive| drive.number("HealthStatus") != 0 && drive.number("Usage") != RETIRED as u64);
    for space in spaces {
        let kind = KINDS.iter().find(|kind| kind.1 == space.text("ResiliencySettingName")).map_or("", |kind| kind.0);
        let title = letter(storage, &space).map_or("A drive without a letter".into(), |letter| format!("Drive {letter}"));
        rows.push(Row::value("", title, size(space.number("Size"))).note(format!("{kind}  \u{B7}  {}", health(&space))));
        if let Some(part) = copying(storage, &space.text("FriendlyName")) {
            rows.push(if waits {
                Row::value("", "Copies are missing", "").note("Windows makes them again when the drive is back or another one has taken its place. Everything can be used meanwhile")
            } else {
                Row::meter("", "The missing copies are being made", part, format!("{:.0} %", part * 100.0)).note("Windows does it when the PC has time for it. Everything can be used meanwhile")
            });
        } else if space.number("HealthStatus") != 0 {
            let id = space.text("UniqueId");
            rows.push(Row::button("", "Make the missing copies again", "Repair", move || ask(&["pool", "repair", &id, ""])).note("First replace the drive that failed, and add the new one"));
        }
    }
    let id = pool.text("UniqueId");
    rows.extend(LIST.entry(&id, "", "The drives in it", "", || {
        drives.iter().map(|drive| {
            let title = format!("{}, {}", drive.text("FriendlyName"), size(drive.number("Size")));
            if drive.number("HealthStatus") == 0 {
                return Row::value("", title, "").note(health(drive));
            }
            let (label, note) = if drive.number("Usage") == RETIRED as u64 {
                ("Take it out", "Nothing is read from it any more. It can go when the copies are made again")
            } else {
                ("Give it up", "Has failed or is missing. Add a new one before, so that its copies have a place to go")
            };
            let (id, drive) = (id.clone(), mark(drive));
            Row::careful("", title, label, move || ask(&["pool", "out", &id, &drive])).note(note)
        }).collect()
    }));
    if has_free {
        let id = id.clone();
        rows.push(Row::careful("", "Add the drives that are free", "Add", move || ask(&["pool", "add", &id, ""])).note("They become part of it for good"));
    }
    rows.push(Row::careful("", "Take it apart", "Delete", move || ask(&["pool", "delete", &id, ""])).note("Everything on it is lost, and its drives are free again"));
    Ok(rows)
}

/// How much of the copies that got lost with a drive is there again.
fn copying(storage: &Directory, space: &str) -> Option<f32> {
    const DONE: u64 = 7;
    let jobs = storage.find("SELECT * FROM MSFT_StorageJob").ok()?;
    let job = jobs.iter().find(|job| job.text("Name") == format!("{space}-Repair") && job.number("JobState") < DONE)?;
    Some(job.number("PercentComplete") as f32 / 100.0)
}

fn health(thing: &Thing) -> &'static str {
    match thing.number("HealthStatus") {
        0 => "In good health",
        1 => "Works, but something is wrong with a drive",
        2 => "Has failed",
        _ => "Windows does not say how it is",
    }
}

fn letter(storage: &Directory, space: &Thing) -> Option<char> {
    let number = joined(storage, space, "MSFT_VirtualDiskToDisk").first()?.number("Number");
    storage.find(&format!("SELECT DriveLetter FROM MSFT_Partition WHERE DiskNumber = {number}")).ok()?.iter().find_map(|part| part.letter("DriveLetter"))
}

fn draft(free: &[Thing]) -> Vec<Row> {
    if free.is_empty() {
        return vec![Row::value("\u{EDA2}", "No drive is free for it", "").note("Several drives can work as one large drive, or keep everything twice. They have to be empty: delete what is on them under Disks")];
    }
    let mut draft = DRAFT.lock().unwrap();
    draft.0.retain(|id| free.iter().any(|drive| mark(drive) == *id));
    let (chosen, kind) = draft.clone();
    let mut rows: Vec<Row> = free.iter().map(|drive| {
        let id = mark(drive);
        Row::switch("\u{EDA2}", format!("{}, {}", drive.text("FriendlyName"), size(drive.number("Size"))), chosen.contains(&id), move |on| {
            let mut draft = DRAFT.lock().unwrap();
            draft.0.retain(|known| *known != id);
            if on {
                draft.0.push(id.clone());
            }
        })
    }).collect();
    let (name, _, least, meaning) = KINDS[kind];
    rows.push(Row::pick("\u{E72E}", "What they do", KINDS.iter().map(|kind| kind.0.to_string()).collect(), kind, |kind| DRAFT.lock().unwrap().1 = kind).note(meaning));
    if chosen.len() >= least {
        rows.push(Row::careful("\u{E710}", "Make one drive of them", "Begin", move || {
            ask(&["pool", "make", KINDS[kind].1, &chosen.join("|")]);
            DRAFT.lock().unwrap().0.clear();
        }).note("It gets a letter and is ready to use"));
    } else {
        let drives = if least == 1 { "one drive".to_string() } else { format!("{least} drives") };
        rows.push(Row::value("\u{E710}", format!("\u{201C}{name}\u{201D} takes {drives} or more"), ""));
    }
    rows
}

/// This runs with administrator rights.
pub fn set(what: &str, which: &str, drives: &str) -> Result<()> {
    let storage = Directory::open(STORAGE)?;
    let pool = || pools(&storage)?.into_iter().find(|pool| pool.text("UniqueId") == which).ok_or_else(Error::empty);
    match what {
        "make" => make(&storage, which, &drives.split('|').collect::<Vec<_>>()),
        "add" => {
            let free = free(&storage)?;
            storage.have(&pool()?, "AddPhysicalDisk", &[("PhysicalDisks", several(&free.iter().collect::<Vec<_>>())?)]).map(drop)
        }
        "repair" => {
            let spaces = storage.find("SELECT * FROM MSFT_VirtualDisk")?;
            mend(&storage, spaces.iter().find(|space| space.text("UniqueId") == which).ok_or_else(Error::empty)?)
        }
        "out" => {
            let pool = pool()?;
            let parts = joined(&storage, &pool, "MSFT_StoragePoolToPhysicalDisk");
            let drive = parts.iter().find(|drive| mark(drive) == drives && drive.number("HealthStatus") != 0).ok_or_else(Error::empty)?;
            if drive.number("Usage") != RETIRED as u64 {
                storage.have(drive, "SetUsage", &[("Usage", VARIANT::from(RETIRED))])?;
                return joined(&storage, &pool, "MSFT_StoragePoolToVirtualDisk").iter().try_for_each(|space| mend(&storage, space));
            }
            storage.have(&pool, "RemovePhysicalDisk", &[("PhysicalDisks", several(&[drive])?)]).map(drop)
        }
        "delete" => take_apart(&storage, &pool()?),
        _ => Err(Error::empty()),
    }
}

/// Windows goes on with it by itself, for hours if it has to.
fn mend(storage: &Directory, space: &Thing) -> Result<()> {
    storage.have(space, "Repair", &[("RunAsJob", VARIANT::from(true))]).map(drop)
}

fn take_apart(storage: &Directory, pool: &Thing) -> Result<()> {
    for space in joined(storage, pool, "MSFT_StoragePoolToVirtualDisk") {
        storage.have(&space, "DeleteObject", &[])?;
    }
    storage.have(pool, "DeleteObject", &[]).map(drop)
}

fn make(storage: &Directory, kind: &str, ids: &[&str]) -> Result<()> {
    let least = KINDS.iter().find(|known| known.1 == kind).ok_or_else(Error::empty)?.2;
    let drives: Vec<Thing> = free(storage)?.into_iter().filter(|drive| ids.contains(&mark(drive).as_str())).collect();
    if drives.len() != ids.len() || drives.len() < least {
        return Err(Error::empty());
    }
    let taken: Vec<String> = pools(storage)?.iter().map(|pool| pool.text("FriendlyName")).collect();
    let name = (1..).map(|number| format!("{NAME} {number}")).find(|name| !taken.contains(name)).unwrap_or_default();
    let called = |name: &str| VARIANT::from(name);
    let systems = storage.find("SELECT * FROM MSFT_StorageSubSystem")?;
    storage.have(systems.first().ok_or_else(Error::empty)?, "CreateStoragePool", &[("FriendlyName", called(&name)), ("PhysicalDisks", several(&drives.iter().collect::<Vec<_>>())?)])?;
    let pool = pools(storage)?.into_iter().find(|pool| pool.text("FriendlyName") == name).ok_or_else(Error::empty)?;
    // Half a pool would only be in the way.
    fill(storage, &pool, &name, kind).inspect_err(|_| _ = take_apart(storage, &pool))
}

fn fill(storage: &Directory, pool: &Thing, name: &str, kind: &str) -> Result<()> {
    storage.have(pool, "CreateVirtualDisk", &[
        ("FriendlyName", VARIANT::from(name)),
        ("ResiliencySettingName", VARIANT::from(kind)),
        ("ProvisioningType", VARIANT::from(FIXED)),
        ("UseMaximumSize", VARIANT::from(true)),
    ])?;
    let space = joined(storage, pool, "MSFT_StoragePoolToVirtualDisk").into_iter().next().ok_or_else(Error::empty)?;
    let disk = joined(storage, &space, "MSFT_VirtualDiskToDisk").into_iter().next().ok_or_else(Error::empty)?;
    storage.have(&disk, "Initialize", &[("PartitionStyle", VARIANT::from(GPT))])?;
    super::disks::use_rest(storage, &disk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_made_of_drives_that_are_not_free() {
        crate::worker::prepare();
        let storage = Directory::open(STORAGE).unwrap();
        assert!(make(&storage, "Mirror", &["no such drive", "nor this"]).is_err());
        assert!(make(&storage, "Something", &[]).is_err());
        assert!(set("format", "", "").is_err());
    }

    #[test]
    fn every_drive_has_a_mark_of_its_own() {
        assert_eq!(last_in_braces(r#"{1}\\PC\root/Providers_v2\SPACES_PhysicalDisk.ObjectId="{8f3b}:PD:{caf1-9a}""#), "caf1-9a");
        assert_eq!(last_in_braces("PD"), "");
        crate::worker::prepare();
        let storage = Directory::open(STORAGE).unwrap();
        let marks: Vec<String> = storage.find("SELECT * FROM MSFT_PhysicalDisk").unwrap().iter().map(mark).collect();
        let different: std::collections::HashSet<&String> = marks.iter().filter(|mark| !mark.is_empty()).collect();
        assert_eq!(different.len(), marks.len());
    }

    #[test]
    fn a_drive_in_use_is_never_offered() {
        crate::worker::prepare();
        let storage = Directory::open(STORAGE).unwrap();
        let free: Vec<String> = free(&storage).unwrap().iter().map(|drive| drive.text("DeviceId")).collect();
        for part in storage.find("SELECT DiskNumber, DriveLetter FROM MSFT_Partition").unwrap() {
            assert!(part.letter("DriveLetter").is_none() || !free.contains(&part.number("DiskNumber").to_string()));
        }
    }
}
