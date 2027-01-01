//! Fetches and installs programs, one after the other, and removes them.

use crate::catalogue::{self, Catalogue, Entry};
use crate::offer::{Installer, Kind, Offer, Reach};
use crate::there::{self, There};
use crate::portable;
use kit::{fetch, installed, trust};
use std::fs::File;
use std::io::{Error, Result, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{w, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED};
use windows::Win32::Storage::FileSystem::FILE_SHARE_READ;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

const WITHOUT_WINDOW: u32 = 0x0800_0000;
/// Programs that need programs that need programs.
const DEEPEST: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting,
    Asking,
    /// How much of it is here, and how much it will be.
    Loading(u64, Option<u64>),
    Installing,
    /// Its own installer asks its questions.
    Shows,
    Removing,
    /// Whether Windows has to start anew before it is whole.
    Done(bool),
    Stopped,
    Failed(String),
}

impl State {
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Done(_) | Self::Stopped | Self::Failed(_))
    }
}

/// Hears how it goes, and says whether to go on.
pub type Tell<'a> = &'a dyn Fn(State) -> bool;

fn stopped() -> Error {
    Error::other("stopped")
}

/// Installs a program or brings a newer version of it. Returns whether Windows wants to be started anew.
pub fn install(all: &Catalogue, one: &Entry, old: Option<&There>, tell: Tell) -> State {
    match with_needs(all, one, old, tell, 0) {
        Ok(wants_restart) => State::Done(wants_restart),
        Err(error) if error.to_string() == "stopped" => State::Stopped,
        Err(error) => State::Failed(error.to_string()),
    }
}

fn with_needs(all: &Catalogue, one: &Entry, old: Option<&There>, tell: Tell, deep: usize) -> Result<bool> {
    if !tell(State::Asking) {
        return Err(stopped());
    }
    let offer = all.describe(one)?;
    let place = there::place(old);
    let installer = offer.best(&place).map_err(Error::other)?;
    if old.is_some() && installer.denies {
        return Err(Error::other("It only renews itself from within"));
    }
    let mut wants_restart = false;
    if !installer.needs.is_empty() && deep < DEEPEST {
        let present = there::all(all);
        for need in installer.needs.iter().filter(|need| !present.iter().any(|one| one.id.as_ref().is_some_and(|id| id.eq_ignore_ascii_case(need)))) {
            let need = all.named(need).ok_or_else(|| Error::other(format!("It needs {need}, which the list does not have")))?;
            wants_restart |= with_needs(all, need, None, tell, deep + 1).map_err(|error| if error.to_string() == "stopped" { error } else { Error::other(format!("It needs {}, but: {error}", need.name)) })?;
        }
    }
    let file = catalogue::folder().join(format!("{} {}.{}", plain(&offer.id), plain(&offer.version), ending(installer)));
    let done = bring(installer, &file, tell).and_then(|_kept| {
        // Another program has put it there, or its maker wants the old one gone before.
        if let Some(old) = old.filter(|old| installer.removes_first || old.kind == Kind::Portable && portable::name(&old.entry.key).is_none()) {
            tell(State::Removing);
            remove(old)?;
        }
        run(&offer, installer, &file, old.is_some(), tell)
    });
    let _ = std::fs::remove_file(&file);
    Ok(done? || wants_restart)
}

fn plain(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || "+.-_".contains(c) { c } else { '_' }).take(80).collect()
}

fn ending(one: &Installer) -> &'static str {
    let address = one.address.to_lowercase();
    match one.kind {
        Kind::Msi => "msi",
        Kind::Msix => ["msixbundle", "appxbundle", "appx"].into_iter().find(|ending| address.contains(&format!(".{ending}"))).unwrap_or("msix"),
        Kind::Zip => "zip",
        _ => "exe",
    }
}

/// Fetches the installer and makes sure that it is the one the catalogue means. Nobody can change or swap the file
/// for as long as the answer is kept.
fn bring(one: &Installer, to: &Path, tell: Tell) -> Result<File> {
    let mut file = File::create(to)?;
    let mut there = 0;
    fetch::stream(&one.address, &mut |part, size| {
        if !tell(State::Loading(there, size)) {
            return Err(stopped());
        }
        file.write_all(part)?;
        there += part.len() as u64;
        Ok(true)
    })?;
    drop(file);
    let kept = File::options().read(true).share_mode(FILE_SHARE_READ.0).open(to)?;
    if trust::sum_of(to).is_none_or(|own| own != one.sum) {
        return Err(Error::other("Its website has another file than the one that was checked for the list, so it was not opened. This often goes away within a day."));
    }
    Ok(kept)
}

