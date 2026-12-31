//! How older programs and parts of Windows go into the internet, instead of the Control Panel's "Internet Options".

use super::{complain, List};
use crate::pages::Page;
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, USER};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use windows::core::*;
use windows::Win32::Networking::WinInet::*;
use windows::Win32::System::Com::Urlmon::*;
use windows::Win32::System::Com::{CoTaskMemFree, IServiceProvider};

const SETTINGS: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
const PROTOCOLS: &str = "SecureProtocols";
/// What Windows 11 uses where nothing is set: TLS 1.2 and 1.3.
const USUAL: u32 = 0x2800;
const KINDS: [(&str, u32, &str); 4] = [
    ("TLS 1.3", 0x2000, "The newest and safest"),
    ("TLS 1.2", 0x800, "Most servers use it"),
    ("TLS 1.1", 0x200, "Old and unsafe. Only for servers that know nothing newer"),
    ("TLS 1.0", 0x80, "Old and unsafe. Only for servers that know nothing newer"),
];
/// Title, note, name of the value, and whether it is on where nothing is set.
const CHECKS: [(&str, &str, &str, bool); 4] = [
    ("Ask whether a certificate was called back", "Takes a moment longer", "CertificateRevocation", true),
    ("Warn if a certificate belongs to another site", "", "WarnonBadCertRecving", true),
    ("Warn when a page changes from safe to unsafe", "", "WarnonZoneCrossing", false),
    ("Keep nothing of encrypted pages on the drive", "", "DisableCachingOfSSLPages", false),
];
const ZONES: [(u32, &str, &str); 4] = [
    (3, "Internet", "Everything that is not in one of the others"),
    (1, "Own network", "PCs and servers next to this one"),
    (2, "Trusted sites", "Sites that you have named below"),
    (4, "Blocked sites", "Sites that may do almost nothing"),
];
const LEVELS: [(&str, URLTEMPLATE); 5] = [
    ("Low", URLTEMPLATE_LOW), ("Below medium", URLTEMPLATE_MEDLOW), ("Medium", URLTEMPLATE_MEDIUM), ("Above medium", URLTEMPLATE_MEDHIGH), ("High", URLTEMPLATE_HIGH),
];
const TRUSTED: u32 = 2;
const BLOCKED: u32 = 4;

static LIST: List = List::new();
/// How much was thrown away last.
static CLEARED: AtomicU64 = AtomicU64::new(0);

pub fn read() -> Vec<Group> {
    let mut groups = vec![
        Group::new("", vec![Row::value("\u{E946}", "For programs that use Windows' own way into the internet", "").note("Older programs, Office and parts of Windows go by this. Browsers have settings of their own")]),
        Group::new("Encryption", protocols()),
        Group::new("Safety", CHECKS.map(check).to_vec()),
        Group::new("What sites may do", ZONES.iter().filter_map(zone).collect()),
    ];
    for (id, title) in [(TRUSTED, "Trusted sites"), (BLOCKED, "Blocked sites")] {
        groups.push(Group::new(title, sites(id)));
    }
    groups.push(Group::new("Kept on this PC", vec![saved()]));
    groups.push(Group::new("Elsewhere", vec![
        Row::lead("\u{E968}", "Proxy", Page::Network, "Send everything through a proxy"),
        Row::inside("\u{EB95}", "Certificates", Page::Certificates),
        Row::lead("\u{E8FB}", "The program that opens sites", Page::Apps, "Websites"),
    ]));
    groups
}

fn protocols() -> Vec<Row> {
    let now = number(USER, SETTINGS, PROTOCOLS).unwrap_or(USUAL);
    KINDS.iter().map(|(name, bit, note)| Row::switch("\u{E72E}", *name, now & bit != 0, move |on| {
        let next = if on { now | bit } else { now & !bit };
        if KINDS.iter().all(|(_, bit, _)| next & bit == 0) {
            return complain("One of them has to stay on");
        }
        set_number(SETTINGS, PROTOCOLS, next);
        tell();
    }).note(*note)).collect()
}

