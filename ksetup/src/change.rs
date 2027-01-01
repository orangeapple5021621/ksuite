//! Changes to Windows that can be taken back: what was there before is written down first.

use crate::depart::{self, Stand};
use crate::edge::{COPILOT, EDGE};
use crate::{ban, packages};
use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Wdk::System::Registry::NtDeleteKey;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, VARIANT_BOOL};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Services::*;
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Value { machine: bool, key: String, name: String, to: Vec<u8>, kind: u32 },
    /// A number of one user that only an administrator may set. The key begins with the number of that user.
    Rule { key: String, name: String, to: u32 },
    /// A value of the machine that goes, and its key too if nothing else is in there.
    Absent { key: String, name: String },
    /// A key of the machine that says something just by being there.
    Key(String),
    /// A service and how it starts.
    Service { name: String, start: u32 },
    /// A scheduled task that is switched off.
    Task(String),
    /// A program that one user may not run.
    Ban { file: PathBuf, user: String },
    /// Edge and Copilot, which go.
    Edge,
    Copilot,
    /// An app, by its family, that new accounts no longer get.
    NewAccounts(String),
    /// A file or folder of Windows that leaves, and what stands there instead.
    Gone { file: PathBuf, stand: Stand },
}

pub fn number(machine: bool, key: &str, name: &str, to: u32) -> Change {
    Change::Value { machine, key: key.into(), name: name.into(), to: to.to_le_bytes().into(), kind: REG_DWORD.0 }
}

pub fn text(machine: bool, key: &str, name: &str, to: &str) -> Change {
    let to = to.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    Change::Value { machine, key: key.into(), name: name.into(), to, kind: REG_SZ.0 }
}

pub fn absent(key: &str, name: &str) -> Change {
    Change::Absent { key: key.into(), name: name.into() }
}

/// Several lines in one value.
pub fn lines(machine: bool, key: &str, name: &str, to: &[&str]) -> Change {
    let to = to.iter().flat_map(|line| line.encode_utf16().chain([0])).chain([0]).flat_map(u16::to_le_bytes).collect();
    Change::Value { machine, key: key.into(), name: name.into(), to, kind: REG_MULTI_SZ.0 }
}

/// What was there, as text for the record: nothing, or a kind and its content.
type Before = Option<String>;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    /// This Windows does not have it.
    Missing,
    Done,
    Open,
}

impl Change {
    /// Names the thing that is changed, whatever it is changed to.
    pub fn place(&self) -> String {
        match self {
            Self::Value { machine, key, name, .. } => format!("value\t{}\t{key}\t{name}", if *machine { "machine" } else { "user" }),
            Self::Rule { key, name, .. } => format!("rule\t{key}\t{name}"),
            Self::Absent { key, name } => format!("absent\t{key}\t{name}"),
            Self::Key(key) => format!("key\t{key}"),
            Self::Service { name, .. } => format!("service\t{name}"),
            Self::Task(path) => format!("task\t{path}"),
            Self::Ban { file, user } => format!("ban\t{}\t{user}", file.display()),
            Self::Edge => "edge".into(),
            Self::Copilot => "copilot".into(),
            Self::NewAccounts(family) => format!("new accounts\t{family}"),
            Self::Gone { file, stand } => format!("gone\t{}\t{}", *stand as usize, file.display()),
        }
    }

    /// Whether it takes an administrator.
    pub fn is_of_machine(&self) -> bool {
        !matches!(self, Self::Value { machine: false, .. })
    }

    pub fn state(&self) -> State {
        match self.now() {
            _ if self.is_missing() => State::Missing,
            now if now == self.wanted() => State::Done,
            _ => State::Open,
        }
    }

