//! Uninstalls apps that came with Windows, for this user only. As long as new accounts get them too, Windows
//! keeps its own copy, and they can be put back without the internet.

use crate::bloat;
use crate::running;
use crate::screens::STORE;
use kit::registry::MACHINE;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::ApplicationModel::Package;
use windows::Foundation::Uri;
use windows::Management::Deployment::*;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, E_FAIL, E_INVALIDARG};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_future::{AsyncStatus, IAsyncOperationWithProgress};

/// How long all apps together are waited for. Windows works on one after the other, sometimes behind its own
/// updates, and goes on by itself.
const PATIENCE: Duration = Duration::from_secs(120);

const NOTEPAD: &str = "Microsoft.WindowsNotepad";
const TERMINAL: &str = "Microsoft.WindowsTerminal";
const PAINT: &str = "Microsoft.Paint";
const CALCULATOR: &str = "Microsoft.WindowsCalculator";
const SNIPPING_TOOL: &str = "Microsoft.ScreenSketch";
const PHOTOS: &str = "Microsoft.Windows.Photos";
const MEDIA_PLAYER: &str = "Microsoft.ZuneMusic";
const CLOCK: &str = "Microsoft.WindowsAlarms";
const CAMERA: &str = "Microsoft.WindowsCamera";
const SCAN: &str = "Microsoft.WindowsScan";
const SOUND_RECORDER: &str = "Microsoft.WindowsSoundRecorder";
const STICKY_NOTES: &str = "Microsoft.MicrosoftStickyNotes";
/// How the terminal is set up, in the folder of its data, and how that is called beside the record.
const TERMINAL_SETTINGS: (&str, &str) = (r"LocalState\settings.json", "Windows Terminal settings.json");

pub struct App {
    pub name: String,
    pub family: String,
}

/// Those that the suite has its own version of. Text that was never saved, albums, lists of songs, alarms and notes are worth more
/// than a tidy list of apps.
pub fn replaced() -> Vec<&'static str> {
    let notepad = (!notepad_has_text()).then_some(NOTEPAD);
    let is_empty = |name: &&str| !bloat::has_files(&data_of(&format!("{name}_8wekyb3d8bbwe")));
    notepad.into_iter().chain([PAINT, CALCULATOR, TERMINAL, SNIPPING_TOOL]).chain([PHOTOS, MEDIA_PLAYER, CLOCK, STICKY_NOTES, SOUND_RECORDER, CAMERA, SCAN].into_iter().filter(is_empty)).collect()
}

/// Those that have not been taken away before. One that is back was wanted.
pub fn newly_replaced(record: &Path) -> Vec<&'static str> {
    let before = std::fs::read_to_string(record).unwrap_or_default();
    replaced().into_iter().filter(|name| !before.lines().any(|family| family.rsplit_once('_').is_some_and(|(there, _)| there == *name))).collect()
}

/// What this user has, without what other apps are built on.
pub fn all() -> Vec<App> {
    let own = PackageManager::new().and_then(|manager| manager.FindPackagesByUserSecurityId(&HSTRING::new()));
    own.map(|own| own.into_iter().filter_map(app).collect()).unwrap_or_default()
}

/// What Windows installs for accounts that are made from now on. Only an administrator learns that.
pub fn for_new_accounts() -> Vec<App> {
    let given = PackageManager::new().and_then(|manager| manager.FindProvisionedPackages());
    given.map(|given| given.into_iter().filter_map(app).collect()).unwrap_or_default()
}

fn app(package: Package) -> Option<App> {
    let id = package.Id().ok()?;
    (!package.IsFramework().ok()?).then_some(App { name: id.Name().ok()?.to_string(), family: id.FamilyName().ok()?.to_string() })
}

fn installed(manager: &PackageManager, name: &str) -> Option<Package> {
    installed_for(manager, name, "")
}

/// Without a user, for the one who runs this.
fn installed_for(manager: &PackageManager, name: &str, user: &str) -> Option<Package> {
    let own = manager.FindPackagesByUserSecurityId(&HSTRING::from(user)).ok()?;
    own.into_iter().find(|package| package.Id().and_then(|id| id.Name()).is_ok_and(|found| found == name))
}

/// The names of those that a user has, with their versions.
pub fn full_names(names: &[&str], user: &str) -> Vec<String> {
    let Ok(manager) = PackageManager::new() else { return Vec::new() };
    let found = names.iter().filter_map(|name| installed_for(&manager, name, user));
    found.filter_map(|package| Some(package.Id().ok()?.FullName().ok()?.to_string())).collect()
}

