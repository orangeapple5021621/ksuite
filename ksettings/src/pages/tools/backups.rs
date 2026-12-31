//! Copies of one's own files on another drive, made by Windows' "File History".

use super::{ask, complain, services};
use crate::picker;
use crate::rows::{Group, Row};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileHistory::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};

const SEARCH: &str = "WSearch";
const HOUR: u64 = 3600;
const DAY: u64 = 24 * HOUR;
const OFTEN: [(&str, u64); 8] = [
    ("Every 10 minutes", HOUR / 6), ("Every 20 minutes", HOUR / 3), ("Every half hour", HOUR / 2), ("Every hour", HOUR), ("Every 3 hours", 3 * HOUR),
    ("Every 6 hours", 6 * HOUR), ("Twice a day", 12 * HOUR), ("Once a day", DAY),
];
/// How long old versions stay: Windows' number for the kind, and the days.
const KEPT: [(&str, i32, u64); 6] = [
    ("For ever", 0, 0), ("Until the space is needed", 1, 0), ("A month", 2, 30), ("Three months", 2, 90), ("A year", 2, 365), ("Two years", 2, 730),
];

pub fn read() -> Vec<Group> {
    let mut groups = Vec::new();
    let place = |label| Row::button("\u{EDA2}", "Where the copies go", label, choose);
    if services::is_off(SEARCH) {
        groups.push(Group::new("", vec![Row::button("\u{E721}", "Windows copies nothing without its search index", "Switch on", || ask(&["service", SEARCH, "on"]))
            .note("It looks there for what is new. The index is switched off on this PC")]));
        return groups;
    }
    let known = manager().and_then(|manager| Ok((unsafe { manager.GetBackupStatus()? }, manager)));
    let Ok((status, manager)) = known else {
        groups.push(Group::new("", vec![
            Row::value("\u{E777}", "There are no copies of your files", "").note("Documents, pictures, music, videos and the desktop can be copied to another drive again and again, so that older versions stay"),
            place("Choose"),
        ]));
        return groups;
    };
    if status == FH_STATUS_DISABLED_BY_GP {
        return vec![Group::new("", vec![Row::value("\u{E72E}", "Whoever looks after this PC has forbidden it", "")])];
    }
    let is_on = status == FH_STATUS_ENABLED;
    let target = target(&manager);
    let mut rows = vec![
        Row::switch("\u{E777}", "Copy your files again and again", is_on, |on| change(|manager| unsafe {
            manager.SetBackupStatus(if on { FH_STATUS_ENABLED } else { FH_STATUS_DISABLED })
        })).note("Documents, pictures, music, videos and the desktop"),
        place("Another").note(target.as_ref().map_or("Not there right now".into(), |(name, url)| if name.is_empty() { url.clone() } else { format!("{name}  \u{B7}  {url}") })),
    ];
    if is_on {
        rows.push(Row::button("\u{E72C}", "Copy what is new", "Copy now", || if tell_service(true).is_err() {
            complain("The copying could not be started");
        }));
    }
    groups.push(Group::new("", rows));
    if let Some(folder) = target.and_then(|(_, url)| copies(&url)).filter(|folder| folder.is_dir()) {
        let shown = folder.to_string_lossy().into_owned();
        groups.push(Group::new("Getting something back", vec![
            Row::button("\u{E7A7}", "Bring a file back", "Choose", move || if let Some(file) = picker::file_in(&folder.to_string_lossy()) {
                match bring_back(Path::new(&file), &folder) {
                    Ok(place) => crate::open(&place.parent().unwrap_or(&place).to_string_lossy(), ""),
                    Err(_) => complain("That is no copy, or its folder cannot be written to"),
                }
            }).note("It goes to where it was. If there still is one, both stay"),
            Row::link("\u{E8B7}", "Open the copies", shown).note("Every version has its date in its name"),
        ]));
    }
    groups.push(Group::new("How", vec![often(&manager), kept(&manager)]));
    groups
}

fn often(manager: &IFhConfigMgr) -> Row {
    let now = unsafe { manager.GetLocalPolicy(FH_FREQUENCY) }.unwrap_or(HOUR);
    let chosen = OFTEN.iter().position(|(_, seconds)| *seconds >= now).unwrap_or(OFTEN.len() - 1);
    Row::pick("\u{E823}", "How often", OFTEN.iter().map(|(name, _)| name.to_string()).collect(), chosen, |i| change(|manager| unsafe {
        manager.SetLocalPolicy(FH_FREQUENCY, OFTEN[i].1)
    }))
}

