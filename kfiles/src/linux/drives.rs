//! The drives of this PC, what is plugged into it, and folders of other PCs.

use crate::deeds::say;
use crate::work::aside;
use kit::bus::{Bus, Value};
use kit::mounts::{self, name_of};
use kit::{Dialog, Win};
use rustix::event::{poll, PollFd, PollFlags};
use rustix::fs::statvfs;
use std::ffi::OsString;
use std::fs::File;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::WM_DEVICECHANGE;

/// The service that opens and closes drives for everybody who sits at this PC.
const KEEPER: &str = "org.freedesktop.UDisks2";

pub struct Drive {
    pub path: PathBuf,
    pub name: String,
    pub free: u64,
    /// Zero for one that does not answer.
    pub total: u64,
    /// It is there, but has to be opened first.
    pub is_asleep: bool,
}

/// Something that can be opened, as the keeper of the drives knows it.
#[derive(Clone, PartialEq)]
struct Sleeper {
    object: String,
    device: PathBuf,
    name: String,
    is_locked: bool,
}

/// What was asleep when somebody looked last. Asking takes too long for a window that is about to open.
static ASLEEP: Mutex<Vec<Sleeper>> = Mutex::new(Vec::new());

fn sleepers() -> Vec<Sleeper> {
    ASLEEP.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Phones, cameras and folders of other PCs that the desktop has opened: "smb-share:server=nas,share=films".
fn of_desktop() -> Vec<(PathBuf, String)> {
    let folder = PathBuf::from(format!("/run/user/{}/gvfs", rustix::process::getuid().as_raw()));
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| (entry.path(), name_in_gvfs(&entry.file_name().to_string_lossy()))).collect()
}

fn name_in_gvfs(whole: &str) -> String {
    let Some((_, about)) = whole.split_once(':') else { return whole.into() };
    let of = |name: &str| about.split(',').find_map(|part| part.strip_prefix(name)?.strip_prefix('=')).map(|value| value.replace(['_', '+'], " ").replace("%20", " "));
    match (of("share"), of("server").or(of("host"))) {
        (Some(share), Some(server)) => format!("{share} on {server}"),
        (_, Some(host)) => host,
        _ => whole.into(),
    }
}

pub fn drives() -> Vec<Drive> {
    const PATIENCE: Duration = Duration::from_secs(1);
    let open = mounts::drives();
    let named = open.into_iter().map(|mount| (mount.name(), mount.place)).chain(of_desktop().into_iter().map(|(path, name)| (name, path))).collect::<Vec<_>>();
    let room = |path: PathBuf| statvfs(path).map(|room| (room.f_bavail * room.f_frsize, room.f_blocks * room.f_frsize)).unwrap_or_default();
    let rooms = kit::in_time(PATIENCE, named.iter().map(|(_, path)| path.clone()).collect::<Vec<_>>(), room);
    let awake = named.iter().zip(rooms).map(|((name, path), room)| {
        let (free, total) = room.unwrap_or_default();
        Drive { path: path.clone(), name: name.clone(), free, total, is_asleep: false }
    });
    awake.chain(sleepers().into_iter().map(|one| Drive { path: one.device, name: one.name, free: 0, total: 0, is_asleep: true })).collect()
}

/// Whether this is a drive that has to be opened before anybody can look into it.
pub fn is_asleep(path: &Path) -> bool {
    path.starts_with("/dev") && sleepers().iter().any(|one| one.device == path)
}

/// Every object of the keeper with what it says about itself.
fn objects(bus: &mut Bus) -> Vec<(String, Value)> {
    let answer = bus.ask(KEEPER, "/org/freedesktop/UDisks2", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &[]).unwrap_or_default();
    answer.first().map(|all| all.pairs().map(|(path, about)| (path.text(), about.clone())).collect()).unwrap_or_default()
}

fn part<'a>(about: &'a Value, name: &str) -> Option<&'a Value> {
    about.get(&format!("{KEEPER}.{name}"))
}

