//! Programs that start with Windows, and whether they are switched on.

use crate::registry::{self, USER};
use crate::{app, markup};
use std::path::PathBuf;
use windows::Win32::System::Registry::*;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
pub const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";

const MODEL: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel";
/// How Windows writes down whether something in a package starts: switched off by the user or on, or by a company.
const OFF: u32 = 1;
const ON: [u32; 2] = [2, 4];

/// Something in a package that starts with Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// The app it belongs to.
    pub app: String,
    /// The program within the package, and what is meant for it.
    pub program: String,
    pub words: String,
    key: String,
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub command: String,
    pub on: bool,
    /// Applies to every user, so changing it needs administrator rights.
    pub everyone: bool,
    /// Where Windows keeps whether it is on.
    pub list: &'static str,
    /// Set for what comes in a package, which no list has.
    pub task: Option<Task>,
}

pub fn root(everyone: bool) -> HKEY {
    if everyone { HKEY_LOCAL_MACHINE } else { HKEY_CURRENT_USER }
}

pub fn entries() -> Vec<Entry> {
    let mut found = Vec::new();
    for (everyone, key, list) in [(false, RUN, "Run"), (true, RUN, "Run"), (true, RUN_32, "Run32")] {
        for name in registry::values(root(everyone), key) {
            let command = registry::text(root(everyone), key, &name).unwrap_or_default();
            found.push(Entry { on: is_on(everyone, list, &name), name, command, everyone, list, task: None });
        }
    }
    for (everyone, variable) in [(false, "APPDATA"), (true, "ProgramData")] {
        let folder = PathBuf::from(std::env::var_os(variable).unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name != "desktop.ini" {
                let command = file.path().to_string_lossy().into_owned();
                found.push(Entry { on: is_on(everyone, "StartupFolder", &name), name, command, everyone, list: "StartupFolder", task: None });
            }
        }
    }
    found.extend(packaged());
    found.sort_by_key(|entry| (!entry.on, entry.name.to_lowercase()));
    found
}

/// Apps in packages say in their description what starts with Windows, and Windows keeps for each whether it may.
fn packaged() -> Vec<Entry> {
    let states = format!(r"{MODEL}\SystemAppData");
    let packages = registry::subkeys(USER, &format!(r"{MODEL}\Repository\Packages"));
    let mut found = Vec::new();
    for family in registry::subkeys(USER, &states) {
        for name in registry::subkeys(USER, &format!(r"{states}\{family}")) {
            let key = format!(r"{states}\{family}\{name}");
            let Some(state) = registry::number(USER, &key, "State") else { continue };
            let Some(package) = packages.iter().find(|package| is_of(package, &family)) else { continue };
            found.extend(described(package, &family, &name, key).map(|entry| Entry { on: ON.contains(&state), ..entry }));
        }
    }
    found
}

/// Whether the package with this full name is the main one of the family: `Name_1.0.0.0_x64__id` of `Name_id`.
fn is_of(package: &str, family: &str) -> bool {
    let Some((name, maker)) = family.rsplit_once('_') else { return false };
    package.strip_prefix(name).is_some_and(|rest| rest.starts_with('_')) && package.strip_suffix(maker).is_some_and(|rest| rest.ends_with("__"))
}

fn described(package: &str, family: &str, name: &str, key: String) -> Option<Entry> {
    let about = format!(r"{MODEL}\Repository\Packages\{package}");
    let folder = PathBuf::from(registry::text(USER, &about, "PackageRootFolder")?);
    let (label, task) = task(&std::fs::read_to_string(folder.join("AppxManifest.xml")).ok()?, family, name, key)?;
    let label = label.or_else(|| registry::text(USER, &about, "DisplayName").and_then(|label| app::plain(&label)));
    let command = folder.join(&task.program).to_string_lossy().into_owned();
    Some(Entry { name: label.unwrap_or_else(|| name.into()), command, on: false, everyone: false, list: "", task: Some(task) })
}

/// Finds a task in the description of a package, and what it is called there.
fn task(manifest: &str, family: &str, name: &str, key: String) -> Option<(Option<String>, Task)> {
    let at = manifest.find(&format!("TaskId=\"{name}\""))?;
    let [own, around, app] = ["StartupTask", "Extension", "<Application"].map(|name| markup::last(manifest, name, at));
    let (own, around, app) = (own?, around?, app?);
    let program = markup::attribute(around, "Executable").or_else(|| markup::attribute(app, "Executable"))?;
    let label = markup::attribute(own, "DisplayName").filter(|label| !label.starts_with("ms-resource:"));
    let words = markup::attribute(around, "Parameters").unwrap_or_default();
    Some((label, Task { app: format!("{family}!{}", markup::attribute(app, "Id")?), program, words, key }))
}

impl Task {
    pub fn set(&self, on: bool) {
        registry::set_number(&self.key, "State", if on { ON[0] } else { OFF });
    }

    /// Apps of the Store's older kind have nothing to start without Explorer.
    pub fn start(&self) {
        if !app::needs_explorer(&self.app) && app::start_program(&self.app, &self.program, &self.words).is_err() {
            let _ = app::start(&self.app, &self.words);
        }
    }
}

fn is_on(everyone: bool, list: &str, name: &str) -> bool {
    // An odd first byte means switched off.
    registry::bytes(root(everyone), &format!(r"{APPROVED}\{list}"), name).and_then(|state| state.first().copied()).is_none_or(|state| state & 1 == 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_is_found_in_the_description() {
        let text = r#"<Package><Applications><Application Id="Other" Executable="other.exe"/><Application Id="App" Executable="app.exe">
            <Extensions><desktop:Extension Category="windows.startupTask" Executable="bin\start.exe" uap10:Parameters="-q"><desktop:StartupTask TaskId="Go" Enabled="true" DisplayName="Sums" /></desktop:Extension>
            <uap5:Extension Category="windows.startupTask"><uap5:StartupTask TaskId="Late" DisplayName="ms-resource:x" /></uap5:Extension></Extensions></Application></Applications></Package>"#;
        let (label, found) = task(text, "Contoso.Sums_x", "Go", "k".into()).unwrap();
        assert_eq!((label.as_deref(), found), (Some("Sums"), Task { app: "Contoso.Sums_x!App".into(), program: r"bin\start.exe".into(), words: "-q".into(), key: "k".into() }));
        let (label, found) = task(text, "Contoso.Sums_x", "Late", String::new()).unwrap();
        assert_eq!((label, found.program.as_str()), (None, "app.exe"));
        assert!(task(text, "Contoso.Sums_x", "Never", String::new()).is_none());
    }

    #[test]
    fn packages_belong_to_their_family() {
        assert!(is_of("Contoso.Sums_1.0.0.0_x64__abc", "Contoso.Sums_abc"));
        assert!(!is_of("Contoso.Sums_1.0.0.0_neutral_split.scale-100_abc", "Contoso.Sums_abc"), "only a part of it");
        assert!(!is_of("Contoso.SumsPlus_1.0.0.0_x64__abc", "Contoso.Sums_abc") && !is_of("Contoso.Sums_1.0.0.0_x64__xyz", "Contoso.Sums_abc"));
    }

    #[test]
    fn what_starts_here_can_be_read() {
        entries().iter().filter(|entry| entry.task.is_some()).for_each(|entry| println!("{} {} {} {:?}", entry.on, entry.name, entry.command, entry.task));
    }
}