fn kept(manager: &IFhConfigMgr) -> Row {
    let read = |what| unsafe { manager.GetLocalPolicy(what) }.unwrap_or(0);
    let (kind, days) = (read(FH_RETENTION_TYPE) as i32, read(FH_RETENTION_AGE));
    let fits = |(_, own, least): &(&str, i32, u64)| *own == kind && (kind != FH_RETENTION_AGE_BASED.0 || *least >= days);
    let chosen = KEPT.iter().position(fits).unwrap_or(0);
    Row::pick("\u{E81C}", "How long old versions stay", KEPT.iter().map(|(name, ..)| name.to_string()).collect(), chosen, |i| change(|manager| unsafe {
        let (_, kind, days) = KEPT[i];
        manager.SetLocalPolicy(FH_RETENTION_TYPE, kind as u64)?;
        if days > 0 { manager.SetLocalPolicy(FH_RETENTION_AGE, days) } else { Ok(()) }
    }))
}

fn manager() -> Result<IFhConfigMgr> {
    unsafe {
        let manager: IFhConfigMgr = CoCreateInstance(&FhConfigMgr, None, CLSCTX_INPROC_SERVER)?;
        manager.LoadConfiguration()?;
        Ok(manager)
    }
}

fn target(manager: &IFhConfigMgr) -> Option<(String, String)> {
    unsafe {
        let target = manager.GetDefaultTarget().ok()?;
        let read = |what| target.GetStringProperty(what).map(|text| text.to_string()).unwrap_or_default();
        Some((read(FH_TARGET_NAME), read(FH_TARGET_URL)))
    }
}

/// Where all copies are, if that drive is there.
pub fn all_copies() -> Option<PathBuf> {
    manager().ok().and_then(|manager| target(&manager)).and_then(|(_, url)| copies(&url)).filter(|folder| folder.is_dir())
}

/// Windows keeps them apart by person and PC, and writes down which folder it took for this one.
fn copies(url: &str) -> Option<PathBuf> {
    let file = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\FileHistory\Configuration\Config1.xml");
    let own = own_folder(&std::fs::read_to_string(file).ok()?)?;
    Some(Path::new(url).join("FileHistory").join(own).join("Data"))
}

fn own_folder(settings: &str) -> Option<PathBuf> {
    let (_, rest) = settings.split_once("<TargetConfigPath1>")?;
    let path = rest.split_once("</")?.0.replace("&apos;", "'").replace("&amp;", "&");
    Path::new(&path).parent()?.parent().map(Path::to_path_buf)
}

/// `…\Data\C\Users\me\a (2026_12_30 09_28_45 UTC).txt` goes back to `C:\Users\me\a.txt`.
fn bring_back(copy: &Path, copies: &Path) -> std::io::Result<PathBuf> {
    let (first, second) = places(copy, copies).ok_or(std::io::ErrorKind::InvalidInput)?;
    let to = if first.exists() { second } else { first };
    std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
    let mut new = std::fs::OpenOptions::new().write(true).create_new(true).open(&to)?;
    std::io::copy(&mut std::fs::File::open(copy)?, &mut new)?;
    Ok(to)
}

/// Where a copy was, and where it goes if there still is one.
fn places(copy: &Path, copies: &Path) -> Option<(PathBuf, PathBuf)> {
    let inside = copy.strip_prefix(copies).ok()?.to_str()?;
    let (drive, path) = inside.split_once('\\').filter(|(drive, _)| drive.len() == 1)?;
    let place = PathBuf::from(format!("{drive}:\\{path}"));
    let name = place.file_name()?.to_str()?;
    let (stem, rest) = name.rsplit_once(" (")?;
    let (when, ending) = rest.split_once(" UTC)")?;
    (when.len() == 19).then(|| (place.with_file_name(format!("{stem}{ending}")), place.with_file_name(format!("{stem} ({when}){ending}"))))
}

fn change(how: impl FnOnce(&IFhConfigMgr) -> Result<()>) {
    let done = manager().and_then(|manager| unsafe {
        how(&manager)?;
        manager.SaveConfiguration()
    });
    if done.is_err() {
        return complain("Windows did not take that");
    }
    let _ = tell_service(false);
}

fn choose() {
    let Some(folder) = picker::folder() else { return };
    if let Err(why) = begin(&folder) {
        complain(why);
    }
}