fn path_in(value: Option<&Value>) -> PathBuf {
    let bytes = value.and_then(Value::as_bytes).unwrap_or_default();
    OsString::from_vec(bytes.into_iter().take_while(|byte| *byte != 0).collect()).into()
}

fn sleeper((object, about): &(String, Value), all: &[(String, Value)]) -> Option<Sleeper> {
    /// What starts the PC, what Windows repairs itself with, and what only it can read.
    const INNER: [&str; 3] = ["c12a7328-f81f-11d2-ba4b-00a0c93ec93b", "de94bba4-06d1-4d40-a16a-bfd50179d6ac", "e3c9e316-0b5c-4db8-817d-f92df00215ae"];
    let block = part(about, "Block")?;
    let text = |name: &str| block.get(name).map(Value::text).unwrap_or_default();
    let is_inner = part(about, "Partition").and_then(|part| part.get("Type")).is_some_and(|kind| INNER.contains(&&*kind.text().to_lowercase()));
    if is_inner || block.get("HintIgnore").is_some_and(Value::is_on) {
        return None;
    }
    let is_locked = match (part(about, "Filesystem"), part(about, "Encrypted")) {
        (Some(files), _) if files.get("MountPoints").is_none_or(|places| places.items().is_empty()) => false,
        // Once it is unlocked, what is in it is a drive of its own.
        (None, Some(_)) if !all.iter().any(|(_, other)| part(other, "Block").and_then(|block| block.get("CryptoBackingDevice")).is_some_and(|behind| behind.text() == *object)) => true,
        _ => return None,
    };
    let size = kit::amount(block.get("Size").and_then(Value::as_int).unwrap_or(0) as u64);
    let label = text("IdLabel");
    let name = if label.is_empty() { format!("{size} drive") } else { label };
    Some(Sleeper { object: object.clone(), device: path_in(block.get("PreferredDevice")), name, is_locked })
}

/// Looks for drives that are not open. Returns whether there are others than before.
fn look(bus: &mut Bus) -> bool {
    let all = objects(bus);
    let mut now: Vec<Sleeper> = all.iter().filter_map(|one| sleeper(one, &all)).collect();
    now.sort_by(|one, other| one.device.cmp(&other.device));
    let before = std::mem::replace(&mut *ASLEEP.lock().unwrap_or_else(PoisonError::into_inner), now.clone());
    before != now
}

/// Tells the window whenever something is plugged in, opened or taken out.
pub fn follow(win: Win) {
    const PAUSE: Duration = Duration::from_millis(300);
    let window = win.hwnd.0 as isize;
    std::thread::spawn(move || {
        let tell = || Win { hwnd: HWND(window as *mut _) }.post(WM_DEVICECHANGE, 0, 0);
        let mut bus = Bus::system().ok();
        if let Some(keeper) = &mut bus {
            let _ = keeper.watch(&format!("type='signal',sender='{KEEPER}'"));
            if look(keeper) {
                tell();
            }
        }
        let Ok(list) = File::open(mounts::LIST) else { return };
        loop {
            // The list of mounts says that it is another by being ready for what is urgent.
            let mut lines = vec![PollFd::new(&list, PollFlags::PRI)];
            lines.extend(bus.iter().map(|bus| PollFd::from_borrowed_fd(bus.fd(), PollFlags::IN)));
            if poll(&mut lines, None).is_err() {
                return;
            }
            let is_mounted = !lines[0].revents().is_empty();
            std::thread::sleep(PAUSE);
            let mut is_new = is_mounted;
            if let Some(keeper) = &mut bus {
                // All that came meanwhile is answered with one look.
                while keeper.next(Duration::ZERO).is_ok_and(|news| news.is_some()) {}
                is_new |= look(keeper);
                if keeper.next(Duration::ZERO).is_err() {
                    bus = None;
                }
            }
            if is_new {
                tell();
            }
        }
    });
}