    /// The kind of thing, its name, and where it is.
    pub fn described(&self) -> (&'static str, String, String) {
        let split = |path: &str| path.rsplit_once('\\').map_or_else(|| (path.to_string(), String::new()), |(folder, name)| (name.into(), folder.into()));
        let (kind, (name, about)) = match self {
            Self::Value { key, name, .. } | Self::Rule { key, name, .. } | Self::Absent { key, name } => ("value", (name.clone(), key.clone())),
            Self::Key(key) => ("part", split(key)),
            Self::Service { name, .. } => ("service", (name.clone(), String::new())),
            Self::Task(path) => ("task", split(path)),
            Self::Ban { file, .. } | Self::Gone { file, .. } => ("program", split(&file.to_string_lossy())),
            Self::Edge => ("app", ("Edge".into(), String::new())),
            Self::Copilot => ("app", ("Copilot".into(), String::new())),
            Self::NewAccounts(family) => ("app", (family.clone(), String::new())),
        };
        (kind, name, about)
    }

    fn wanted(&self) -> Before {
        Some(match self {
            Self::Value { to, kind, .. } => format!("{kind} {}", hex(to)),
            Self::Rule { to, .. } => format!("{} {}", REG_DWORD.0, hex(&to.to_le_bytes())),
            Self::Key(_) => "there".into(),
            Self::Service { start, .. } => start.to_string(),
            Self::Task(_) => "off".into(),
            Self::Ban { .. } => "banned".into(),
            Self::Gone { .. } => "gone".into(),
            Self::Absent { .. } | Self::Edge | Self::Copilot | Self::NewAccounts(_) => return None,
        })
    }

    fn now(&self) -> Before {
        match self {
            Self::Value { machine, key, name, .. } => read(root(*machine), key, name).map(|(kind, bytes)| format!("{kind} {}", hex(&bytes))),
            Self::Rule { key, name, .. } => read(HKEY_USERS, key, name).map(|(kind, bytes)| format!("{kind} {}", hex(&bytes))),
            Self::Absent { key, name } => read(HKEY_LOCAL_MACHINE, key, name).map(|(kind, bytes)| format!("{kind} {}", hex(&bytes))),
            Self::Gone { file, stand } => depart::is_gone(file, *stand).map(|gone| if gone { "gone" } else { "there" }.into()),
            Self::Key(key) => is_there(key).then(|| "there".into()),
            Self::Service { name, .. } => service(name, None).ok().map(|start| start.to_string()),
            Self::Task(path) => task(path, None).ok().map(|on| if on { "on" } else { "off" }.into()),
            Self::Ban { file, user } => ban::is_set(file, user).then(|| "banned".into()),
            Self::Edge => EDGE.is_here().then(|| "there".into()),
            Self::Copilot => COPILOT.is_here().then(|| "there".into()),
            Self::NewAccounts(family) => packages::for_new_accounts().iter().any(|app| app.family == *family).then(|| "there".into()),
        }
    }

    /// Things that this Windows does not have stay as they are.
    fn is_missing(&self) -> bool {
        match self {
            Self::Service { .. } | Self::Task(_) | Self::Gone { .. } => self.now().is_none(),
            Self::Ban { file, .. } => !file.exists(),
            Self::Value { .. } | Self::Rule { .. } | Self::Absent { .. } | Self::Key(_) | Self::Edge | Self::Copilot | Self::NewAccounts(_) => false,
        }
    }

