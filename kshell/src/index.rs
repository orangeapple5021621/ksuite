//! Builds the app list and its icons. Runs in a short-lived child process, because
//! loading shell icons leaves tens of megabytes behind in whoever does it.

use crate::apps::{self, App, ICON};
use crate::{shortcuts, tile};
use kit::{Sprite, Text};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;

/// Beside the list, for the colour of the icons in it.
const COLOUR: &str = "apps colour.txt";
const DOCUMENTS: [&str; 8] = [".txt", ".pdf", ".html", ".htm", ".chm", ".url", ".rtf", ".ico"];

pub fn build() -> Result<()> {
    let suite = apps::suite(kit::sibling);
    apps::pin_basics(&suite);
    kit::settings::Settings::load();
    write(&apps::file("apps.idx"), gather(&suite)?)?;
    Ok(std::fs::write(apps::file(COLOUR), colour())?)
}

/// Whether the suite's programs have another colour in the list than they should.
pub fn is_outdated() -> bool {
    std::fs::read_to_string(apps::file(COLOUR)).unwrap_or_default() != colour()
}

fn colour() -> String {
    format!("{:06x}", kit::theme::accent().rgb)
}

/// `--shot-index`: writes the list into another folder, for pictures of a menu that isn't installed.
pub fn shot(folder: &str) -> Result<()> {
    write(&Path::new(folder).join("apps.idx"), gather(&apps::suite(kit::sibling))?)
}

/// How many entries there are, their texts and their icons.
type Index = (u32, Vec<u8>, Vec<u8>);

fn gather(suite: &[(App, String)]) -> Result<Index> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let mut found = installed()?;
    for new in shortcuts::all() {
        let is_known = found.iter().any(|app| [&new.id, &new.start].iter().any(|own| own.eq_ignore_ascii_case(&app.path)));
        if !is_known && wanted(&new.name, &new.id) {
            found.push(App { name: new.name, path: new.start, runs: 0 });
        }
    }
    // Notes that were never saved are still in Windows' own version, so it stays within reach.
    if found.iter().any(|app| app.path == apps::NOTEPAD) && apps::own_version(apps::NOTEPAD).is_some() {
        found.push(App { name: "Windows Notepad".into(), path: apps::shell_path(apps::NOTEPAD), runs: 0 });
    }
    let runs = launch_counts();
    for app in &mut found {
        app.runs += runs.iter().filter(|(name, _)| same_app(name, app)).map(|(_, n)| n).sum::<u32>();
    }
    join(&mut found, suite);
    for (path, _) in apps::pins() {
        let is_file = path.contains(":\\") && std::path::Path::new(&path).exists();
        if is_file && !found.iter().any(|a| a.path == path) {
            found.push(App { name: file_name(&path), path, runs: 0 });
        }
    }
    found.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| is_guid(&a.path).cmp(&is_guid(&b.path))));
    let mut seen: std::collections::HashSet<String> = suite.iter().map(|(app, _)| app.name.to_lowercase()).collect();
    found.retain(|a| own_file(suite, &a.path).is_some() || seen.insert(a.name.to_lowercase()));

    let (blank, mut text) = (Blank::learn(), Text::new());
    let mut header = Vec::new();
    let mut icons = Vec::with_capacity(found.len() * ICON * ICON * 4);
    let mut count = 0u32;
    for app in &found {
        let source = own_file(suite, &app.path).map_or_else(|| apps::shell_path(&app.path), String::from);
        let Some(icon) = kit::icon::load(&source, 256) else { continue };
        for text in [&app.name, &app.path] {
            header.extend((text.len() as u16).to_le_bytes());
            header.extend(text.as_bytes());
        }
        header.extend(app.runs.to_le_bytes());
        let icon = kit::icon::normalise(&icon, ICON);
        let icon = if blank.is_it(&icon) { tile::cover(&app.path).unwrap_or_else(|| tile::letter(&app.name, &mut text)) } else { icon };
        icons.extend(icon.px.iter().flat_map(|p| p.to_le_bytes()));
        count += 1;
    }
    Ok((count, header, icons))
}

/// What Windows shows for programs and files without an icon.
struct Blank([Option<Sprite>; 2]);

impl Blank {
    fn learn() -> Self {
        let windows = std::env::var("SystemRoot").unwrap_or_default();
        Self([r"System32\where.exe", r"System32\drivers\etc\hosts"].map(|file| {
            kit::icon::load(&format!(r"{windows}\{file}"), 256).map(|icon| kit::icon::normalise(&icon, ICON))
        }))
    }

    fn is_it(&self, icon: &Sprite) -> bool {
        let differs = |a: &u32, b: &u32| [24, 16, 8, 0].iter().any(|shift| (a >> shift & 255).abs_diff(b >> shift & 255) > 12);
        self.0.iter().flatten().any(|blank| blank.px.iter().zip(&icon.px).filter(|(a, b)| differs(a, b)).count() < ICON * ICON / 200)
    }
}

/// Writes beside the old index and swaps it in, so a reader never sees half a file.
fn write(path: &Path, (count, header, icons): Index) -> Result<()> {
    let fresh = path.with_extension("new");
    let mut file = std::fs::File::create(&fresh)?;
    file.write_all(apps::MAGIC)?;
    file.write_all(&count.to_le_bytes())?;
    file.write_all(&(header.len() as u32).to_le_bytes())?;
    file.write_all(&header)?;
    file.write_all(&icons)?;
    drop(file);
    Ok(std::fs::rename(fresh, path)?)
}