fn run(offer: &Offer, one: &Installer, file: &Path, is_newer: bool, tell: Tell) -> Result<bool> {
    tell(State::Installing);
    if one.kind != Kind::Zip {
        return run_file(offer, one, one.kind, file, is_newer, tell);
    }
    if one.inside == Kind::Portable {
        return portable::put(offer, one, file, true).map(|()| false);
    }
    let folder = file.with_extension("unpacked");
    let _ = std::fs::remove_dir_all(&folder);
    let done = portable::unpack(file, &folder).and_then(|()| {
        let inside = one.files.first().map(|(path, _)| path).filter(|path| portable::stays(path)).map(|path| folder.join(path)).filter(|path| path.is_file());
        run_file(offer, one, one.inside, &inside.ok_or(Error::other("The archive does not hold what the list promises"))?, is_newer, tell)
    });
    let _ = std::fs::remove_dir_all(&folder);
    done
}

fn run_file(offer: &Offer, one: &Installer, kind: Kind, file: &Path, is_newer: bool, tell: Tell) -> Result<bool> {
    match kind {
        Kind::Msix => {
            let program = kit::sibling("kapp.exe").ok_or(Error::other("App Installer of the suite is missing"))?;
            let done = Command::new(program).arg("--quietly").arg(file).creation_flags(WITHOUT_WINDOW).output()?;
            let reason = String::from_utf8_lossy(&done.stdout).trim().to_string();
            return if done.status.success() { Ok(false) } else { Err(Error::other(if reason.is_empty() { "Windows could not install it".into() } else { reason })) };
        }
        Kind::Portable => return portable::put(offer, one, file, false).map(|()| false),
        _ => {}
    }
    let folder = file.parent().unwrap_or(file).to_string_lossy();
    let mut words = vec![one.quiet.clone(), one.more.clone(), if is_newer { one.renews.clone() } else { String::new() }];
    words.retain(|part| !part.is_empty());
    let words = words.join(" ").replace("<LOGPATH>", &format!(r"{folder}\last.log")).replace("<INSTALLPATH>", "");
    let answer = if kind == Kind::Msi {
        // Without a word on whom it is for, only its own small window can ask for the rights it needs.
        let words = if one.reach == Reach::Unsaid && !one.needs_admin { words.replace("/quiet", "/passive").replace("/qn", "/qb") } else { words };
        start("msiexec.exe", &format!("/i \"{}\" {words}", file.display()), one.reach == Reach::Everyone || one.needs_admin)?
    } else {
        if one.quiet.is_empty() {
            tell(State::Shows);
        }
        start(&file.to_string_lossy(), &words, one.needs_admin && !one.hates_admin)?
    };
    verdict(one, kind, answer)
}

/// Runs a program and waits for its answer.
fn start(program: &str, words: &str, as_admin: bool) -> Result<u32> {
    let (program, words) = (HSTRING::from(program), HSTRING::from(words));
    let mut how = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: if as_admin { w!("runas") } else { PCWSTR::null() },
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut how).map_err(|error| if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) { Error::other("You said no when Windows asked") } else { Error::other(error.message()) })?;
        if how.hProcess.is_invalid() {
            return Ok(0);
        }
        WaitForSingleObject(how.hProcess, INFINITE);
        let mut answer = 0;
        let read = GetExitCodeProcess(how.hProcess, &mut answer);
        let _ = CloseHandle(how.hProcess);
        read?;
        Ok(answer)
    }
}