    fn set(&self, to: &Before) {
        match self {
            Self::Value { machine, key, name, .. } => put(root(*machine), key, name, to),
            Self::Rule { key, name, .. } => put(HKEY_USERS, key, name, to),
            Self::Absent { key, name } => put(HKEY_LOCAL_MACHINE, key, name, to),
            Self::Gone { file, stand } => _ = if to.as_deref() == Some("gone") { depart::leave(file, *stand) } else { depart::come_back(file) },
            Self::Key(key) if to.is_some() => _ = unsafe { RegCreateKeyW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), &mut HKEY::default()) },
            Self::Key(key) => _ = unsafe { RegDeleteKeyW(HKEY_LOCAL_MACHINE, &HSTRING::from(key)) },
            Self::Service { name, .. } => _ = service(name, to.as_ref().and_then(|start| start.parse().ok())),
            Self::Task(path) => _ = task(path, Some(to.as_deref() == Some("on"))),
            Self::Ban { file, user } => _ = ban::set(file, user, to.is_some()),
            Self::Edge | Self::Copilot => {
                let product = if *self == Self::Edge { EDGE } else { COPILOT };
                match to {
                    None => product.remove(),
                    Some(_) if !product.is_here() => product.bring_back(),
                    Some(_) => {}
                }
            }
            Self::NewAccounts(family) => _ = packages::give_to_new_accounts(family, to.is_some()),
        }
    }

    /// Makes it for good, without writing down what was there.
    pub fn make(&self) {
        self.set(&self.wanted());
    }

    fn parse(place: &str) -> Option<Self> {
        let mut parts = place.split('\t').map(String::from);
        Some(match parts.next()?.as_str() {
            "value" => Self::Value { machine: parts.next()? == "machine", key: parts.next()?, name: parts.next()?, to: Vec::new(), kind: 0 },
            "rule" => Self::Rule { key: parts.next()?, name: parts.next()?, to: 0 },
            "absent" => Self::Absent { key: parts.next()?, name: parts.next()? },
            "gone" => Self::Gone { stand: *Stand::ALL.get(parts.next()?.parse::<usize>().ok()?)?, file: parts.next()?.into() },
            "key" => Self::Key(parts.next()?),
            "service" => Self::Service { name: parts.next()?, start: 0 },
            "task" => Self::Task(parts.next()?),
            "ban" => Self::Ban { file: parts.next()?.into(), user: parts.next()? },
            "edge" => Self::Edge,
            "copilot" => Self::Copilot,
            "new accounts" => Self::NewAccounts(parts.next()?),
            _ => return None,
        })
    }
}

/// A place and what was there, with an equals sign between them on every line.
fn load(record: &Path) -> Vec<(String, Before)> {
    let line = |line: &str| {
        let (place, before) = line.rsplit_once("\t= ")?;
        Some((place.to_string(), Some(before.to_string()).filter(|before| before != "nothing")))
    };
    std::fs::read_to_string(record).unwrap_or_default().lines().filter_map(line).collect()
}

/// Whether a change was made before, even if it has not lasted.
pub fn is_noted(change: &Change, record: &Path) -> bool {
    load(record).iter().any(|(place, _)| *place == change.place())
}

/// Whether something that stands under the name of a file of Windows was taken from there.
pub fn has_lost_a_stand(record: &Path) -> bool {
    let changes = load(record).into_iter().filter_map(|(place, _)| Change::parse(&place));
    changes.into_iter().any(|change| matches!(change, Change::Gone { file, stand } if depart::is_lost(&file, stand)))
}

/// Everything that was changed.
pub fn noted(record: &Path) -> HashSet<String> {
    load(record).into_iter().map(|(place, _)| place).collect()
}

/// Makes the changes that are not there yet. Returns those that Windows did not take.
pub fn make(changes: &[Change], record: &Path) -> std::io::Result<Vec<Change>> {
    let mut before = load(record);
    let open: Vec<&Change> = changes.iter().filter(|change| !change.is_missing() && change.now() != change.wanted()).collect();
    for change in &open {
        if !before.iter().any(|(place, _)| *place == change.place()) {
            before.push((change.place(), change.now()));
        }
    }
    save(&before, record)?;
    open.iter().for_each(|change| change.set(&change.wanted()));
    Ok(open.into_iter().filter(|change| change.now() != change.wanted()).cloned().collect())
}

fn save(all: &[(String, Before)], record: &Path) -> std::io::Result<()> {
    let line = |(place, before): &(String, Before)| format!("{place}\t= {}\n", before.as_deref().unwrap_or("nothing"));
    std::fs::write(record, all.iter().map(line).collect::<String>())
}

/// Puts everything back that `make` has written down.
pub fn undo(record: &Path) {
    undo_where(record, |_| true);
}

/// Puts back what is chosen by its place. The record goes with the last of it.
pub fn undo_where(record: &Path, is_chosen: impl Fn(&str) -> bool) {
    let (chosen, rest): (Vec<_>, Vec<_>) = load(record).into_iter().partition(|(place, _)| is_chosen(place));
    for (place, before) in chosen.iter().rev() {
        if let Some(change) = Change::parse(place) {
            change.set(before);
        }
    }
    let _ = if rest.is_empty() { std::fs::remove_file(record) } else { save(&rest, record) };
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    let pair = |at: usize| u8::from_str_radix(text.get(at..at + 2)?, 16).ok();
    (0..text.len()).step_by(2).filter_map(pair).collect()
}

