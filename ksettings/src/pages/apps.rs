//! Installed programs and apps with a way to remove them, and which of them opens what.

use kit::registry::{number, subkeys, text, MACHINE, USER};
use crate::rows::{Group, Row};
use windows::core::*;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::Shell::*;

/// What people open most, by its ending or by how its address begins.
const KINDS: [(&str, &str, &str); 8] = [
    ("\u{E774}", "Websites", "https"),
    ("\u{E715}", "Email addresses", "mailto"),
    ("\u{EA90}", "PDF files", ".pdf"),
    ("\u{E8B9}", "Pictures", ".jpg"),
    ("\u{E8B2}", "Videos", ".mp4"),
    ("\u{E8D6}", "Music", ".mp3"),
    ("\u{E8A5}", "Text files", ".txt"),
    ("\u{E8B7}", "ZIP files", ".zip"),
];
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall";

struct App {
    name: String,
    maker: String,
    icon: String,
    kilobytes: u32,
    remove: String,
}

pub fn read() -> Vec<Group> {
    let mut apps: Vec<App> = [(USER, UNINSTALL), (MACHINE, UNINSTALL), (MACHINE, UNINSTALL_32)]
        .into_iter()
        .flat_map(|(root, list)| subkeys(root, list).into_iter().filter_map(move |key| app(root, &format!(r"{list}\{key}"))))
        .collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    apps.dedup_by(|a, b| a.name == b.name);
    let mut rows: Vec<Row> = apps.into_iter().map(row).collect();
    rows.extend(from_the_store().unwrap_or_default());
    rows.sort_by_key(|row| row.title.to_lowercase());
    let startup = kit::sibling("ktask.exe").map(|tasks| Row::button("\u{E945}", "Startup apps", "Open", move || crate::open(&tasks, "startup")));
    let count = format!("{} installed", rows.len());
    vec![
        Group::new("", startup.into_iter().chain(crate::setup::cleared()).collect()),
        Group::new("What opens", KINDS.map(opener).to_vec()),
        Group::new(count, rows),
    ]
}

/// Asks Windows for another program. It lets nobody else decide that, so that no program can push itself in.
fn opener((glyph, title, kind): (&'static str, &'static str, &'static str)) -> Row {
    let now = opened_by(kind);
    let row = Row::button(glyph, title, "Change", move || choose_opener(kind)).note(now.0);
    if now.1.is_empty() { row } else { row.icon(now.1) }
}

pub fn choose_opener(kind: &str) {
    let name = HSTRING::from(kind);
    let of = if kind.starts_with('.') { OAIF_REGISTER_EXT } else { OAIF_URL_PROTOCOL };
    let question = OPENASINFO { pcszFile: PCWSTR(name.as_ptr()), pcszClass: PCWSTR::null(), oaifInFlags: OAIF_ALLOW_REGISTRATION | OAIF_FORCE_REGISTRATION | of };
    let _ = unsafe { SHOpenWithDialog(None, &question) };
}

/// The name of the program and its file.
pub fn opened_by(kind: &str) -> (String, String) {
    let ask = |what| {
        let (mut units, mut length) = ([0u16; 520], 520);
        let found = unsafe { AssocQueryStringW(ASSOCF_NONE, what, &HSTRING::from(kind), None, Some(PWSTR(units.as_mut_ptr())), &mut length) };
        if found.is_ok() { String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1).min(520)]) } else { String::new() }
    };
    let app = ask(ASSOCSTR_APPID);
    let file = if app.contains('!') { format!(r"shell:AppsFolder\{app}") } else { ask(ASSOCSTR_EXECUTABLE) };
    // Windows' own question stands in where nothing was chosen.
    if file.is_empty() || file.to_ascii_lowercase().ends_with("openwith.exe") {
        return ("Nothing yet".into(), String::new());
    }
    (ask(ASSOCSTR_FRIENDLYAPPNAME), file)
}

