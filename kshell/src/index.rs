//! Builds the app list and its icons. Runs in a short-lived child process, because
//! loading shell icons leaves tens of megabytes behind in whoever does it.

use crate::apps::{self, App, ICON};
use std::collections::HashMap;
use std::io::Write;
use windows::core::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::*;

const DOCUMENTS: [&str; 8] = [".txt", ".pdf", ".html", ".htm", ".chm", ".url", ".rtf", ".ico"];

pub fn build() -> Result<()> {
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let mut found = installed()?;
    // Notes that were never saved are still in Windows' own version, so it stays within reach.
    let suite = apps::suite(kit::sibling);
    if found.iter().any(|app| app.path == apps::NOTEPAD) && apps::own_version(apps::NOTEPAD).is_some() {
        found.push(App { name: "Windows Notepad".into(), path: apps::shell_path(apps::NOTEPAD), runs: 0 });
    }
    let runs = launch_counts();
    for app in &mut found {
        app.runs += runs.iter().filter(|(name, _)| same_app(name, app)).map(|(_, n)| n).sum::<u32>();
    }
    join(&mut found, &suite);
    apps::pin_new(&suite);
    for (path, _) in apps::pins() {
        let is_file = path.contains(":\\") && std::path::Path::new(&path).exists();
        if is_file && !found.iter().any(|a| a.path == path) {
            found.push(App { name: file_name(&path), path, runs: 0 });
        }
    }
    found.sort_by(|a, b| b.runs.cmp(&a.runs).then_with(|| is_guid(&a.path).cmp(&is_guid(&b.path))));
    let mut seen: std::collections::HashSet<String> = suite.iter().map(|(app, _)| app.name.to_lowercase()).collect();
    found.retain(|a| own_file(&suite, &a.path).is_some() || seen.insert(a.name.to_lowercase()));

    let mut header = Vec::new();
    let mut icons = Vec::with_capacity(found.len() * ICON * ICON * 4);
    let mut count = 0u32;
    for app in &found {
        let source = own_file(&suite, &app.path).map_or_else(|| apps::shell_path(&app.path), String::from);
        let Some(icon) = kit::icon::load(&source, 256) else { continue };
        for text in [&app.name, &app.path] {
            header.extend((text.len() as u16).to_le_bytes());
            header.extend(text.as_bytes());
        }
        header.extend(app.runs.to_le_bytes());
        icons.extend(kit::icon::normalise(&icon, ICON).px.iter().flat_map(|p| p.to_le_bytes()));
        count += 1;
    }
    write(count, &header, &icons).map_err(|e| Error::new(HRESULT(-1), e.to_string()))
}

/// Writes beside the old index and swaps it in, so a reader never sees half a file.
fn write(count: u32, header: &[u8], icons: &[u8]) -> std::io::Result<()> {
    let (path, fresh) = (apps::file("apps.idx"), apps::file("apps.new"));
    let mut file = std::fs::File::create(&fresh)?;
    file.write_all(apps::MAGIC)?;
    file.write_all(&count.to_le_bytes())?;
    file.write_all(&(header.len() as u32).to_le_bytes())?;
    file.write_all(header)?;
    file.write_all(icons)?;
    drop(file);
    std::fs::rename(fresh, path)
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
            if wanted(&name, &path) {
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
        other => other[..1].to_uppercase() + &other[1..],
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
    fn counts_match_shortcuts_and_ids() {
        let app = App { name: "Discord".into(), path: "com.squirrel.Discord.Discord".into(), runs: 0 };
        assert_eq!(rot13("Qvfpbeq.yax"), "Discord.lnk");
        assert!(same_app(r"{A77F5D77}\Discord.lnk", &app));
        assert!(same_app("com.squirrel.discord.discord", &app));
        assert!(!same_app(r"{A77F5D77}\Discord Canary.lnk", &app));
    }
}