/// What the answer of an installer means. Some say what they mean in the catalogue, and Windows' own has a list.
fn verdict(one: &Installer, kind: Kind, answer: u32) -> Result<bool> {
    if answer == 0 || one.good.iter().any(|good| *good as u32 == answer) {
        return Ok(false);
    }
    let named = one.answers.iter().find(|(number, _)| *number as u32 == answer).map(|(_, name)| name.as_str());
    let usual = match (kind, answer) {
        (Kind::Inno, 2 | 5) => "cancelledByUser",
        (Kind::Inno, 8) => "rebootRequiredForInstall",
        (Kind::Msi | Kind::Burn | Kind::Exe, 3010) => "rebootRequiredToFinish",
        (Kind::Msi | Kind::Burn | Kind::Exe, 1641) => "rebootInitiated",
        (Kind::Msi | Kind::Burn, 1602) => "cancelledByUser",
        (Kind::Msi | Kind::Burn, 1618) => "installInProgress",
        (Kind::Msi | Kind::Burn, 1638) => "alreadyInstalled",
        (Kind::Msi | Kind::Burn, 112) => "diskFull",
        (Kind::Msi | Kind::Burn, 1625 | 1643 | 1644) => "blockedByPolicy",
        (Kind::Msi | Kind::Burn, 1623 | 1633) => "systemNotSupported",
        _ => "",
    };
    let words = match named.unwrap_or(usual) {
        "rebootRequiredToFinish" | "rebootInitiated" => return Ok(true),
        "rebootRequiredForInstall" => "Start Windows anew first, then try again".into(),
        "cancelledByUser" => "It was cancelled".into(),
        "packageInUse" | "packageInUseByApplication" | "fileInUse" => "It is open. Close it and try again.".into(),
        "installInProgress" => "Something else is being installed. Try again when that is done.".into(),
        "alreadyInstalled" => "It is there already".into(),
        "downgrade" => "A newer version is there already".into(),
        "missingDependency" => "Something it needs is missing".into(),
        "diskFull" => "There is not enough space left".into(),
        "insufficientMemory" => "There is not enough memory".into(),
        "noNetwork" => "Its installer needs the internet and did not reach it".into(),
        "blockedByPolicy" => "A rule of this PC forbids it".into(),
        "systemNotSupported" => "It does not run on this PC".into(),
        _ if answer > 0xFFFF => format!("Its installer gave up (0x{answer:08X})"),
        _ => format!("Its installer gave up ({answer})"),
    };
    Err(Error::other(words))
}

/// Removes a program, without questions where its maker made that possible.
pub fn remove(old: &There) -> Result<()> {
    if !old.package.is_empty() {
        let removed = windows::Management::Deployment::PackageManager::new().and_then(|manager| manager.RemovePackageAsync(&HSTRING::from(&old.package))?.join());
        return removed.map(|_| ()).map_err(|error| Error::other(error.message()));
    }
    let entry = &old.entry;
    if portable::name(&entry.key).is_some() {
        return portable::remove(&entry.key);
    }
    let answer = if entry.is_msi && entry.key.starts_with('{') {
        start("msiexec.exe", &format!("/x {} /quiet /norestart", entry.key), entry.is_for_all)?
    } else {
        let command = if entry.remove_quietly.is_empty() { &entry.remove } else { &entry.remove_quietly };
        let (program, words) = installed::split(command);
        start(&program, &words, false)?
    };
    match answer {
        0 | 3010 | 1641 | 1605 => Ok(()),
        1602 => Err(Error::other("It was cancelled")),
        answer => Err(Error::other(format!("Its remover gave up ({answer})"))),
    }
}

/// The shortcuts in Start, to see which one an installer has added.
pub fn links() -> Vec<PathBuf> {
    let all = PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs");
    let is_link = |path: &Path| path.extension().is_some_and(|ending| ending == "lnk");
    [kit::link::start_menu(), all].iter().flat_map(|folder| kit::folder::all_in(folder, is_link)).map(|(_, path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_understood() {
        let one = Installer { good: vec![5], answers: vec![(-7, "fileInUse".into()), (9, "custom".into())], ..Installer::default() };
        let said = |kind, answer: u32| verdict(&one, kind, answer).map_err(|error| error.to_string());
        assert_eq!((said(Kind::Exe, 0), said(Kind::Exe, 5), said(Kind::Msi, 3010)), (Ok(false), Ok(false), Ok(true)));
        assert!(said(Kind::Exe, -7i32 as u32).unwrap_err().contains("open"));
        assert!(said(Kind::Inno, 2).unwrap_err().contains("cancelled") && said(Kind::Nullsoft, 2).unwrap_err().contains("(2)"));
        assert!(said(Kind::Exe, 9).unwrap_err().contains("(9)") && said(Kind::Exe, 0x80070005).unwrap_err().contains("0x80070005"));
    }

    #[test]
    fn files_keep_harmless_names() {
        assert_eq!((plain("Notepad++.Notepad++"), plain(r"..\a b:c")), ("Notepad++.Notepad++".into(), ".._a_b_c".into()));
        let one = |kind, address: &str| ending(&Installer { kind, address: address.into(), ..Installer::default() });
        assert_eq!((one(Kind::Msix, "https://a/B.MsixBundle?x"), one(Kind::Msix, "https://a/b"), one(Kind::Inno, "https://a/b")), ("msixbundle", "msix", "exe"));
    }
}