/// Apps in packages, without the parts of Windows and what other apps are built on.
fn from_the_store() -> Result<Vec<Row>> {
    let own = PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())?;
    Ok(own.into_iter().filter_map(|package| {
        let is_app = package.SignatureKind().ok()? != PackageSignatureKind::System && !package.IsFramework().ok()? && !package.IsResourcePackage().ok()?;
        let name = package.DisplayName().ok()?.to_string();
        let entries = package.GetAppListEntries().ok().filter(|entries| is_app && entries.Size().is_ok_and(|count| count > 0))?;
        let id = package.Id().ok()?.FullName().ok()?;
        let maker = package.PublisherDisplayName().map_or(String::new(), |maker| maker.to_string());
        let app = entries.GetAt(0).ok()?.AppUserModelId().ok()?;
        (!name.is_empty()).then(|| {
            Row::careful("\u{E74C}", name, "Remove", move || {
                let _ = PackageManager::new().and_then(|manager| manager.RemovePackageAsync(&id)?.join());
            }).note(maker).icon(format!(r"shell:AppsFolder\{app}"))
        })
    }).collect())
}

fn app(root: HKEY, key: &str) -> Option<App> {
    let read = |name: &str| text(root, key, name);
    let is_part = number(root, key, "SystemComponent") == Some(1) || read("ParentKeyName").is_some();
    if is_part {
        return None;
    }
    Some(App {
        name: read("DisplayName")?,
        maker: read("Publisher").unwrap_or_default(),
        icon: icon_file(&read("DisplayIcon").unwrap_or_default()),
        kilobytes: number(root, key, "EstimatedSize").unwrap_or(0),
        remove: read("UninstallString")?,
    })
}

fn row(app: App) -> Row {
    let size = size(app.kilobytes);
    let note = [app.maker, size].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
    let (program, arguments) = split(&app.remove);
    let remove = move || crate::open(&program, &arguments);
    let row = Row::careful("\u{E74C}", app.name, "Remove", remove).note(note);
    if app.icon.is_empty() { row } else { row.icon(app.icon) }
}

/// `"C:\a.exe",0` names the first icon of the file; only the file is of use here.
fn icon_file(value: &str) -> String {
    let file = match value.rsplit_once(',') {
        Some((file, index)) if index.trim().parse::<i32>().is_ok() => file,
        _ => value,
    };
    file.trim().trim_matches('"').to_string()
}

/// Separates the program from what it is told, with or without quotes around it.
fn split(command: &str) -> (String, String) {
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

fn size(kilobytes: u32) -> String {
    match kilobytes as f64 / 1024.0 {
        0.0 => String::new(),
        mega if mega >= 1000.0 => format!("{:.1} GB", mega / 1024.0),
        mega => format!("{:.0} MB", mega.max(1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uninstall_commands_are_taken_apart() {
        let parts = |command: &str| split(command);
        assert_eq!(parts(r#""C:\Program Files\A B\un.exe" /S"#), (r"C:\Program Files\A B\un.exe".into(), "/S".into()));
        assert_eq!(parts(r"C:\Program Files\A B\un.exe --x"), (r"C:\Program Files\A B\un.exe".into(), "--x".into()));
        assert_eq!(parts("MsiExec.exe /I{12-34}"), ("MsiExec.exe".into(), "/X{12-34}".into()));
        assert_eq!(parts(r#""C:\a.exe" /I{1}"#).1, "/I{1}");
    }

    #[test]
    fn icons_and_sizes_read_well() {
        assert_eq!(icon_file(r#""C:\a, b\c.exe",0"#), r"C:\a, b\c.exe");
        assert_eq!(icon_file(r"C:\a, b\c.ico"), r"C:\a, b\c.ico");
        assert_eq!((size(0), size(200), size(51_200), size(2_000_000)), ("".into(), "1 MB".into(), "50 MB".into(), "1.9 GB".into()));
    }
}
