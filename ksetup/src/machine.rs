//! What needs an administrator. It runs as a second copy of this program that Windows asks about once.

use crate::change::{self, number, text, Change};
use crate::{ban, bloat, running, tune};
use kit::registry::{subkeys, MACHINE};
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const OPTIONS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
const GUARD: &str = "K Suite";
/// Programs that Windows itself starts. Those must lie where only administrators can change them.
pub const COPIES: [&str; 4] = ["ktask.exe", "knote.exe", "kfiles.exe", "ksetup.exe"];

const SIGN_IN: [(&str, &str); 5] = [
    (r"Windows\System", "DisableAcrylicBackgroundOnLogon"),
    (r"Windows\System", "DontDisplayNetworkSelectionUI"),
    (r"Windows\System", "BlockUserFromShowingAccountDetailsOnSignin"),
    (r"Windows\System", "DisableLockScreenAppNotifications"),
    ("Dsh", "DisableWidgetsOnLockScreen"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    /// Windows' own Start menu, its search, notifications, Task Manager and Notepad make way for ours.
    Replace,
    Tune,
    /// Edge, and the apps that every new account gets without asking.
    Apps,
    /// The lock and sign-in screens without an address, a network button, notifications or widgets.
    SignIn,
}

impl Part {
    pub const ALL: [Self; 4] = [Self::Replace, Self::Tune, Self::Apps, Self::SignIn];

    /// Reads names with commas between them.
    pub fn named(names: &str) -> Option<Vec<Self>> {
        names.split(',').map(|name| Self::ALL.into_iter().find(|part| part.name() == name)).collect()
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Replace => "replace",
            Self::Tune => "tune",
            Self::Apps => "apps",
            Self::SignIn => "signin",
        }
    }

    fn changes(self, user: &str) -> Vec<Change> {
        match self {
            Self::Replace => replaced(user),
            Self::Tune => tune::machine(user),
            // What has gone once and is back was wanted.
            Self::Apps => bloat::machine(user).into_iter().filter(|change| !change::is_noted(change, &self.record())).collect(),
            Self::SignIn => SIGN_IN.map(|(key, name)| number(true, &format!(r"SOFTWARE\Policies\Microsoft\{key}"), name, 1)).into(),
        }
    }

    /// Everything is put back from here by an administrator, so it must not lie where anyone can write.
    pub fn record(self) -> PathBuf {
        folder().join(format!("{} before.txt", self.name()))
    }
}

pub fn folder() -> PathBuf {
    // Windows puts its own value for the variable below into every new program.
    #[cfg(feature = "rehearse")]
    return PathBuf::from(std::env::var_os("KSETUP_MACHINE").expect("a rehearsal has a folder of its own"));
    #[cfg(not(feature = "rehearse"))]
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or(r"C:\Program Files".into())).join("K Suite")
}

/// Packaged system apps, which can only be kept from running.
fn system_apps() -> [PathBuf; 3] {
    let apps = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into())).join("SystemApps");
    let [start, search] = [r"Microsoft.Windows.StartMenuExperienceHost_cw5n1h2txyewy\StartMenuExperienceHost.exe", r"MicrosoftWindows.Client.CBS_cw5n1h2txyewy\SearchHost.exe"].map(|app| apps.join(app));
    [start, search, kit::notices::of_windows()]
}

fn replaced(user: &str) -> Vec<Change> {
    // Windows adds the command line that was meant for its own program.
    let instead = |key: String, program: &str| text(true, &key, "Debugger", &format!("\"{}\" --instead", folder().join(program).display()));
    let notepad = format!(r"{OPTIONS}\notepad.exe");
    // Windows looks into one of the keys below instead if the path of the program fits.
    let below = subkeys(MACHINE, &notepad).into_iter().map(|key| format!(r"{notepad}\{key}"));
    let mut changes = vec![instead(format!(r"{OPTIONS}\Taskmgr.exe"), "ktask.exe"), instead(notepad.clone(), "knote.exe")];
    changes.extend(below.map(|key| instead(key, "knote.exe")));
    changes.extend(system_apps().map(|file| Change::Ban { file, user: user.into() }));
    changes
}

/// Starts the copy that has the rights, and waits for it. `granted` is called once the user has agreed. Returns
/// false if the user declined or it failed.
pub fn ask(parts: &[Part], on: bool, granted: &dyn Fn()) -> bool {
    let (Ok(own), Ok(user)) = (std::env::current_exe(), ban::own_user()) else { return false };
    // An installer has nothing beside it, and what it has just installed does.
    let own = Some(own).filter(|own| own.with_file_name(COPIES[0]).exists()).unwrap_or_else(|| kit::settings::folder().join("ksetup.exe"));
    let own = HSTRING::from(own.as_os_str());
    let names: Vec<_> = parts.iter().map(|part| part.name()).collect();
    let options = HSTRING::from(format!("--machine {} {} {user}", names.join(","), if on { "on" } else { "off" }));
    let mut run = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(own.as_ptr()),
        lpParameters: PCWSTR(options.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut run).is_err() {
            return false;
        }
        granted();
        let (process, mut code) = (Owned::new(run.hProcess), 1);
        WaitForSingleObject(*process, INFINITE);
        GetExitCodeProcess(*process, &mut code).is_ok() && code == 0
    }
}

