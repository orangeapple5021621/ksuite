//! Installed programs and apps with a way to remove them, and which of them opens what.

use crate::rows::{Group, Row};
use kit::installed::{self, Installed};
use windows::core::*;
use windows::ApplicationModel::PackageSignatureKind;
use windows::Management::Deployment::PackageManager;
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
pub fn read() -> Vec<Group> {
    let mut apps = installed::all();
    apps.dedup_by(|a, b| a.name == b.name);
    let mut rows: Vec<Row> = apps.into_iter().map(row).collect();
    rows.extend(from_the_store().unwrap_or_default());
    rows.sort_by_key(|row| row.title.to_lowercase());
    let startup = kit::sibling("ktask.exe").map(|tasks| Row::button("\u{E945}", "Startup apps", "Open", move || crate::open(&tasks, "startup")));
    let more = kit::sibling("kget.exe").map(|get| {
        let newer = get.clone();
        [
            Row::button("\u{E896}", "Find more", "Open", move || crate::open(&get, "")).note("Thousands of programs, without looking for their websites"),
            Row::button("\u{E777}", "Newer versions", "Look", move || crate::open(&newer, "updates")).note("Of what is installed here, all at once if you like"),
        ]
    });
    let count = format!("{} installed", rows.len());
    vec![
        Group::new("", more.into_iter().flatten().chain(startup).chain(crate::setup::cleared()).collect()),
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
        // Windows can do without this one, but nobody can look after its virus protection then.
        let is_needed = package.Id().ok()?.Name().ok()? == "Microsoft.SecHealthUI";
        let is_app = !is_needed && package.SignatureKind().ok()? != PackageSignatureKind::System && !package.IsFramework().ok()? && !package.IsResourcePackage().ok()?;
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

fn row(app: Installed) -> Row {
    let size = size(app.kilobytes);
    let note = [app.maker, size].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
    let (program, arguments) = installed::split(&app.remove);
    let remove = move || crate::open(&program, &arguments);
    let row = Row::careful("\u{E74C}", app.name, "Remove", remove).note(note);
    if app.icon.is_empty() { row } else { row.icon(app.icon) }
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
    fn sizes_read_well() {
        assert_eq!((size(0), size(200), size(51_200), size(2_000_000)), ("".into(), "1 MB".into(), "50 MB".into(), "1.9 GB".into()));
    }
}