/// Uninstalls those of the apps that are there, and writes down which. Returns those that are still there,
/// because Windows kept them or somebody has them open.
pub fn remove(names: &[&str], record: &Path) -> Result<Vec<String>> {
    let manager = PackageManager::new()?;
    let mut removed = std::fs::read_to_string(record).unwrap_or_default();
    let mut kept = Vec::new();
    for name in names {
        let Some(package) = installed(&manager, name) else { continue };
        let id = package.Id()?;
        let family = id.FamilyName()?.to_string();
        let folder = package.InstalledPath()?.to_string();
        if running::below(Path::new(&folder)).iter().any(running::Program::has_window) {
            kept.push(name.to_string());
            continue;
        }
        if *name == TERMINAL {
            let _ = std::fs::copy(data_of(&family).join(TERMINAL_SETTINGS.0), record.with_file_name(TERMINAL_SETTINGS.1));
        }
        let is_done = finish(manager.RemovePackageAsync(&id.FullName()?)).unwrap_or(true);
        if is_done && installed(&manager, name).is_some() {
            kept.push(name.to_string());
        } else if !removed.lines().any(|line| line == family) {
            removed += &format!("{family}\n");
            std::fs::write(record, &removed)?;
        }
    }
    Ok(kept)
}

/// Installs again what `remove` has taken away. Returns the apps that are not there by then, because only the
/// Store still has them or because Windows is busy.
pub fn bring_back(record: &Path) -> Result<Vec<String>> {
    let manager = PackageManager::new()?;
    let nothing = || None::<&windows_collections::IIterable<HSTRING>>;
    let begin = |family: &str| {
        match own_folder(family) {
            Some(manifest) => Uri::CreateUri(&manifest).and_then(|manifest| manager.RegisterPackageAsync(&manifest, None::<&windows_collections::IIterable<Uri>>, DeploymentOptions::None)),
            None => manager.RegisterPackageByFamilyNameAndOptionalPackagesAsync(&HSTRING::from(family), nothing(), DeploymentOptions::None, None, nothing()),
        }
    };
    let removed = std::fs::read_to_string(record).unwrap_or_default();
    let works: Vec<_> = removed.lines().map(|family| (family, begin(family))).collect();
    let missing = works.into_iter().filter_map(|(family, work)| (!finish(work).unwrap_or(false)).then(|| family.into())).collect();
    if let Some(terminal) = removed.lines().find(|family| family.starts_with(TERMINAL)) {
        let (settings, home) = (record.with_file_name(TERMINAL_SETTINGS.1), data_of(terminal).join(TERMINAL_SETTINGS.0));
        if settings.exists() && !home.exists() {
            let _ = home.parent().map(std::fs::create_dir_all);
            let _ = std::fs::copy(settings, home);
        }
    }
    let _ = std::fs::remove_file(record);
    Ok(missing)
}

/// Has Windows install an app for accounts that are made from now on, or no longer.
pub fn give_to_new_accounts(family: &str, on: bool) -> Result<()> {
    let (manager, name) = (PackageManager::new()?, HSTRING::from(family));
    if on {
        return finish(manager.ProvisionPackageForAllUsersAsync(&name)).map(|_| ());
    }
    match finish(manager.DeprovisionPackageForAllUsersAsync(&name)) {
        // The Store has fetched a newer version that nobody has yet. Windows looks for that one in its list, which only
        // has the one before.
        Err(problem) if problem.code() == ERROR_FILE_NOT_FOUND.to_hresult() => strike_out(family),
        done => done.map(|_| ()),
    }
}

/// Takes an app off the list for new accounts by the exact name that it has there.
fn strike_out(family: &str) -> Result<()> {
    let Some((name, publisher)) = family.rsplit_once('_') else { return Err(E_INVALIDARG.into()) };
    let listed = kit::registry::subkeys(MACHINE, &format!(r"{STORE}\Applications"));
    for app in listed.iter().filter(|app| app.starts_with(&format!("{name}_")) && app.ends_with(&format!("_{publisher}"))) {
        let tool = bloat::windows_folder().join(r"System32\dism.exe");
        let done = Command::new(tool).args(["/Online", "/NoRestart", "/Remove-ProvisionedAppxPackage"]).arg(format!("/PackageName:{app}")).creation_flags(CREATE_NO_WINDOW.0).status()?;
        if !done.success() {
            return Err(E_FAIL.into());
        }
    }
    Ok(())
}