fn begin(folder: &str) -> std::result::Result<(), &'static str> {
    if services::is_off("fhsvc") {
        ask(&["service", "fhsvc", "manual"]);
    }
    let settled = |_: Error| "Windows did not take that place";
    unsafe {
        let manager: IFhConfigMgr = CoCreateInstance(&FhConfigMgr, None, CLSCTX_INPROC_SERVER).map_err(settled)?;
        if manager.LoadConfiguration().is_err() {
            manager.CreateDefaultConfiguration(true).map_err(settled)?;
        }
        let place = BSTR::from(folder);
        match manager.ValidateTarget(&place).map_err(settled)? {
            FH_ACCESS_DENIED => return Err("Nothing can be written there"),
            FH_READ_ONLY_PERMISSION => return Err("Nothing can be written to that drive"),
            FH_INVALID_DRIVE_TYPE => return Err("The copies have to go to another drive than Windows"),
            FH_TARGET_PART_OF_LIBRARY => return Err("That folder is one of those that are copied"),
            _ => {}
        }
        manager.ProvisionAndSetNewTarget(&place, &BSTR::from(name_of(folder))).map_err(settled)?;
        manager.SetBackupStatus(FH_STATUS_ENABLED).map_err(settled)?;
        manager.SaveConfiguration().map_err(settled)?;
    }
    tell_service(false).and_then(|_| tell_service(true)).map_err(|_| "The copying could not be started")
}

/// Windows insists on a name, which a whole drive does not have.
fn name_of(folder: &str) -> String {
    Path::new(folder).file_name().map_or_else(|| format!("Drive {}", folder.chars().next().unwrap_or_default()), |name| name.to_string_lossy().into_owned())
}

/// Has the service look at the settings again, or copy right now. Not every Windows has the library for it.
fn tell_service(copies: bool) -> Result<()> {
    type Open = unsafe extern "system" fn(BOOL, *mut HANDLE) -> HRESULT;
    type Tell = unsafe extern "system" fn(HANDLE) -> HRESULT;
    type Copy = unsafe extern "system" fn(HANDLE, BOOL) -> HRESULT;
    unsafe {
        let library = LoadLibraryExW(w!("fhsvcctl.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let find = |name| GetProcAddress(library, name).ok_or_else(Error::from_thread);
        let open: Open = std::mem::transmute(find(s!("FhServiceOpenPipe"))?);
        let close: Tell = std::mem::transmute(find(s!("FhServiceClosePipe"))?);
        let mut pipe = HANDLE::default();
        open(true.into(), &mut pipe).ok()?;
        let told = if copies {
            let copy: Copy = std::mem::transmute(find(s!("FhServiceStartBackup"))?);
            copy(pipe, true.into())
        } else {
            let look: Tell = std::mem::transmute(find(s!("FhServiceReloadConfiguration"))?);
            look(pipe)
        };
        let _ = close(pipe);
        told.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_knows_where_it_was() {
        let copies = Path::new(r"W:\FileHistory\me\PC (3)\Data");
        let found = places(&copies.join(r"C\Users\me\Report (new) (2026_12_30 09_28_45 UTC).txt"), copies).unwrap();
        assert_eq!(found.0, Path::new(r"C:\Users\me\Report (new).txt"));
        assert_eq!(found.1, Path::new(r"C:\Users\me\Report (new) (2026_12_30 09_28_45).txt"));
        for wrong in [r"C\Users\me\plain.txt", r"C\Users\me\a (yesterday UTC).txt", "Config1.xml"] {
            assert!(places(&copies.join(wrong), copies).is_none(), "{wrong}");
        }
        assert!(places(Path::new(r"C:\else (2026_12_30 09_28_45 UTC).txt"), copies).is_none());
    }

    #[test]
    fn windows_says_which_folder_it_took() {
        let settings = r"<Target><TargetConfigPath1>me\Tom &amp; PC (3)\Configuration\Config1.xml</TargetConfigPath1></Target>";
        assert_eq!(own_folder(settings), Some(PathBuf::from(r"me\Tom & PC (3)")));
        assert_eq!(own_folder("<Target/>"), None);
    }

    #[test]
    fn every_place_has_a_name() {
        assert_eq!(name_of("W:\\"), "Drive W");
        assert_eq!(name_of(r"W:\My copies"), "My copies");
        assert_eq!(name_of(r"\\nas\copies\pc"), "pc");
    }
}
