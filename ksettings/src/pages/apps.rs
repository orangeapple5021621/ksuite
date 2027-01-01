//! Installed programs and apps with a way to remove them, and which of them opens what.

use crate::rows::{Group, Row};
use kit::address::Choice;
use kit::installed::{self, Installed};
use std::path::Path;
use std::process::Command;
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
        Group::new("What opens", KINDS.map(opener).into_iter().chain(guarded()).collect()),
        Group::new(count, rows),
    ]
}

fn opener((glyph, title, kind): (&'static str, &'static str, &'static str)) -> Row {
    let now = opened_by(kind);
    let row = match changer(kind) {
        Changer::Nobody => Row::value(glyph, title, ""),
        _ => Row::button(glyph, title, "Change", move || choose_opener(kind)),
    }.note(now.0);
    if now.1.is_empty() { row } else { row.icon(now.1) }
}

fn guarded() -> Option<Row> {
    let note = match KINDS.iter().map(|(.., kind)| changer(kind)).find(|changer| *changer != Changer::Files)? {
        Changer::Nobody => "To change it, bring Windows' own Settings back under Look, choose there and remove them again. Your choice stays",
        _ => "Change opens its own page then. Type the kind there, such as .mp4 or https",
    };
    Some(Row::value("\u{E946}", "Windows guards what was chosen once", "").note(note))
}

/// Who can change what opens a kind of file or address.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Changer {
    /// Nobody has chosen so far, so our own window can ask.
    Files,
    /// A choice that was made can only be changed on Windows' own page.
    Windows,
    /// That page was removed.
    Nobody,
}

pub fn changer(kind: &str) -> Changer {
    let can_ask = if kind.starts_with('.') { !kit::app::is_chosen(kind) } else { is_asked(&ask(kind, ASSOCSTR_EXECUTABLE)) };
    if can_ask && kit::sibling("kfiles.exe").is_some() {
        Changer::Files
    } else if kit::pages::has_windows_settings() {
        Changer::Windows
    } else {
        Changer::Nobody
    }
}

pub fn choose_opener(kind: &str) {
    match (changer(kind), kit::sibling("kfiles.exe")) {
        (Changer::Files, Some(files)) => _ = Command::new(files).args(["--for", kind]).spawn(),
        _ => crate::open("windows:defaultapps", ""),
    }
}

/// What Windows knows about the program for a kind of file or address, or for a class.
fn ask(kind: &str, what: ASSOCSTR) -> String {
    let (mut units, mut length) = ([0u16; 520], 520);
    let found = unsafe { AssocQueryStringW(ASSOCF_NONE, what, &HSTRING::from(kind), None, Some(PWSTR(units.as_mut_ptr())), &mut length) };
    if found.is_ok() { String::from_utf16_lossy(&units[..(length as usize).saturating_sub(1).min(520)]) } else { String::new() }
}

/// Whether addresses go to our own window, which asks or knows what was chosen there.
fn is_asked(file: &str) -> bool {
    file.to_ascii_lowercase().ends_with(r"\kfiles.exe")
}

/// The name of the program and its file.
pub fn opened_by(kind: &str) -> (String, String) {
    let app = ask(kind, ASSOCSTR_APPID);
    let file = if app.contains('!') { format!(r"shell:AppsFolder\{app}") } else { ask(kind, ASSOCSTR_EXECUTABLE) };
    if !kind.starts_with('.') && is_asked(&file) {
        return match Choice::of(kind) {
            None => ("Asks every time".into(), String::new()),
            Some(Choice::Way(way)) => (way.name().into(), String::new()),
            Some(Choice::Class(class)) => opened_by(&class),
            Some(Choice::File(file)) => (Path::new(&file).file_stem().unwrap_or_default().to_string_lossy().into_owned(), file),
        };
    }
    // Windows' own question stands in where nothing was chosen.
    if file.is_empty() || file.to_ascii_lowercase().ends_with("openwith.exe") {
        return ("Nothing yet".into(), String::new());
    }
    (ask(kind, ASSOCSTR_FRIENDLYAPPNAME), file)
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
