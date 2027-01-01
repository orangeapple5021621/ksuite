//! What needs an administrator. It runs as a second copy of this program that Windows asks about once.

use crate::change::{self, number, text, Change};
use crate::{bloat, protect, running, screens, sound, tune};
use kit::registry::{subkeys, MACHINE};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_DELAY_UNTIL_REBOOT};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{RegDeleteKeyValueW, HKEY_USERS};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const OPTIONS: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options";
/// The apps that Windows did not let go, for the next try.
const STAYED: &str = "apps stayed.txt";
const GUARD: &str = "K Suite";
const GIVES_WAY: &str = "K Suite gives way";
const HELPS: &str = "K Suite helps out";
/// Where Windows keeps what it starts for a user in place of Explorer.
const WINLOGON: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Defender has found something, or has put it away.
const FOUND: &str = r#"<QueryList><Query Path="Microsoft-Windows-Windows Defender/Operational"><Select>*[System[EventID=1116 or EventID=1117]]</Select></Query></QueryList>"#;
/// What an update of Windows brings back, until `watch` runs.
const GUARDED: [Part; 5] = [Part::Replace, Part::Screens, Part::Links, Part::Tune, Part::Protect];
/// Programs that Windows itself starts. Those must lie where only administrators can change them.
const REPLACING: [&str; 4] = ["ktask.exe", "knote.exe", "kfiles.exe", "ksetup.exe"];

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
    /// What the Soundboard needs to reach the microphone.
    Sound,
    /// Our own guard, beside what Windows has for the same.
    Protect,
    /// Windows' own Settings, Control Panel, consoles and small tools leave.
    Screens,
    /// Addresses of Windows' own Settings open ours. Goes with leaving out Explorer: without it Windows' own cannot
    /// open, and whoever asked for them waits forever.
    Links,
}

impl Part {
    /// Taking `Screens` back may leave `Links`, so that one comes last.
    pub const ALL: [Self; 8] = [Self::Replace, Self::Tune, Self::Apps, Self::SignIn, Self::Sound, Self::Protect, Self::Screens, Self::Links];

    /// Not part of installing. Files in the place of Windows' own are what virus scanners look for, and a guard may
    /// take away what somebody needs, so these only happen where somebody wants them.
    pub fn is_asked_for(self) -> bool {
        matches!(self, Self::Protect | Self::Screens | Self::Links)
    }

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
            Self::Sound => "sound",
            Self::Protect => "protect",
            Self::Screens => "screens",
            Self::Links => "links",
        }
    }

    fn changes(self, user: &str) -> Vec<Change> {
        match self {
            Self::Replace => replaced(user),
            // Has topics, so it sees to that itself.
            Self::Tune => Vec::new(),
            Self::Apps => {
                let stayed = std::fs::read_to_string(folder().join(STAYED)).unwrap_or_default();
                // What has gone once and is back was wanted.
                let is_back = |change: &Change| change::is_noted(change, &self.record()) && !stayed.lines().any(|place| place == change.place());
                bloat::machine(user).into_iter().filter(|change| !is_back(change)).collect()
            }
            Self::SignIn => SIGN_IN.map(|(key, name)| number(true, &format!(r"SOFTWARE\Policies\Microsoft\{key}"), name, 1)).into(),
            Self::Sound => sound::changes(&folder().join(sound::FILE)),
            Self::Protect => protect::changes(),
            Self::Screens => screens::changes(user),
            Self::Links => screens::links(),
        }
    }

    /// The programs and libraries it needs where only administrators can change them.
    fn copies(self) -> &'static [&'static str] {
        match self {
            Self::Replace => &REPLACING,
            Self::Tune => &["ksetup.exe"],
            Self::Sound => &[sound::FILE],
            Self::Protect => &protect::COPIES,
            Self::Screens => &screens::COPIES,
            Self::Links => &screens::LINK_COPIES,
            _ => &[],
        }
    }

    /// Everything is put back from here by an administrator, so it must not lie where anyone can write.
    pub fn record(self) -> PathBuf {
        folder().join(format!("{} before.txt", self.name()))
    }
}

/// Whether a program is also needed where only administrators can change it.
pub fn is_copied(name: &str) -> bool {
    Part::ALL.iter().any(|part| part.copies().contains(&name))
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
    ask_about(parts, on, None, granted)
}

