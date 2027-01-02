//! How full the drives are, and what can go.

use super::beyond;
use crate::rows::{Group, Row};
use kit::{amount, bin, homes, mounts};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn read() -> Vec<Group> {
    let tools = ["partitionmanager", "gnome-disks", "gparted"];
    let sizes = ["filelight", "baobab", "qdirstat"];
    let more = beyond("\u{E9D2}", "What takes the room", &sizes).into_iter().chain(beyond("\u{EDA2}", "Partitions and formatting", &tools));
    vec![Group::new("Drives", drives()), Group::new("What can go", vec![trash(), leftovers()]), Group::new("More", more.collect())]
}

fn drives() -> Vec<Row> {
    let all = mounts::drives();
    let rooms = kit::in_time(Duration::from_secs(1), all.clone(), |mount| mount.room());
    all.iter().zip(rooms).filter_map(|(mount, room)| {
        let (free, total) = room.filter(|(_, total)| *total > 0)?;
        let full = 1.0 - free as f32 / total as f32;
        let about = [mount.place.to_string_lossy().into_owned(), mount.kind.clone()].join(", ");
        Some(Row::meter("\u{EDA2}", mount.name(), full, format!("{} free of {}", amount(free), amount(total))).note(about))
    }).collect()
}

fn trash() -> Row {
    let count = bin::all().len();
    let title = "Trash";
    match count {
        0 => Row::value("\u{E74D}", title, "Empty"),
        _ => Row::careful("\u{E74D}", title, "Empty it", || bin::all().iter().for_each(|one| _ = one.delete())).note(if count == 1 { "One thing is in it".into() } else { format!("{count} things are in it") }),
    }
}

/// Programs make these files again when they need them.
fn leftovers() -> Row {
    let folder = homes::cache();
    let end = Instant::now() + Duration::from_secs(2);
    let (size, is_all) = weigh(&folder, end);
    Row::link("\u{EC4A}", "Files that programs keep to be faster", folder.to_string_lossy()).note(format!("{}{}. They make them again when they need them", if is_all { "" } else { "More than " }, amount(size)))
}

/// How much is in a folder, and whether there was time to count it all.
fn weigh(folder: &Path, end: Instant) -> (u64, bool) {
    let (mut size, mut left) = (0, vec![folder.to_path_buf()]);
    while let Some(folder) = left.pop() {
        if Instant::now() > end {
            return (size, false);
        }
        for one in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let Ok(about) = one.metadata() else { continue };
            if about.is_dir() { left.push(one.path()) } else { size += about.len() }
        }
    }
    (size, true)
}