/// Waits for the end of Windows' work on an app. Returns false if it still goes on when time is up.
fn finish(work: Result<IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>>) -> Result<bool> {
    static UNTIL: OnceLock<Instant> = OnceLock::new();
    let (work, until) = (work?, *UNTIL.get_or_init(|| Instant::now() + PATIENCE));
    while work.Status()? == AsyncStatus::Started {
        if Instant::now() > until {
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    work.GetResults()?.ExtendedErrorCode()?.ok().map(|_| true)
}

fn data_of(family: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Packages").join(family)
}

/// What describes an app that is part of Windows. Those stay on the disk, whether anyone has them or not.
fn own_folder(family: &str) -> Option<HSTRING> {
    let windows = PathBuf::from(std::env::var_os("SystemRoot")?);
    let folder = if family.starts_with(crate::screens::SETTINGS) { windows.join("ImmersiveControlPanel") } else { windows.join("SystemApps").join(family) };
    let manifest = folder.join("AppxManifest.xml");
    manifest.exists().then(|| HSTRING::from(manifest.as_os_str()))
}

/// Whether Windows' Notepad may still hold text that was never saved. It keeps a file for every tab: a short
/// one if the text is on the disk or there is none, and one with the whole text otherwise.
fn notepad_has_text() -> bool {
    let Some(data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return true };
    let tabs = data.join(r"Packages\Microsoft.WindowsNotepad_8wekyb3d8bbwe\LocalState\TabState");
    let Ok(files) = std::fs::read_dir(tabs) else { return false };
    files.flatten().any(|file| {
        // The files ending in .0.bin and .1.bin only say where the cursor is.
        let is_tab = file.path().file_stem().is_some_and(|name| !name.to_string_lossy().contains('.'));
        is_tab && std::fs::read(file.path()).map_or(true, |tab| holds_text(&tab))
    })
}

fn holds_text(tab: &[u8]) -> bool {
    const REST: usize = 72;
    let [b'N', b'P', rest @ ..] = tab else { return true };
    let mut at = 0;
    let mut number = || {
        let (mut value, mut shift) = (0usize, 0);
        while let Some(byte) = rest.get(at).filter(|_| shift < 56) {
            at += 1;
            value |= (*byte as usize & 127) << shift;
            shift += 7;
            if byte & 128 == 0 {
                return Some(value);
            }
        }
        None
    };
    match (number(), number()) {
        (Some(_), Some(0)) => tab.len() > 24,
        (Some(_), Some(_)) => number().is_none_or(|path| tab.len() > path * 2 + REST),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_back_was_wanted() {
        let record = std::env::temp_dir().join(format!("ksetup replaced {}.txt", std::process::id()));
        assert!([PAINT, TERMINAL].iter().all(|name| newly_replaced(&record).contains(name)));
        std::fs::write(&record, "Microsoft.Paint_8wekyb3d8bbwe\nMicrosoft.WindowsCalculator_8wekyb3d8bbwe\n").unwrap();
        let new = newly_replaced(&record);
        std::fs::remove_file(record).unwrap();
        assert!(!new.contains(&PAINT) && !new.contains(&CALCULATOR) && new.contains(&TERMINAL));
    }

    #[test]
    fn unsaved_text_is_noticed() {
        let empty = [b'N', b'P', 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 0, 1, 2, 3, 4];
        assert!(!holds_text(&empty));
        let mut full = empty[..12].to_vec();
        full.extend("some thoughts".encode_utf16().flat_map(u16::to_le_bytes));
        assert!(holds_text(&full));
        let saved = |more: usize| [vec![b'N', b'P', 0, 1, 20], vec![65; 40], vec![9; 50 + more]].concat();
        assert!(!holds_text(&saved(0)) && holds_text(&saved(60)));
        assert!(holds_text(b"") && holds_text(b"something else"), "when in doubt, there is text");
    }

    #[test]
    #[ignore = "looks at the Notepad of this PC"]
    fn own_notepad() {
        println!("holds text: {}", notepad_has_text());
    }

    #[test]
    fn apps_of_windows_are_found_on_the_disk() {
        assert!(own_folder("Microsoft.LockApp_cw5n1h2txyewy").is_some() && own_folder("Microsoft.WindowsStore_8wekyb3d8bbwe").is_none());
        let user = kit::program::own_user().unwrap();
        assert!(full_names(&["Microsoft.LockApp", "No.Such.App"], &user)[0].starts_with("Microsoft.LockApp_"));
    }

    #[test]
    #[ignore = "only looks: whether the terminal is open right now"]
    fn an_open_app_is_noticed() {
        let terminal = installed(&PackageManager::new().unwrap(), TERMINAL).unwrap();
        let folder = terminal.InstalledPath().unwrap().to_string();
        let open: Vec<_> = running::below(Path::new(&folder)).into_iter().map(|program| (program.has_window(), program.path)).collect();
        println!("{folder}: {open:?}");
    }

    #[test]
    #[ignore = "takes a codec from new accounts and gives it back, as an administrator"]
    fn new_accounts_do_without() {
        use crate::change::{make, undo, Change};
        let record = std::env::temp_dir().join("ksetup new accounts.txt");
        let codec = [Change::NewAccounts("Microsoft.WebpImageExtension_8wekyb3d8bbwe".into())];
        let has = || for_new_accounts().iter().any(|app| app.name == "Microsoft.WebpImageExtension");
        let start = std::time::Instant::now();
        let (before, time) = (has(), start.elapsed());
        let refused = make(&codec, &record);
        let (after, note) = (has(), std::fs::read_to_string(&record));
        undo(&record);
        std::fs::write(std::env::temp_dir().join("ksetup new accounts result.txt"), format!("a look takes {time:?}, before {before}, after {after}, refused {refused:?}, note {note:?}, given back {}, own {}", has(), all().iter().any(|app| app.name == "Microsoft.WebpImageExtension"))).unwrap();
    }

    #[test]
    fn apps_are_found_by_name() {
        let manager = PackageManager::new().unwrap();
        assert!(installed(&manager, "Microsoft.WindowsStore").is_some() || installed(&manager, "windows.immersivecontrolpanel").is_some());
        assert!(installed(&manager, "No.Such.App").is_none());
    }
}
