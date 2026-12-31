//! The programs that say they are installed, and how each is removed.

use crate::registry::{number, subkeys, text, CLASSES, MACHINE, USER};
use windows::Win32::System::Registry::HKEY;

pub const LIST: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const LIST_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub name: String,
    pub maker: String,
    pub version: String,
    /// The name of its entry, by which the makers know it again.
    pub key: String,
    pub icon: String,
    pub kilobytes: u32,
    /// What removes it.
    pub remove: String,
    /// The same without a question.
    pub remove_quietly: String,
    /// Whether it is there for everyone who uses the PC.
    pub is_for_all: bool,
    /// Whether Windows' own installer has put it there.
    pub is_msi: bool,
}

pub fn all() -> Vec<Installed> {
    let read = |(root, list): (HKEY, &str)| subkeys(root, list).into_iter().filter_map(|key| one(root, list, key)).collect::<Vec<_>>();
    let mut all: Vec<Installed> = [(USER, LIST), (MACHINE, LIST), (MACHINE, LIST_32)].into_iter().flat_map(read).collect();
    all.sort_by_key(|one| one.name.to_lowercase());
    all.dedup_by(|a, b| a.name == b.name && a.version == b.version);
    all
}

fn one(root: HKEY, list: &str, key: String) -> Option<Installed> {
    let place = format!(r"{list}\{key}");
    let (read, count) = (|name: &str| text(root, &place, name), |name: &str| number(root, &place, name));
    let is_part = count("SystemComponent") == Some(1) || read("ParentKeyName").is_some();
    if is_part {
        return None;
    }
    let is_msi = count("WindowsInstaller") == Some(1);
    let icon = icon_file(&read("DisplayIcon").unwrap_or_default());
    Some(Installed {
        name: read("DisplayName").filter(|name| !name.trim().is_empty())?,
        maker: read("Publisher").unwrap_or_default(),
        version: read("DisplayVersion").unwrap_or_default(),
        icon: if icon.is_empty() && is_msi { msi_icon(&key).unwrap_or_default() } else { icon },
        kilobytes: count("EstimatedSize").unwrap_or(0),
        remove: read("UninstallString")?,
        remove_quietly: read("QuietUninstallString").unwrap_or_default(),
        is_for_all: root == MACHINE,
        is_msi,
        key,
    })
}

/// `"C:\a.exe",0` names the first icon of the file; only the file is of use here.
fn icon_file(value: &str) -> String {
    let file = match value.rsplit_once(',') {
        Some((file, index)) if index.trim().parse::<i32>().is_ok() => file,
        _ => value,
    };
    file.trim().trim_matches('"').to_string()
}

/// Windows' own installer keeps the icons of what it has installed under names of its own.
fn msi_icon(product: &str) -> Option<String> {
    let place = format!(r"Installer\Products\{}", packed(product)?);
    let icon = icon_file(&text(CLASSES, &place, "ProductIcon")?);
    (!icon.is_empty()).then_some(icon)
}

/// `{12345678-ABCD-...}` the way that installer writes it: each part backwards, and the last ones in pairs.
fn packed(product: &str) -> Option<String> {
    let digits: Vec<char> = product.chars().filter(char::is_ascii_hexdigit).collect();
    let is_id = product.len() == 38 && digits.len() == 32;
    let turned = |(from, to): (usize, usize)| digits[from..to].iter().rev().collect::<String>();
    is_id.then(|| [(0, 8), (8, 12), (12, 16)].into_iter().chain((16..32).step_by(2).map(|at| (at, at + 2))).map(turned).collect())
}

/// Separates the program from what it is told, with or without quotes around it.
pub fn split(command: &str) -> (String, String) {
    let command = command.trim();
    if let Some((program, rest)) = command.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        return (program.to_string(), fixed(program, rest));
    }
    let end = command.to_ascii_lowercase().find(".exe").map_or(command.len(), |at| at + 4);
    let (program, rest) = command.split_at(end);
    (program.to_string(), fixed(program, rest))
}

/// Many installers register the command that repairs the program, although this list is for removing it.
fn fixed(program: &str, arguments: &str) -> String {
    let arguments = arguments.trim();
    let is_installer = program.to_ascii_lowercase().ends_with("msiexec.exe") || program.eq_ignore_ascii_case("msiexec");
    if is_installer { arguments.replace("/I{", "/X{").replace("/i{", "/X{") } else { arguments.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn products_are_found_under_their_turned_names() {
        assert_eq!(packed("{4B0BC91B-29A6-4B8C-A60B-6154FD3AE3AD}").as_deref(), Some("B19CB0B46A92C8B46AB01645DFA33EDA"));
        assert!(packed("7-Zip").is_none() && packed("{4B0BC91B}").is_none());
    }

    #[test]
    fn uninstall_commands_are_taken_apart() {
        let parts = |command: &str| split(command);
        assert_eq!(parts(r#""C:\Program Files\A B\un.exe" /S"#), (r"C:\Program Files\A B\un.exe".into(), "/S".into()));
        assert_eq!(parts(r"C:\Program Files\A B\un.exe --x"), (r"C:\Program Files\A B\un.exe".into(), "--x".into()));
        assert_eq!(parts("MsiExec.exe /I{12-34}"), ("MsiExec.exe".into(), "/X{12-34}".into()));
        assert_eq!(parts(r#""C:\a.exe" /I{1}"#).1, "/I{1}");
    }

    #[test]
    fn icons_are_files() {
        assert_eq!(icon_file(r#""C:\a, b\c.exe",0"#), r"C:\a, b\c.exe");
        assert_eq!(icon_file(r"C:\a, b\c.ico"), r"C:\a, b\c.ico");
    }

    #[test]
    fn this_pc_has_some() {
        assert!(all().iter().all(|one| !one.name.is_empty() && !one.remove.is_empty()));
    }
}