fn root(machine: bool) -> HKEY {
    if machine { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

fn read(root: HKEY, key: &str, name: &str) -> Option<(u32, Vec<u8>)> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let (mut kind, mut size) = (REG_VALUE_TYPE(0), 0);
    let flags = RRF_RT_ANY | RRF_NOEXPAND;
    unsafe {
        RegGetValueW(root, &key, &name, flags, Some(&mut kind), None, Some(&mut size)).ok().ok()?;
        let mut bytes = vec![0; size as usize];
        let status = RegGetValueW(root, &key, &name, flags, Some(&mut kind), Some(bytes.as_mut_ptr().cast()), Some(&mut size));
        bytes.truncate(size as usize);
        (status == ERROR_SUCCESS).then_some((kind.0, bytes))
    }
}

/// Sets a value to what the record says about it.
fn put(root: HKEY, key: &str, name: &str, to: &Before) {
    match to.as_deref().and_then(|to| to.split_once(' ')) {
        Some((kind, bytes)) => write(root, key, name, kind.parse().unwrap_or(0), &unhex(bytes)),
        None => forget(root, key, name),
    }
}

fn is_there(key: &str) -> bool {
    let mut open = HKEY::default();
    unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, &HSTRING::from(key), None, KEY_READ, &mut open).is_ok() && RegCloseKey(open).is_ok() }
}

fn write(root: HKEY, key: &str, name: &str, kind: u32, bytes: &[u8]) {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    unsafe {
        if RegSetKeyValueW(root, &key, &name, kind, Some(bytes.as_ptr().cast()), bytes.len() as u32).is_err() {
            if let Some(open) = open_anyway(root, &key) {
                let _ = RegSetValueExW(*open, &name, None, REG_VALUE_TYPE(kind), Some(bytes));
            }
        }
    }
}

/// Windows keeps some keys from administrators too, unless they come with the rights of a program for backups.
unsafe fn open_anyway(root: HKEY, key: &HSTRING) -> Option<Owned<HKEY>> {
    ban::claim_backup_rights().ok()?;
    let mut open = Owned::new(HKEY::default());
    RegCreateKeyExW(root, key, None, PCWSTR::null(), REG_OPTION_BACKUP_RESTORE, KEY_WRITE, None, &mut *open, None).is_ok().then_some(open)
}

/// Removes a value, and its key if that is empty then.
fn forget(root: HKEY, key: &str, name: &str) {
    let (key, mut open, mut keys, mut values) = (HSTRING::from(key), HKEY::default(), 1, 1);
    unsafe {
        let guarded = if RegDeleteKeyValueW(root, &key, &HSTRING::from(name)) == ERROR_ACCESS_DENIED { open_anyway(root, &key) } else { None };
        if let Some(open) = &guarded {
            let _ = RegDeleteValueW(**open, &HSTRING::from(name));
        }
        if RegOpenKeyExW(root, &key, None, KEY_READ, &mut open).is_ok() {
            let _ = RegQueryInfoKeyW(open, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None);
            let _ = RegCloseKey(open);
        }
        if keys == 0 && values == 0 {
            match guarded {
                Some(open) => _ = NtDeleteKey(HANDLE(open.0)),
                None => _ = RegDeleteKeyW(root, &key),
            }
        }
    }
}

/// Returns how a service starts, after changing that if `to` is given. Disabled services are also stopped.
fn service(name: &str, to: Option<u32>) -> Result<u32> {
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let rights = if to.is_some() { SERVICE_QUERY_CONFIG | SERVICE_CHANGE_CONFIG | SERVICE_STOP } else { SERVICE_QUERY_CONFIG };
        let service = Owned::new(OpenServiceW(*manager, &HSTRING::from(name), rights)?);
        if let Some(to) = to {
            ChangeServiceConfigW(*service, ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE), SERVICE_START_TYPE(to), SERVICE_ERROR(SERVICE_NO_CHANGE), None, None, None, None, None, None, None)?;
            if to == SERVICE_DISABLED.0 {
                let _ = ControlService(*service, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default());
            }
        }
        let mut size = 0;
        let _ = QueryServiceConfigW(*service, None, 0, &mut size);
        // The strings lie behind the structure, which needs its alignment.
        let mut buffer = vec![0u64; size as usize / 8 + 1];
        let config = buffer.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
        QueryServiceConfigW(*service, Some(config), size, &mut size)?;
        Ok((*config).dwStartType.0)
    }
}