/// The same with the topics of `tune` that are meant.
pub fn ask_about(parts: &[Part], on: bool, topics: Option<&[&str]>, granted: &dyn Fn()) -> bool {
    let (Ok(own), Ok(user)) = (std::env::current_exe(), kit::program::own_user()) else { return false };
    // An installer has nothing beside it, and what it has just installed does.
    let own = Some(own).filter(|own| own.with_file_name(REPLACING[0]).exists()).unwrap_or_else(|| kit::settings::folder().join("ksetup.exe"));
    let own = HSTRING::from(own.as_os_str());
    let names: Vec<_> = parts.iter().map(|part| part.name()).collect();
    let topics = topics.map_or_else(String::new, |topics| topics.join(","));
    let options = HSTRING::from(format!("--machine {} {} {user} {topics}", names.join(","), if on { "on" } else { "off" }));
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

/// Runs in that copy. `how` is on, off, or again for a new version that only takes the place of the one before. What
/// Windows did not take is listed next to the records.
pub fn run(parts: &[Part], how: &str, user: &str, topics: Option<&[&str]>) -> std::io::Result<bool> {
    let refused = folder().join("refused.txt");
    let _ = std::fs::remove_file(&refused);
    let mut left = Vec::new();
    // Versions before 1.9.1 left Explorer out without it.
    let owed = (how == "again" && !parts.contains(&Part::Links) && needs_links(user)).then_some(Part::Links);
    for part in parts.iter().copied().chain(owed) {
        left.extend(turn(part, how, user, topics)?);
        if part == Part::Protect && how == "off" {
            // Whoever only switches it off may want back what it has put away.
            protect::forget(parts.len() == Part::ALL.len());
        }
    }
    if !left.is_empty() {
        std::fs::write(refused, left.concat())?;
    }
    Ok(left.is_empty())
}

/// `Screens` sees to the addresses as well.
pub fn needs_links(user: &str) -> bool {
    let shell = kit::registry::string(HKEY_USERS, &format!(r"{user}\{WINLOGON}"), "Shell");
    !Part::Screens.record().exists() && shell.is_some_and(|shell| shell.to_lowercase().contains("kshell.exe"))
}

fn turn(part: Part, how: &str, user: &str, topics: Option<&[&str]>) -> std::io::Result<Vec<String>> {
    let folder = folder();
    if part == Part::Protect {
        if how == "off" { protect::end() } else { protect::halt() }
    }
    if how == "off" {
        if part == Part::Apps {
            let _ = std::fs::remove_file(folder.join(STAYED));
        }
        if part == Part::Tune && !topics.map_or_else(|| tune::give_back(user, &tune::all()), |topics| tune::give_back(user, topics)) {
            return Ok(Vec::new());
        }
        change::undo(&part.record());
        if !GUARDED.iter().any(|part| part.record().exists()) {
            let _ = guard(None);
        }
        if part == Part::Sound {
            sound::left_for_others().iter().for_each(Change::make);
        }
        let is_needed = |name: &&&str| Part::ALL.iter().any(|other| *other != part && other.record().exists() && other.copies().contains(name));
        part.copies().iter().filter(|name| !is_needed(name)).for_each(|name| clear(&folder.join(name)));
        // Stays as long as another part has its record here.
        if std::fs::remove_dir(&folder).is_err() {
            remove_at_the_next_start(&folder);
        }
        return if part == Part::Screens && needs_links(user) { turn(Part::Links, "on", user, None) } else { Ok(Vec::new()) };
    }
    match part {
        Part::Links if Part::Screens.record().exists() => return Ok(Vec::new()),
        // What was there before is known to the record of the links.
        Part::Screens => change::undo(&Part::Links.record()),
        _ => {}
    }
    std::fs::create_dir_all(&folder)?;
    let from = std::env::current_exe()?;
    let copied = part.copies().iter().try_for_each(|name| put(&from.with_file_name(name), &folder.join(name)));
    if part == Part::Protect && copied.is_err() {
        // Better the version before than nobody.
        let _ = protect::start();
    }
    // Without Explorer, Windows' own would wait forever. An address that leads nowhere at least says so at once.
    if part != Part::Links {
        copied?;
    }
    if part == Part::Apps && kit::program::own_user().is_ok_and(|own| own == user) {
        bloat::remove_one_drive(&kit::settings::folder());
    }
    if part == Part::Screens {
        // What an older version has sent away and this one leaves where it was. Windows is not always called the same.
        let places: HashSet<String> = part.changes(user).iter().map(|change| change.place().to_lowercase()).collect();
        change::undo_where(&part.record(), |place| place.starts_with("gone\t") && !places.contains(&place.to_lowercase()));
    }
    let refused = match part {
        Part::Tune if how == "again" => Vec::new(),
        // It keeps a list of what Windows has refused.
        Part::Tune => tune::turn_off(user, topics).map(|()| Vec::new())?,
        _ => change::make(&part.changes(user), &part.record())?,
    };
    if part == Part::Apps {
        std::fs::write(folder.join(STAYED), refused.iter().map(|change| change.place() + "\n").collect::<String>())?;
    }
    let mut left: Vec<String> = refused.iter().map(|change| format!("{change:?}\n")).collect();
    if part == Part::Replace {
        running::end(&system_apps());
    }
    if part == Part::Protect {
        left.extend(protect::start().err().map(|error| format!("protect: {error}\n")));
    }
    if GUARDED.contains(&part) {
        left.extend(guard(Some(user)).err().map(|error| format!("guard: {error}\n")));
    }
    Ok(left)
}

/// Runs at every sign-in: an update of Windows puts fresh files in place, which nothing is said about yet.
pub fn watch(user: &str) {
    give_way(user);
    for part in GUARDED.into_iter().filter(|part| *part != Part::Tune && part.record().exists()) {
        let _ = change::make(&part.changes(user), &part.record());
    }
    if Part::Replace.record().exists() {
        running::end(&system_apps());
    }
    tune::keep_up(user);
}

/// Nobody should fight with virus protection, and Windows' own programs are better than none: what has lost a file
/// to it is taken back.
pub fn give_way(user: &str) {
    for part in GUARDED.into_iter().filter(|part| *part != Part::Links && part.record().exists()) {
        let is_short = part.copies().iter().any(|name| kit::program::is_taken(&folder().join(name)));
        if is_short || part == Part::Screens && change::has_lost_a_stand(&part.record()) {
            let _ = turn(part, "off", user, None);
        }
    }
    leave_sign_in(user);
    bring_out_the_taskbar(user);
}

/// Without the bar nothing at all would come up when the user signs in.
fn leave_sign_in(user: &str) {
    let key = format!(r"{user}\{WINLOGON}");
    let shell = kit::registry::string(HKEY_USERS, &key, "Shell").unwrap_or_default();
    if started_by(&shell).is_some_and(|bar| bar.ends_with("kshell.exe") && kit::program::is_taken(bar)) {
        let _ = unsafe { RegDeleteKeyValueW(HKEY_USERS, &HSTRING::from(key), w!("Shell")) };
    }
}

/// Windows' own taskbar hid to make room for a bar that is gone. Only the user's own programs can show it again.
fn bring_out_the_taskbar(user: &str) {
    let bar = kit::registry::string(HKEY_USERS, &format!(r"{user}\{RUN}"), "kshell").unwrap_or_default();
    let _ = match started_by(&bar).filter(|bar| bar.ends_with("kshell.exe") && kit::program::is_taken(bar)) {
        Some(bar) => start_for(user, &bar.with_file_name("kfiles.exe"), "--alone beside-explorer"),
        None => unsafe { tasks().and_then(|top| top.DeleteTask(&BSTR::from(HELPS), 0)) },
    };
}

/// Starts a program as if the user had, with no more rights than that. Nothing happens if nobody is signed in.
/// The task has to stay: without it, Windows ends what it has started.
fn start_for(user: &str, program: &Path, order: &str) -> Result<()> {
    let task = format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Shows the taskbar of Windows while the bar of K Suite is missing.</Description></RegistrationInfo>
<Principals><Principal id="own"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType></Principal></Principals>
<Settings><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries></Settings>
<Actions Context="own"><Exec><Command>"{}"</Command><Arguments>{order}</Arguments></Exec></Actions>
</Task>"#,
        program.display().to_string().replace('&', "&amp;")
    );
    let nothing = VARIANT::default();
    unsafe {
        let task = tasks()?.RegisterTask(&BSTR::from(HELPS), &BSTR::from(task), TASK_CREATE_OR_UPDATE.0, &nothing, &nothing, TASK_LOGON_INTERACTIVE_TOKEN, &nothing)?;
        task.Run(&nothing).map(|_| ())
    }
}