/// Opens a drive, which may ask for a password, and returns its folder.
pub fn wake(path: &Path) -> Option<PathBuf> {
    let one = sleepers().into_iter().find(|one| one.device == path)?;
    let title = format!("{} cannot be opened", one.name);
    let mut bus = Bus::system().ok()?;
    let object = if one.is_locked { unlock(&mut bus, &one)? } else { one.object };
    match ask(&mut bus, &object, "Filesystem", "Mount", &[]) {
        Ok(answer) => Some(answer.first()?.text().into()),
        Err(why) => {
            say(&title, &why);
            None
        }
    }
}

/// The system may ask for a password first, and that takes as long as it takes.
fn ask(bus: &mut Bus, object: &str, part: &str, what: &str, with: &[Value]) -> Result<Vec<Value>, String> {
    const PATIENCE: Duration = Duration::from_secs(180);
    let with: Vec<Value> = with.iter().cloned().chain([Value::options([])]).collect();
    bus.ask_for(PATIENCE, KEEPER, object, &format!("{KEEPER}.{part}"), what, &with).map_err(|error| error.to_string())
}

fn unlock(bus: &mut Bus, one: &Sleeper) -> Option<String> {
    let mut text = "Its password is needed to look inside.";
    loop {
        let answer = Dialog::new(format!("{} is locked", one.name), text).field("", true).buttons(&["Unlock", "Cancel"]).ask(None);
        if answer.button != 0 {
            return None;
        }
        match ask(bus, &one.object, "Encrypted", "Unlock", &[(&*answer.text).into()]) {
            Ok(object) => return object.first().map(Value::text),
            Err(_) => text = "That was not the right password.",
        }
    }
}

/// The object of a drive that is open here, and of the device that it is on.
fn behind(bus: &mut Bus, folder: &Path) -> Option<(String, Option<String>)> {
    let all = objects(bus);
    let (object, about) = all.iter().find(|(_, about)| {
        let places = part(about, "Filesystem").and_then(|files| files.get("MountPoints"));
        places.is_some_and(|places| places.items().iter().any(|place| path_in(Some(place)) == folder))
    })?;
    let locked = part(about, "Block")?.get("CryptoBackingDevice").map(Value::text).filter(|path| path.len() > 1);
    let about = locked.and_then(|path| all.iter().find(|(own, _)| *own == path)).map_or(about, |(_, about)| about);
    Some((object.clone(), part(about, "Block")?.get("Drive").map(Value::text).filter(|path| path.len() > 1)))
}

/// Whether this is a stick, a card or the like that somebody will pull out.
pub fn goes(path: &Path) -> bool {
    let is_open = mounts::all().iter().any(|mount| mount.place == path);
    is_open && (path.starts_with("/run/media") || path.starts_with("/media"))
}

/// Writes everything that is still on its way, and lets go of a drive.
pub fn eject(path: &Path) {
    let path = path.to_path_buf();
    aside(move || {
        let Ok(mut bus) = Bus::system() else { return };
        let Some((object, drive)) = behind(&mut bus, &path) else { return };
        if let Err(why) = ask(&mut bus, &object, "Filesystem", "Unmount", &[]) {
            let is_busy = why.contains("busy");
            return say(&format!("{} is still in use", name_of(&path)), if is_busy { "A program has a file on it open. Close that first, and then try again." } else { &why });
        }
        let Some(drive) = drive else { return };
        let can = |bus: &mut Bus, what: &str| bus.get(KEEPER, &drive, &format!("{KEEPER}.Drive"), what).is_ok_and(|can| can.is_on());
        let _ = if can(&mut bus, "Ejectable") {
            ask(&mut bus, &drive, "Drive", "Eject", &[])
        } else if can(&mut bus, "CanPowerOff") {
            ask(&mut bus, &drive, "Drive", "PowerOff", &[])
        } else {
            Ok(Vec::new())
        };
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_desktop_opens_has_a_name() {
        assert_eq!(name_in_gvfs("smb-share:server=nas,share=films"), "films on nas");
        assert_eq!(name_in_gvfs("mtp:host=Google_Pixel_8_3A1"), "Google Pixel 8 3A1");
        assert_eq!(name_in_gvfs("odd"), "odd");
    }
}