/// Asking for this takes longer than looking at a task, of which there are many.
unsafe fn top_of_tasks() -> Result<ITaskFolder> {
    thread_local!(static TOP: OnceCell<ITaskFolder> = const { OnceCell::new() });
    if let Some(top) = TOP.with(|top| top.get().cloned()) {
        return Ok(top);
    }
    let tasks: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
    let nothing = VARIANT::default();
    tasks.Connect(&nothing, &nothing, &nothing, &nothing)?;
    let top = tasks.GetFolder(&BSTR::from("\\"))?;
    Ok(TOP.with(|kept| kept.get_or_init(|| top).clone()))
}

/// The paths of all scheduled tasks that whoever runs this may see.
pub fn tasks() -> Vec<String> {
    let (mut all, mut waiting) = (Vec::new(), Vec::from_iter(unsafe { top_of_tasks() }));
    while let Some(folder) = waiting.pop() {
        unsafe {
            if let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) {
                let path = |i| Some(tasks.get_Item(&VARIANT::from(i)).ok()?.Path().ok()?.to_string());
                all.extend((1..=tasks.Count().unwrap_or(0)).filter_map(path));
            }
            if let Ok(below) = folder.GetFolders(0) {
                waiting.extend((1..=below.Count().unwrap_or(0)).filter_map(|i| below.get_Item(&VARIANT::from(i)).ok()));
            }
        }
    }
    all
}

/// Returns whether a scheduled task is on, after switching it if `to` is given.
fn task(path: &str, to: Option<bool>) -> Result<bool> {
    unsafe {
        let task = top_of_tasks()?.GetTask(&BSTR::from(path.trim_start_matches('\\')))?;
        if let Some(to) = to {
            task.SetEnabled(VARIANT_BOOL::from(to))?;
        }
        Ok(task.Enabled()?.as_bool())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_comes_back_as_it_was() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let (root, key) = (HKEY_CURRENT_USER, r"Software\ksuite setup test");
        let record = std::env::temp_dir().join(format!("ksetup {}.txt", std::process::id()));
        write(root, key, "old", REG_EXPAND_SZ.0, &[65, 0, 0, 0]);
        write(root, key, "same", REG_DWORD.0, &[1, 0, 0, 0]);
        let changes = [number(false, key, "old", 7), number(false, key, "same", 1), text(false, &format!(r"{key}\deep"), "", "new"), Change::Service { name: "no such service".into(), start: 4 }];
        assert!(make(&changes, &record).unwrap().is_empty());
        assert_eq!(read(root, key, "old"), Some((REG_DWORD.0, vec![7, 0, 0, 0])));
        assert_eq!(load(&record).len(), 2, "what was right already and what is missing are left out");
        // A second time finds nothing to do and keeps the first record.
        let first = std::fs::read(&record).unwrap();
        assert!(make(&changes, &record).unwrap().is_empty());
        assert_eq!(std::fs::read(&record).unwrap(), first);
        undo(&record);
        assert_eq!(read(root, key, "old"), Some((REG_EXPAND_SZ.0, vec![65, 0, 0, 0])));
        assert_eq!(read(root, &format!(r"{key}\deep"), ""), None);
        assert!(!record.exists());
        let _ = unsafe { RegDeleteTreeW(root, &HSTRING::from(key)) };
    }

    #[test]
    fn services_and_tasks_can_be_read() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        assert_eq!(service("RpcSs", None).ok(), Some(SERVICE_AUTO_START.0));
        assert!(service("no such service", None).is_err());
        assert!(task(r"\Microsoft\Windows\Time Synchronization\SynchronizeTime", None).is_ok());
        assert!(task(r"\no such task", None).is_err());
    }
}