fn own_file<'a>(suite: &'a [(App, String)], path: &str) -> Option<&'a str> {
    suite.iter().find(|(own, _)| own.path.eq_ignore_ascii_case(path)).map(|(_, file)| file.as_str())
}

/// Puts the suite's own programs in the list, in place of what they replace and of their own shortcuts.
fn join(found: &mut Vec<App>, suite: &[(App, String)]) {
    for (own, _) in suite {
        let runs = found.extract_if(.., |app| app.path.eq_ignore_ascii_case(&own.path)).map(|app| app.runs).max();
        found.push(App { runs: runs.unwrap_or(0), ..own.clone() });
    }
}

fn installed() -> Result<Vec<App>> {
    let mut found = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            if items.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            let read = |kind| -> Result<String> {
                let text = item.GetDisplayName(kind)?;
                let owned = text.to_string();
                CoTaskMemFree(Some(text.0 as *const _));
                Ok(owned?)
            };
            let (Ok(name), Ok(path)) = (read(SIGDN_NORMALDISPLAY), read(SIGDN_PARENTRELATIVEPARSING)) else { continue };
            // Without Explorer, what was removed stays in this list.
            let is_gone = shortcuts::target(&item).is_some_and(|program| !program.exists());
            if wanted(&name, &path) && !is_gone {
                found.push(App { name, path, runs: 0 });
            }
        }
    }
    Ok(found)
}

/// Start menu folders are full of manuals, web links and uninstallers.
fn wanted(name: &str, path: &str) -> bool {
    let (name, path) = (name.to_lowercase(), path.to_lowercase());
    !(name.starts_with("uninstall") || path.starts_with("http") || DOCUMENTS.iter().any(|end| path.ends_with(end)))
}

/// Windows' own launch counts, from the UserAssist key (names are ROT13).
fn launch_counts() -> HashMap<String, u32> {
    const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\UserAssist";
    const LISTS: [&str; 2] = ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"];
    let mut counts = apps::own_runs();
    for list in LISTS {
        let mut key = HKEY::default();
        unsafe {
            let path = HSTRING::from(format!("{ROOT}\\{list}\\Count"));
            if RegOpenKeyExW(HKEY_CURRENT_USER, &path, None, KEY_READ, &mut key).is_err() {
                continue;
            }
            for i in 0.. {
                let (mut name, mut name_len) = ([0u16; 1024], 1024u32);
                let (mut data, mut data_len) = ([0u8; 72], 72u32);
                let status = RegEnumValueW(
                    key, i, Some(PWSTR(name.as_mut_ptr())), &mut name_len, None, None, Some(data.as_mut_ptr()), Some(&mut data_len),
                );
                if status.is_err() {
                    break;
                }
                let runs = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
                *counts.entry(rot13(&String::from_utf16_lossy(&name[..name_len as usize]))).or_default() += runs;
            }
            let _ = RegCloseKey(key);
        }
    }
    counts
}

fn rot13(text: &str) -> String {
    let turn = |c: char, base: u8| ((c as u8 - base + 13) % 26 + base) as char;
    text.chars()
        .map(|c| match c {
            'a'..='z' => turn(c, b'a'),
            'A'..='Z' => turn(c, b'A'),
            _ => c,
        })
        .collect()
}

fn same_app(counted: &str, app: &App) -> bool {
    counted.eq_ignore_ascii_case(&app.path)
        || counted.strip_suffix(".lnk").is_some_and(|c| c.rsplit('\\').next() == Some(app.name.as_str()))
}

fn is_guid(path: &str) -> bool {
    path.len() == 36 && path.as_bytes()[8] == b'-' && path.as_bytes()[23] == b'-'
}

fn file_name(path: &str) -> String {
    let stem = std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy();
    match stem.as_ref() {
        "chrome" if path.contains("chrome-win") => "Chromium".into(),
        other => {
            let mut letters = other.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junk_is_left_out() {
        assert!(!wanted("Uninstall GUI Wallet", r"D:\x\unins000.exe"));
        assert!(!wanted("Homepage", "https://example.com"));
        assert!(!wanted("Read Me", r"D:\x\ReadMe.htm"));
        assert!(wanted("Discord", "com.squirrel.Discord.Discord"));
    }

    #[test]
    fn programs_without_a_shortcut_are_named_after_their_file() {
        let names = [r"C:\a\notes.exe", "C:\\a\\\u{fc}bung.exe", "C:\\a\\\u{5fae}\u{4fe1}.exe", ""].map(file_name);
        assert_eq!(names, ["Notes", "\u{dc}bung", "\u{5fae}\u{4fe1}", ""]);
    }

    #[test]
    fn counts_match_shortcuts_and_ids() {
        let app = App { name: "Discord".into(), path: "com.squirrel.Discord.Discord".into(), runs: 0 };
        assert_eq!(rot13("Qvfpbeq.yax"), "Discord.lnk");
        assert!(same_app(r"{A77F5D77}\Discord.lnk", &app));
        assert!(same_app("com.squirrel.discord.discord", &app));
        assert!(!same_app(r"{A77F5D77}\Discord Canary.lnk", &app));
    }
}
