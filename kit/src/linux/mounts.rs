//! What is open under which folder.

use rustix::fs::statvfs;
use std::path::{Path, PathBuf};

pub const LIST: &str = "/proc/self/mountinfo";

/// Everything, also what the system needs for itself.
pub fn all() -> Vec<Mount> {
    read(&std::fs::read_to_string(LIST).unwrap_or_default())
}

/// The drives, as a person sees them.
pub fn drives() -> Vec<Mount> {
    worth_showing(all())
}

#[derive(Clone, PartialEq, Debug)]
pub struct Mount {
    pub place: PathBuf,
    /// The file system.
    pub kind: String,
    pub device: String,
}

/// Spaces and the like are written as numbers there.
fn plain(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut all = Vec::new();
    while let Some(byte) = bytes.next() {
        let mut digit = || bytes.next().map_or(0, |digit| digit.wrapping_sub(b'0') as u32);
        all.push(if byte == b'\\' { (digit() * 64 + digit() * 8 + digit()) as u8 } else { byte });
    }
    String::from_utf8_lossy(&all).into_owned()
}

fn read(text: &str) -> Vec<Mount> {
    text.lines().filter_map(|line| {
        let (here, there) = line.split_once(" - ")?;
        let mut from = there.split(' ');
        Some(Mount { place: plain(here.split(' ').nth(4)?).into(), kind: from.next()?.into(), device: plain(from.next()?) })
    }).collect()
}

/// Those that a person thinks of as a drive: one for each device, and nothing of what the system needs for itself.
fn worth_showing(mut all: Vec<Mount>) -> Vec<Mount> {
    const INNER: [&str; 12] = ["/boot", "/efi", "/snap", "/var", "/usr", "/etc", "/nix", "/gnu", "/sysroot", "/tmp", "/proc", "/sys"];
    const FAR: [&str; 9] = ["nfs", "nfs4", "cifs", "smb3", "9p", "fuse.sshfs", "fuse.rclone", "davfs", "fuse.davfs2"];
    let is_plugged = |place: &Path| place.starts_with("/run/media") || place.starts_with("/media");
    all.retain(|mount| {
        let is_inner = INNER.iter().any(|folder| mount.place.starts_with(folder)) || mount.place.starts_with("/run") && !is_plugged(&mount.place);
        mount.place == Path::new("/") || !is_inner && (mount.device.starts_with("/dev/") || FAR.contains(&&*mount.kind)) || is_plugged(&mount.place)
    });
    // The system itself may lie on the same one under several names.
    all.sort_by_key(|mount| mount.place.components().count());
    let mut known = Vec::new();
    all.retain(|mount| mount.place == Path::new("/") || !known.contains(&mount.device) && { known.push(mount.device.clone()); true });
    let system = all.iter().find(|mount| mount.place == Path::new("/")).map(|mount| mount.device.clone());
    all.retain(|mount| mount.place == Path::new("/") || Some(&mount.device) != system.as_ref());
    all
}

impl Mount {
    pub fn name(&self) -> String {
        name_of(&self.place)
    }

    /// What is left of it and what it has in all. Zero for one that does not answer.
    pub fn room(&self) -> (u64, u64) {
        statvfs(&self.place).map(|room| (room.f_bavail * room.f_frsize, room.f_blocks * room.f_frsize)).unwrap_or_default()
    }
}

pub fn name_of(place: &Path) -> String {
    match place.to_str() {
        Some("/") => "System".into(),
        Some("/home") => "Home drive".into(),
        _ => place.file_name().unwrap_or(place.as_os_str()).to_string_lossy().into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_drive_is_shown_once() {
        let text = "22 1 0:20 / / rw,relatime shared:1 - btrfs /dev/nvme0n1p2 rw,subvol=/@\n\
            23 22 0:20 / /home rw shared:2 - btrfs /dev/nvme0n1p2 rw,subvol=/@home\n\
            24 22 0:21 / /proc rw - proc proc rw\n\
            25 22 259:1 / /boot rw - vfat /dev/nvme0n1p1 rw\n\
            26 22 7:3 / /snap/core/1 ro - squashfs /dev/loop3 ro\n\
            27 22 8:1 / /run/media/me/My\\040stick rw - exfat /dev/sda1 rw\n\
            28 22 0:50 / /run/user/1000/gvfs rw - fuse.gvfsd-fuse gvfsd-fuse rw\n\
            29 22 0:51 / /mnt/films rw - cifs //nas/films rw\n";
        let shown: Vec<PathBuf> = worth_showing(read(text)).into_iter().map(|mount| mount.place).collect();
        assert_eq!(shown, ["/", "/mnt/films", "/run/media/me/My stick"].map(PathBuf::from));
    }
}