unsafe fn tasks() -> Result<ITaskFolder> {
    let tasks: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
    let nothing = VARIANT::default();
    tasks.Connect(&nothing, &nothing, &nothing, &nothing)?;
    tasks.GetFolder(&BSTR::from("\\"))
}

/// The program of a command, if that stands in quotes as the suite writes it.
fn started_by(command: &str) -> Option<&Path> {
    command.strip_prefix('"')?.split_once('"').map(|(program, _)| Path::new(program))
}

/// A program that is running cannot be overwritten, but it can step aside.
/// The file before stays until the new one is whole, and for good if it is no other: dozens of files in Windows'
/// folders can be further names of it.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    let is_known = std::fs::read(to).is_ok_and(|there| std::fs::read(from).is_ok_and(|new| new == there));
    if is_known {
        return Ok(());
    }
    let fresh = to.with_extension("new");
    std::fs::copy(from, &fresh).inspect_err(|_| _ = std::fs::remove_file(&fresh))?;
    clear(to);
    crate::files::rename(&fresh, to)
}

fn clear(file: &Path) {
    let aside = file.with_extension("old");
    let _ = std::fs::remove_file(&aside);
    if std::fs::remove_file(file).is_err() && std::fs::rename(file, &aside).is_ok() {
        remove_at_the_next_start(&aside);
    }
}

