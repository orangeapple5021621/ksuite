//! Where the rules come from, and how they become the file that pages look things up in.

use adblock::lists::{FilterFormat, FilterSet, ParseOptions};
use adblock::resources::PermissionMask;
use adblock::Engine;
use std::path::Path;
use std::time::{Duration, SystemTime};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

enum Shape {
    Rules,
    /// Rules that may also use scripts with more power, from the people who write those scripts.
    Trusted,
    Hosts,
    /// Names of sites that spread harm. Nobody should open those at all.
    Harm,
}

/// A name for the file, the address and what is in it.
const LISTS: [(&str, &str, Shape); 14] = [
    ("ublock", "https://ublockorigin.github.io/uAssets/filters/filters.min.txt", Shape::Trusted),
    ("quick fixes", "https://ublockorigin.github.io/uAssets/filters/quick-fixes.min.txt", Shape::Trusted),
    ("privacy", "https://ublockorigin.github.io/uAssets/filters/privacy.min.txt", Shape::Trusted),
    ("badware", "https://ublockorigin.github.io/uAssets/filters/badware.min.txt", Shape::Trusted),
    ("unbreak", "https://ublockorigin.github.io/uAssets/filters/unbreak.min.txt", Shape::Trusted),
    ("easylist", "https://ublockorigin.github.io/uAssets/thirdparties/easylist.txt", Shape::Rules),
    ("easyprivacy", "https://ublockorigin.github.io/uAssets/thirdparties/easyprivacy.txt", Shape::Rules),
    ("cookie questions", "https://ublockorigin.github.io/uAssets/thirdparties/easylist-cookies.txt", Shape::Rules),
    ("cookie answers", "https://ublockorigin.github.io/uAssets/filters/annoyances-cookies.txt", Shape::Trusted),
    ("addresses", "https://filters.adtidy.org/extension/ublock/filters/17.txt", Shape::Rules),
    ("servers", "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=hosts&showintro=0&mimetype=plaintext", Shape::Hosts),
    ("engine", "https://raw.githubusercontent.com/brave/adblock-lists/master/brave-unbreak.txt", Shape::Rules),
    ("malware", "https://malware-filter.gitlab.io/malware-filter/urlhaus-filter-domains-online.txt", Shape::Harm),
    ("phishing", "https://malware-filter.gitlab.io/malware-filter/phishing-filter-domains.txt", Shape::Harm),
];

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Fetches the lists that are older than a day and turns them into new rules. Without a connection the
/// old ones stay. Returns whether there are new rules.
pub fn update(folder: &Path) -> bool {
    let kept = folder.join("lists");
    let _ = std::fs::create_dir_all(&kept);
    let old = |file: &Path| std::fs::metadata(file).and_then(|data| data.modified()).ok().and_then(|at| SystemTime::now().duration_since(at).ok()).is_none_or(|age| age > DAY);
    let fetched = std::thread::scope(|scope| {
        let fetch = |(name, address, _): &(&str, &'static str, Shape)| {
            let (file, address) = (kept.join(format!("{name}.txt")), *address);
            scope.spawn(move || old(&file) && download(address).is_some_and(|text| std::fs::write(&file, text).is_ok()))
        };
        let all: Vec<_> = LISTS.iter().map(fetch).collect();
        all.into_iter().map(|one| one.join().unwrap_or(false)).fold(false, |any, new| any | new)
    });
    (fetched || crate::newest(folder).is_none()) && build(&kept).is_some_and(|rules| crate::save(folder, &rules).is_ok())
}

fn build(lists: &Path) -> Option<Vec<u8>> {
    let mut rules = FilterSet::new(false);
    let mut any = false;
    for (name, _, shape) in &LISTS {
        let Ok(text) = std::fs::read_to_string(lists.join(format!("{name}.txt"))) else { continue };
        any = true;
        let (text, format, power) = match shape {
            Shape::Rules => (for_us(&text), FilterFormat::Standard, 0),
            Shape::Trusted => (for_us(&text), FilterFormat::Standard, 1),
            Shape::Hosts => (text, FilterFormat::Hosts, 0),
            Shape::Harm => (harm(&text), FilterFormat::Standard, 0),
        };
        rules.add_filter_list(text, ParseOptions { format, permissions: PermissionMask::from_bits(power), ..Default::default() });
    }
    any.then(|| Engine::new_with_filter_set(rules).serialize())
}

fn harm(names: &str) -> String {
    names.lines().filter(|name| !name.starts_with(['#', '!'])).map(|name| format!("||{name}^$all\n")).collect()
}

/// Leaves out what is meant for other browsers.
fn for_us(text: &str) -> String {
    const OURS: [&str; 4] = ["env_chromium", "ext_ublock", "cap_user_stylesheet", "true"];
    fn holds(condition: &str) -> bool {
        let condition = condition.trim();
        let inner = condition.strip_prefix('(').and_then(|rest| rest.strip_suffix(')')).filter(|inner| !inner.contains(['(', ')']));
        if let Some(inner) = inner {
            holds(inner)
        } else if let Some((one, other)) = condition.split_once("||") {
            holds(one) || holds(other)
        } else if let Some((one, other)) = condition.split_once("&&") {
            holds(one) && holds(other)
        } else if let Some(not) = condition.strip_prefix('!') {
            !holds(not)
        } else {
            OURS.contains(&condition)
        }
    }
    let (mut kept, mut inside) = (String::with_capacity(text.len()), Vec::new());
    for line in text.lines() {
        if let Some(condition) = line.strip_prefix("!#if ") {
            inside.push(holds(condition));
        } else if line.starts_with("!#else") {
            if let Some(last) = inside.last_mut() {
                *last = !*last;
            }
        } else if line.starts_with("!#endif") {
            inside.pop();
        } else if inside.iter().all(|holds| *holds) {
            kept += line;
            kept.push('\n');
        }
    }
    kept
}

/// A plain request that says nothing about who asks.
fn download(address: &str) -> Option<Vec<u8>> {
    let rest = address.strip_prefix("https://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    unsafe {
        let session = handle(WinHttpOpen(w!("Mozilla/5.0"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(*session, 10_000, 10_000, 10_000, 30_000).ok()?;
        let packed = (WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE).to_le_bytes();
        let _ = WinHttpSetOption(Some(*session), WINHTTP_OPTION_DECOMPRESSION, Some(&packed));
        let server = handle(WinHttpConnect(*session, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let request = handle(WinHttpOpenRequest(*server, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(*request, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(*request, std::ptr::null_mut()).ok()?;
        let (mut status, mut size) = (0u32, 4);
        WinHttpQueryHeaders(*request, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some((&raw mut status).cast()), &mut size, std::ptr::null_mut()).ok()?;
        let (mut text, mut part) = (Vec::new(), vec![0u8; 1 << 16]);
        loop {
            let mut read = 0;
            WinHttpReadData(*request, part.as_mut_ptr().cast(), part.len() as u32, &mut read).ok()?;
            if read == 0 {
                break;
            }
            text.extend_from_slice(&part[..read as usize]);
        }
        // Some hotspots answer everything with a page of their own.
        (status == 200 && !text.starts_with(b"<")).then_some(text)
    }
}

struct Handle(*mut core::ffi::c_void);

impl std::ops::Deref for Handle {
    type Target = *mut core::ffi::c_void;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn handle(from: *mut core::ffi::c_void) -> Option<Handle> {
    (!from.is_null()).then_some(Handle(from))
}