/// Runs in that copy. What Windows did not take is listed next to the records.
pub fn run(parts: &[Part], on: bool, user: &str) -> std::io::Result<bool> {
    let refused = folder().join("refused.txt");
    let _ = std::fs::remove_file(&refused);
    let mut left = Vec::new();
    for part in parts {
        left.extend(turn(*part, on, user)?);
    }
    if !left.is_empty() {
        std::fs::write(refused, left.concat())?;
    }
    Ok(left.is_empty())
}

fn turn(part: Part, on: bool, user: &str) -> std::io::Result<Vec<String>> {
    let folder = folder();
    if !on {
        change::undo(&part.record());
        if part == Part::Replace {
            let _ = guard(None);
            COPIES.iter().for_each(|name| clear(&folder.join(name)));
        }
        // Stays as long as another part has its record here.
        let _ = std::fs::remove_dir(folder);
        return Ok(Vec::new());
    }
    std::fs::create_dir_all(&folder)?;
    if part == Part::Replace {
        let from = std::env::current_exe()?;
        COPIES.iter().try_for_each(|name| put(&from.with_file_name(name), &folder.join(name)))?;
    }
    if part == Part::Apps && ban::own_user().is_ok_and(|own| own == user) {
        bloat::remove_one_drive(&kit::settings::folder());
    }
    let mut left: Vec<String> = change::make(&part.changes(user), &part.record())?.iter().map(|change| format!("{change:?}\n")).collect();
    if part == Part::Replace {
        running::end(&system_apps());
        left.extend(guard(Some(user)).err().map(|error| format!("guard: {error}\n")));
    }
    Ok(left)
}

/// Runs at every sign-in: an update of Windows puts fresh files in place, which nothing is said about yet.
pub fn watch(user: &str) {
    if Part::Replace.record().exists() && change::make(&replaced(user), &Part::Replace.record()).is_ok() {
        running::end(&system_apps());
    }
}

/// A program that is running cannot be overwritten, but it can step aside.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    clear(to);
    std::fs::copy(from, to).map(|_| ())
}

fn clear(file: &Path) {
    let aside = file.with_extension("old");
    let _ = std::fs::remove_file(&aside);
    if std::fs::remove_file(file).is_err() {
        let _ = std::fs::rename(file, aside);
    }
}

/// Sets up `watch` for a user, or takes it away.
fn guard(user: Option<&str>) -> Result<()> {
    unsafe {
        let tasks: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let nothing = VARIANT::default();
        tasks.Connect(&nothing, &nothing, &nothing, &nothing)?;
        let top = tasks.GetFolder(&BSTR::from("\\"))?;
        let Some(user) = user else { return top.DeleteTask(&BSTR::from(GUARD), 0) };
        let program = folder().join("ksetup.exe");
        let task = format!(
            r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Keeps Windows' own Start menu, search and notifications away after an update of Windows.</Description></RegistrationInfo>
<Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="own"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT1M</ExecutionTimeLimit></Settings>
<Actions Context="own"><Exec><Command>"{}"</Command><Arguments>--guard {user}</Arguments></Exec></Actions>
</Task>"#,
            program.display()
        );
        top.RegisterTask(&BSTR::from(GUARD), &BSTR::from(task), TASK_CREATE_OR_UPDATE.0, &nothing, &nothing, TASK_LOGON_SERVICE_ACCOUNT, &nothing)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_program_steps_aside() {
        let folder = std::env::temp_dir().join(format!("ksetup put {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let to = folder.join("a.exe");
        put(r"C:\Windows\System32\cmd.exe".as_ref(), &to).unwrap();
        let mut running = std::process::Command::new(&to).args(["/c", "set /p x="]).stdin(std::process::Stdio::piped()).spawn().unwrap();
        put(r"C:\Windows\System32\hostname.exe".as_ref(), &to).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().len(), std::fs::metadata(r"C:\Windows\System32\hostname.exe").unwrap().len());
        assert!(running.try_wait().unwrap().is_none() && to.with_extension("old").exists());
        running.kill().unwrap();
        running.wait().unwrap();
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn everything_that_is_replaced_is_named() {
        let changes = replaced("S-1-1-0");
        assert!(changes.len() >= 4 && Part::named("replace") == Some(vec![Part::Replace]) && Part::named("").is_none());
        assert_eq!(Part::named("tune,signin"), Some(vec![Part::Tune, Part::SignIn]));
        assert!(system_apps().iter().all(|file| file.exists()));
    }
}