/// Folders only go if they are empty by then.
fn remove_at_the_next_start(path: &Path) {
    let _ = unsafe { MoveFileExW(&HSTRING::from(path.as_os_str()), None, MOVEFILE_DELAY_UNTIL_REBOOT) };
}

/// Sets up `watch` and `give_way` for a user, or takes them away.
fn guard(user: Option<&str>) -> Result<()> {
    unsafe {
        let (top, nothing) = (tasks()?, VARIANT::default());
        let Some(user) = user else {
            [GIVES_WAY, HELPS].iter().for_each(|name| _ = top.DeleteTask(&BSTR::from(*name), 0));
            return top.DeleteTask(&BSTR::from(GUARD), 0);
        };
        let set = |name: &str, task: String| top.RegisterTask(&BSTR::from(name), &BSTR::from(task), TASK_CREATE_OR_UPDATE.0, &nothing, &nothing, TASK_LOGON_SERVICE_ACCOUNT, &nothing);
        // Defender tells of a file when it finds it and once more when it has put it away. Not every Windows has it.
        let found = format!("<EventTrigger><Subscription>{}</Subscription><Delay>PT5S</Delay></EventTrigger>", FOUND.replace('<', "&lt;").replace('>', "&gt;"));
        let _ = set(GIVES_WAY, task("Brings back Windows' own programs if virus protection has taken the ones of K Suite in their place.", &found, "--give-way", user));
        let signs_in = format!("<LogonTrigger><UserId>{user}</UserId></LogonTrigger>");
        set(GUARD, task("Keeps K Suite as it was set up after an update of Windows, and brings its programs here up to date.", &signs_in, "--guard", user))?;
        Ok(())
    }
}

/// One after the other, as `Queue` has it: what comes while it is running may be news.
fn task(about: &str, trigger: &str, order: &str, user: &str) -> String {
    let program = folder().join("ksetup.exe");
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>{about}</Description></RegistrationInfo>
<Triggers>{trigger}</Triggers>
<Principals><Principal id="own"><UserId>S-1-5-18</UserId><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>Queue</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><ExecutionTimeLimit>PT5M</ExecutionTimeLimit></Settings>
<Actions Context="own"><Exec><Command>"{}"</Command><Arguments>{order} {user}</Arguments></Exec></Actions>
</Task>"#,
        program.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_that_fails_leaves_the_file_before() {
        let home = std::env::temp_dir().join(format!("ksetup put {}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let (from, to) = (home.join("from.exe"), home.join("to.exe"));
        std::fs::write(&to, "before").unwrap();
        assert!(put(&from, &to).is_err() && std::fs::read(&to).unwrap() == b"before");
        std::fs::write(&from, "after").unwrap();
        let open = std::fs::File::open(&to).unwrap();
        put(&from, &to).unwrap();
        drop(open);
        assert_eq!((std::fs::read(&to).unwrap(), home.join("to.new").exists()), (b"after".to_vec(), false));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_bar_is_found_in_what_starts_at_sign_in() {
        assert_eq!(started_by(r#""C:\a b\kshell.exe" --shell"#), Some(Path::new(r"C:\a b\kshell.exe")));
        assert_eq!((started_by("explorer.exe"), started_by("")), (None, None));
    }

    #[test]
    fn what_has_not_changed_keeps_its_other_names() {
        let home = std::env::temp_dir().join(format!("ksetup same {}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let [from, to, other] = ["from.exe", "to.exe", "other.exe"].map(|name| home.join(name));
        std::fs::write(&from, "one").unwrap();
        put(&from, &to).unwrap();
        std::fs::hard_link(&to, &other).unwrap();
        put(&from, &to).unwrap();
        std::fs::write(&to, "two").unwrap();
        assert_eq!(std::fs::read(&other).unwrap(), b"two", "still one file");
        put(&from, &to).unwrap();
        assert_eq!((std::fs::read(&to).unwrap(), std::fs::read(&other).unwrap()), (b"one".to_vec(), b"two".to_vec()));
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_running_program_steps_aside() {
        let folder = std::env::temp_dir().join(format!("ksetup aside {}", std::process::id()));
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