fn check((title, note, name, usual): (&'static str, &'static str, &'static str, bool)) -> Row {
    let is_on = number(USER, SETTINGS, name).map_or(usual, |value| value != 0);
    Row::switch("\u{EA18}", title, is_on, move |on| {
        set_number(SETTINGS, name, on as u32);
        tell();
    }).note(note)
}

/// Programs that run already look at the settings again.
fn tell() {
    let _ = unsafe { InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0) };
    let _ = unsafe { InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0) };
}

fn zones() -> Result<IInternetZoneManager> {
    let mut zones = None;
    unsafe { CoInternetCreateZoneManager(None::<&IServiceProvider>, &mut zones, 0)? };
    zones.ok_or_else(Error::empty)
}

fn security() -> Result<IInternetSecurityManager> {
    let mut security = None;
    unsafe { CoInternetCreateSecurityManager(None::<&IServiceProvider>, &mut security, 0)? };
    security.ok_or_else(Error::empty)
}

fn zone((id, name, note): &(u32, &'static str, &'static str)) -> Option<Row> {
    let mut about = ZONEATTRIBUTES { cbSize: size_of::<ZONEATTRIBUTES>() as u32, ..Default::default() };
    unsafe { zones().ok()?.GetZoneAttributes(*id, &mut about) }.ok()?;
    let known = LEVELS.iter().position(|(_, level)| level.0 as u32 == about.dwTemplateCurrentLevel);
    let mut names: Vec<String> = LEVELS.map(|(name, _)| name.to_string()).to_vec();
    names.extend(known.is_none().then(|| "Something of its own".to_string()));
    let id = *id;
    Some(Row::pick("\u{E774}", *name, names, known.unwrap_or(LEVELS.len()), move |i| if let Some((_, level)) = LEVELS.get(i) {
        if set_level(id, *level).is_err() {
            complain("Windows did not take that");
        }
    }).note(*note))
}

fn set_level(id: u32, level: URLTEMPLATE) -> Result<()> {
    let zones = zones()?;
    let mut about = ZONEATTRIBUTES { cbSize: size_of::<ZONEATTRIBUTES>() as u32, ..Default::default() };
    unsafe {
        zones.CopyTemplatePoliciesToZone(level.0 as u32, id, 0)?;
        zones.GetZoneAttributes(id, &mut about)?;
        about.dwTemplateCurrentLevel = level.0 as u32;
        zones.SetZoneAttributes(id, &about)
    }
}

fn sites(id: u32) -> Vec<Row> {
    let mut rows: Vec<Row> = in_zone(id).unwrap_or_default().into_iter().flat_map(|site| {
        let gone = site.clone();
        LIST.entry(&format!("{id} {site}"), "\u{E774}", site, "", move || vec![Row::careful("", "Take it off the list", "Remove", move || if sort(id, &gone, false).is_err() {
            complain("Windows did not take that");
        })])
    }).collect();
    rows.push(Row::field("\u{E710}", "One more", "", "https://example.com", move |site| {
        if !site.is_empty() && sort(id, &address(site), true).is_err() {
            complain("That is no address, or it is in the other list");
        }
    }).note(if id == TRUSTED { "They may do more, so only add what you know" } else { "" }));
    rows
}

/// Without a kind of connection, the encrypted one is meant.
fn address(site: &str) -> String {
    let site = site.trim().trim_end_matches('/');
    if site.contains("://") { site.into() } else { format!("https://{site}") }
}

fn in_zone(id: u32) -> Result<Vec<String>> {
    unsafe {
        let (mut names, mut all) = (None, Vec::new());
        security()?.GetZoneMappings(id, &mut names, 0)?;
        let names = names.ok_or_else(Error::empty)?;
        loop {
            let (mut next, mut count) = ([PWSTR::null()], 0);
            let _ = names.Next(&mut next, Some(&mut count));
            if count == 0 {
                all.sort();
                return Ok(all);
            }
            all.push(next[0].to_string().unwrap_or_default());
            CoTaskMemFree(Some(next[0].0.cast()));
        }
    }
}

