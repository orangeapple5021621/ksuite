//! What Files does with archives: shows files in them, hands them out, unpacks and packs.

use crate::archive::{self, Kind};
use crate::history::{self, Step};
use crate::plan;
use crate::shell::{self, known_folder};
use crate::work::aside;
use kit::popup::Item;
use kit::{Dialog, Win};
use std::cell::{Cell, OnceCell};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK};
use windows::Win32::System::Ole::*;
use windows::Win32::System::SystemServices::{MK_LBUTTON, MK_RBUTTON, MODIFIERKEYS_FLAGS};
use windows::Win32::UI::Shell::{FOLDERID_Downloads, SHDoDragDrop};

/// Entries of right-click menus.
pub const UNPACK: u32 = 80;
pub const LOOK: u32 = 81;
const PACK: u32 = 82;
const PACKS: [(Kind, &str, bool); 4] = [(Kind::Zip, "Zip", false), (Kind::Zip, "Zip with a password", true), (Kind::Seven, "7z, the smallest", false), (Kind::Tar, "Tar, for Linux and Mac", false)];

/// What needs the files beside it.
const LEAN_ON_OTHERS: [&str; 13] = ["exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "js", "hta", "html", "htm", "sln"];

/// A folder in an archive.
#[derive(Clone, PartialEq, Debug)]
pub struct Place {
    pub archive: PathBuf,
    /// The way to it from the top of the archive.
    pub inside: String,
}

impl Place {
    pub fn of(path: &Path) -> Option<Self> {
        archive::split(path).map(|(archive, inside)| Self { archive, inside })
    }
}

/// The entry for a menu on these files that makes an archive of them.
pub fn packs(paths: &[PathBuf]) -> Option<Item> {
    let packs = PACKS.iter().zip(PACK..).map(|((_, name, _), id)| Item::new(id, *name));
    let can_be = !paths.is_empty() && paths.iter().all(|path| path.is_absolute() && path.parent().is_some());
    can_be.then(|| Item::new(0, "Pack").glyph("\u{E7B8}").with(packs.collect()))
}

/// The entries for a menu on archives.
pub fn entries(paths: &[PathBuf]) -> Vec<Item> {
    let mut all = Vec::new();
    if !paths.is_empty() && paths.iter().all(|path| archive::knows(path) && path.is_file()) {
        if let [one] = paths {
            all.extend((!archive::opens(one)).then(|| Item::new(LOOK, "Look inside").glyph("\u{E838}")));
        }
        all.push(Item::new(UNPACK, "Unpack").glyph("\u{E8B7}"));
    }
    all
}

/// Does what an entry says. Returns false if it is none of these.
pub fn picked(id: u32, paths: &[PathBuf]) -> bool {
    let paths = paths.to_vec();
    match id {
        UNPACK => aside(move || paths.iter().for_each(|archive| _ = beside(archive, "", &[]))),
        LOOK => paths.iter().for_each(|archive| shell::show(archive)),
        _ => {
            let Some((kind, _, is_locked)) = id.checked_sub(PACK).and_then(|at| PACKS.get(at as usize)).copied() else { return false };
            aside(move || pack(&paths, kind, is_locked));
        }
    }
    true
}

fn pack(files: &[PathBuf], kind: Kind, is_locked: bool) {
    let mut password = None;
    while is_locked && password.is_none() {
        let answer = Dialog::new("A password for the archive", "Whoever opens it needs this. Without it nobody can get at what is inside, not even you.").field("", false).buttons(&["Pack", "Cancel"]).ask(None);
        if answer.button != 0 {
            return;
        }
        password = Some(answer.text).filter(|text| !text.is_empty());
    }
    if let Some(made) = archive::pack(files, kind, password.as_deref()) {
        history::keep(vec![Step::Made(made)]);
    }
}

/// Unpacks into a new folder beside the archive, and returns that. One that lies among the temporary files goes to
/// the downloads.
pub fn beside(file: &Path, inside: &str, names: &[String]) -> Option<PathBuf> {
    let home = match known_folder(&FOLDERID_Downloads) {
        Some(downloads) if file.starts_with(std::env::temp_dir()) => downloads,
        _ => file.parent()?.to_path_buf(),
    };
    let stem = file.file_stem()?.to_string_lossy();
    let name = stem.strip_suffix(".tar").unwrap_or(&stem);
    // Many archives hold nothing but one folder, which needs no other around it.
    let alone = names.is_empty().then(|| archive::only_folder(file, inside)).flatten().filter(|only| !home.join(only).exists());
    let folder = plan::free(&home.join(alone.as_deref().unwrap_or(name)), "", &[]);
    let into = if alone.is_some() { home.clone() } else { folder.clone() };
    std::fs::create_dir_all(&folder).ok()?;
    if archive::unpack(file, inside, names, &into) {
        history::keep(vec![Step::Made(folder.clone())]);
        return Some(folder);
    }
    let _ = std::fs::remove_dir_all(&folder);
    None
}

/// Opens a file that lies in an archive with its program. What is changed in it does not come back.
pub fn open(win: Win, place: Place, name: String) {
    let window = win.hwnd.0 as isize;
    aside(move || {
        let win = Win { hwnd: windows::Win32::Foundation::HWND(window as *mut _) };
        let Ok(folder) = archive::aside(&place.archive) else { return };
        let ending = Path::new(&name).extension().map(|ending| ending.to_string_lossy().to_lowercase()).unwrap_or_default();
        let is_whole = LEAN_ON_OTHERS.contains(&&*ending);
        let (inside, names, file) = if is_whole { ("", Vec::new(), folder.join(&place.inside).join(&name)) } else { (&*place.inside, vec![name.clone()], folder.join(&name)) };
        if archive::unpack(&place.archive, inside, &names, &folder) {
            shell::open(win, &file);
        }
    });
}

/// Unpacks among the temporary files and then tells the window where: `message` comes with a boxed list of paths.
pub fn take(win: Win, place: Place, names: Vec<String>, message: u32) {
    let window = win.hwnd.0 as isize;
    aside(move || {
        let win = Win { hwnd: windows::Win32::Foundation::HWND(window as *mut _) };
        let Ok(folder) = archive::aside(&place.archive) else { return };
        if archive::unpack(&place.archive, &place.inside, &names, &folder) {
            let paths: Vec<PathBuf> = names.iter().map(|name| folder.join(name)).collect();
            win.post(message, 0, Box::into_raw(Box::new(paths)) as isize);
        }
    });
}

/// Lets the user drag files out of an archive. They are only unpacked once they are let go of.
pub fn drag(win: Win, place: Place, picks: Vec<(String, bool)>) {
    let Ok(folder) = archive::aside(&place.archive) else { return };
    let (names, into) = (picks.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(), folder.clone());
    drag_later(win, &folder, picks, move || archive::unpack(&place.archive, &place.inside, &names, &into));
}

/// Lets the user drag files that are not in this folder yet. `come` brings them there.
pub fn drag_later(win: Win, folder: &Path, picks: Vec<(String, bool)>, come: impl Fn() -> bool + 'static) {
    // Windows only takes files that are there.
    for (name, is_folder) in &picks {
        let path = folder.join(name);
        let _ = if *is_folder { std::fs::create_dir(path) } else { std::fs::write(path, "") };
    }
    let paths: Vec<PathBuf> = picks.iter().map(|(name, _)| folder.join(name)).collect();
    if let Ok(files) = shell::data_of(win, &paths) {
        let source: IDropSource = Source { come: Box::new(come), may_land: Cell::new(false), is_ready: OnceCell::new() }.into();
        let _ = kit::window::modal(|| unsafe { SHDoDragDrop(Some(win.hwnd), &files, &source, DROPEFFECT_COPY | DROPEFFECT_MOVE) });
    }
}

#[implement(IDropSource)]
struct Source {
    come: Box<dyn Fn() -> bool>,
    may_land: Cell<bool>,
    is_ready: OnceCell<bool>,
}

impl IDropSource_Impl for Source_Impl {
    fn QueryContinueDrag(&self, escape: BOOL, keys: MODIFIERKEYS_FLAGS) -> HRESULT {
        if escape.as_bool() {
            return DRAGDROP_S_CANCEL;
        }
        if keys.0 & (MK_LBUTTON | MK_RBUTTON).0 != 0 {
            return S_OK;
        }
        let is_ready = self.may_land.get() && *self.is_ready.get_or_init(&self.come);
        if is_ready { DRAGDROP_S_DROP } else { DRAGDROP_S_CANCEL }
    }

    fn GiveFeedback(&self, effect: DROPEFFECT) -> HRESULT {
        self.may_land.set(effect != DROPEFFECT_NONE);
        DRAGDROP_S_USEDEFAULTCURSORS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archives_become_a_folder_beside_them() {
        // Not among the temporary files, as those are unpacked elsewhere.
        let place = std::env::current_exe().unwrap().with_file_name(format!("kfiles unpack {}", std::process::id()));
        std::fs::create_dir_all(place.join("in/sub")).unwrap();
        std::fs::write(place.join("in/sub/a b.txt"), "hello").unwrap();
        std::fs::write(place.join("in/c.txt"), "you").unwrap();
        let one = archive::pack(&[place.join("in/sub")], Kind::Zip, None).unwrap();
        let two = archive::pack(&[place.join("in/sub"), place.join("in/c.txt")], Kind::Seven, None).unwrap();
        assert_eq!((one.clone(), two.clone()), (place.join("in/sub.zip"), place.join("in/in.7z")));
        std::fs::write(format!("{}:Zone.Identifier", two.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        assert_eq!(beside(&one, "", &[]), Some(place.join("in/sub (2)")), "the folder it holds is there already");
        std::fs::remove_dir_all(place.join("in/sub")).unwrap();
        assert_eq!(beside(&one, "", &[]), Some(place.join("in/sub")), "and needs no other around it");
        assert_eq!(beside(&two, "", &[]), Some(place.join("in/in")));
        assert_eq!(beside(&two, "sub", &["a b.txt".into()]), Some(place.join("in/in (2)")));
        for file in ["sub (2)/sub/a b.txt", "sub/a b.txt", "in/sub/a b.txt", "in (2)/a b.txt"] {
            assert_eq!(std::fs::read_to_string(place.join("in").join(file)).unwrap(), "hello", "{file}");
        }
        assert!(std::fs::read_to_string(format!("{}:Zone.Identifier", place.join("in/in/c.txt").display())).unwrap().contains("ZoneId=3"));
        std::fs::remove_dir_all(place).unwrap();
    }
}