fn sort(id: u32, site: &str, is_in: bool) -> Result<()> {
    unsafe { security()?.SetZoneMapping(id, &HSTRING::from(site), if is_in { SZM_CREATE } else { SZM_DELETE }.0 as u32) }
}

/// Runs through everything that Windows keeps of the internet for this user.
fn kept(mut each: impl FnMut(&INTERNET_CACHE_ENTRY_INFOW)) {
    unsafe {
        let mut buffer = vec![0u64; 4096];
        let mut size = size_of_val(buffer.as_slice()) as u32;
        let Ok(search) = FindFirstUrlCacheEntryW(None, Some(buffer.as_mut_ptr().cast()), &mut size) else { return };
        loop {
            each(&*buffer.as_ptr().cast());
            size = size_of_val(buffer.as_slice()) as u32;
            while let Err(problem) = FindNextUrlCacheEntryW(search, Some(buffer.as_mut_ptr().cast()), &mut size) {
                if problem.code() != windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER.to_hresult() {
                    let _ = FindCloseUrlCache(search);
                    return;
                }
                buffer.resize(size as usize / 8 + 1, 0);
            }
        }
    }
}

fn saved() -> Row {
    let (mut count, mut bytes) = (0u64, 0u64);
    kept(|entry| {
        count += 1;
        bytes += (entry.dwSizeHigh as u64) << 32 | entry.dwSizeLow as u64;
    });
    let cleared = CLEARED.load(Relaxed);
    let row = Row::careful("\u{E74D}", "Saved files, cookies and visited pages", "Delete", || CLEARED.store(clear(), Relaxed));
    match (count, cleared) {
        (0, 0) => Row::value("\u{E74D}", "Saved files, cookies and visited pages", "Nothing"),
        (_, 0) => row.note(format!("{count} entries, {}", super::disks::size(bytes))),
        _ => row.note(format!("{cleared} deleted. {count} are left, because a program uses them or they are new")),
    }
}

/// Deletes all of it and returns how many there were.
fn clear() -> u64 {
    let mut names = Vec::new();
    kept(|entry| names.push(unsafe { entry.lpszSourceUrlName.to_hstring() }));
    names.iter().filter(|name| unsafe { DeleteUrlCacheEntryW(*name) }.is_ok()).count() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_is_made_whole() {
        assert_eq!((address("example.com/"), address(" http://a.b ")), ("https://example.com".into(), "http://a.b".into()));
    }

    #[test]
    fn zones_have_levels() {
        crate::worker::prepare();
        assert_eq!(ZONES.iter().filter_map(zone).count(), 4);
        assert!(in_zone(TRUSTED).is_ok() && in_zone(BLOCKED).is_ok());
    }

    /// Changes what this user has set, and puts it back.
    #[test]
    #[ignore = "only for a test PC"]
    fn a_site_goes_into_a_list_and_out_again() {
        crate::worker::prepare();
        let site = "https://ksuite-test.example";
        sort(TRUSTED, site, true).unwrap();
        assert!(in_zone(TRUSTED).unwrap().iter().any(|known| known.contains("ksuite-test.example")));
        sort(TRUSTED, site, false).unwrap();
        assert!(!in_zone(TRUSTED).unwrap().iter().any(|known| known.contains("ksuite-test.example")));
        set_level(TRUSTED, URLTEMPLATE_HIGH).unwrap();
        assert!(zone(&ZONES[2]).is_some_and(|row| matches!(row.control, crate::rows::Control::Pick { chosen: 4, .. })));
        set_level(TRUSTED, URLTEMPLATE_MEDIUM).unwrap();
        clear();
        let mut left = 0;
        kept(|_| left += 1);
        println!("{left} entries are left");
    }
}
