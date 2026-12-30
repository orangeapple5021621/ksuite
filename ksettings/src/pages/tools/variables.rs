//! Names and values that every program can read, instead of the window "Environment variables".

use super::{ask, List};
use crate::rows::{Group, Row};
use kit::registry::{self, MACHINE, USER};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::System::Registry::*;

const OWN: &str = "Environment";
const ALL: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment";
/// Windows doesn't start without these.
const NEEDED: [&str; 7] = ["comspec", "path", "pathext", "psmodulepath", "windir", "temp", "tmp"];
/// Names with these words hold something that nobody else should see, not even over a shared screen.
const HIDDEN: [&str; 8] = ["key", "token", "secret", "password", "passwd", "credential", "auth", "private"];

static LIST: List = List::new();
/// A new one that is being put together: its name, its value, and whether everybody gets it.
static DRAFT: Mutex<(String, String, bool)> = Mutex::new((String::new(), String::new(), false));

pub fn read() -> Vec<Group> {
    vec![
        Group::new("", vec![LIST.search("Name or value")]),
        Group::new("Yours", rows(false)),
        Group::new("For everybody on this PC", rows(true)),
        Group::new("A new one", draft()),
    ]
}

fn rows(is_all: bool) -> Vec<Row> {
    let (root, key) = if is_all { (MACHINE, ALL) } else { (USER, OWN) };
    let mut names = registry::values(root, key);
    names.sort_by_key(|name| name.to_lowercase());
    names.into_iter().filter_map(|name| Some((unsafe { value_of(root, key, &name) }.ok()?, name))).filter(|(value, name)| LIST.fits(&if is_hidden(name) { name.clone() } else { format!("{name} {value}") })).flat_map(|(value, name)| one(is_all, name, value)).collect()
}

fn one(is_all: bool, name: String, value: String) -> Vec<Row> {
    let shown = if is_hidden(&name) { "Hidden, because it looks like a password or a key".to_string() } else { value.clone() };
    LIST.entry(&format!("{is_all} {name}"), "\u{E943}", name.clone(), shown, || {
        let mut rows = Vec::new();
        let is_list = value.contains(';');
        let parts: Vec<String> = value.split(';').filter(|part| !part.is_empty()).map(String::from).collect();
        if is_hidden(&name) {
            let name = name.clone();
            rows.push(Row::secret("", "New value", "Type it here", move |text| if !text.is_empty() { set(is_all, &name, text) }));
        } else if is_list {
            // One place at a time, which is easier to read and to get right.
            for (i, part) in parts.iter().enumerate() {
                let (name, parts) = (name.clone(), parts.clone());
                rows.push(Row::field("", format!("{}", i + 1), part.clone(), "Empty takes it out", move |text| {
                    let mut parts = parts.clone();
                    parts[i] = text.trim().into();
                    set(is_all, &name, &joined(&parts));
                }));
            }
            let (name, parts) = (name.clone(), parts.clone());
            rows.push(Row::field("\u{E710}", "One more", "", "A folder, for example", move |text| {
                let parts: Vec<String> = parts.iter().cloned().chain([text.trim().to_string()]).collect();
                set(is_all, &name, &joined(&parts));
            }));
        } else {
            let name = name.clone();
            rows.push(Row::field("", "Value", value.clone(), "What programs are told", move |text| set(is_all, &name, text)));
        }
        if !(is_all && is_needed(&name)) {
            let name = name.clone();
            rows.push(Row::careful("", "Remove it for good", "Remove", move || set(is_all, &name, "")));
        }
        rows
    })
}

fn joined(parts: &[String]) -> String {
    let parts: Vec<&str> = parts.iter().map(String::as_str).filter(|part| !part.is_empty()).collect();
    // The mark at the end keeps a list with a single place a list.
    if parts.is_empty() { String::new() } else { format!("{};", parts.join(";")) }
}

fn draft() -> Vec<Row> {
    let (name, value, is_all) = DRAFT.lock().unwrap().clone();
    let mut rows = vec![
        Row::field("\u{E710}", "Name", name.clone(), "What it is called", |text| DRAFT.lock().unwrap().0 = text.trim().into()),
        Row::field("\u{E70F}", "Value", value.clone(), "What programs are told", |text| DRAFT.lock().unwrap().1 = text.into()),
        Row::switch("\u{E716}", "For everybody on this PC", is_all, |on| DRAFT.lock().unwrap().2 = on),
    ];
    if is_name(&name) && !value.is_empty() {
        rows.push(Row::button("\u{E73E}", "All set", "Add", move || {
            set(is_all, &name, &value);
            *DRAFT.lock().unwrap() = Default::default();
        }));
    }
    rows
}

fn is_hidden(name: &str) -> bool {
    let name = name.to_lowercase();
    HIDDEN.iter().any(|word| name.contains(word))
}

fn is_needed(name: &str) -> bool {
    NEEDED.contains(&name.to_lowercase().as_str())
}

fn is_name(name: &str) -> bool {
    (1..=200).contains(&name.len()) && !name.contains(['=', '\0']) && !name.starts_with(' ')
}

/// No value removes it.
fn set(is_all: bool, name: &str, value: &str) {
    if is_all {
        ask(&["variable", name, value]);
    } else if is_name(name) && unsafe { write(HKEY_CURRENT_USER, OWN, name, value) }.is_ok() {
        crate::announce(w!("Environment"));
    }
}

/// This runs with administrator rights.
pub fn set_for_all(name: &str, value: &str) -> bool {
    let may = is_name(name) && !(value.is_empty() && is_needed(name));
    let done = may && unsafe { write(HKEY_LOCAL_MACHINE, ALL, name, value) }.is_ok();
    if done {
        crate::announce(w!("Environment"));
    }
    done
}

/// As it is written there, without filling in what stands between `%`.
unsafe fn value_of(root: HKEY, key: &str, name: &str) -> Result<String> {
    let (key, name, how) = (HSTRING::from(key), HSTRING::from(name), RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND);
    let mut size = 0;
    RegGetValueW(root, &key, &name, how, None, None, Some(&mut size)).ok()?;
    let mut units = vec![0u16; size as usize / 2 + 1];
    size = size_of_val(units.as_slice()) as u32;
    RegGetValueW(root, &key, &name, how, None, Some(units.as_mut_ptr().cast()), Some(&mut size)).ok()?;
    Ok(String::from_utf16_lossy(&units[..size as usize / 2]).trim_end_matches('\0').to_string())
}

/// Keeps the kind that it had: one kind has other variables in it, which Windows fills in.
unsafe fn write(root: HKEY, key: &str, name: &str, value: &str) -> Result<()> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    if value.is_empty() {
        return RegDeleteKeyValueW(root, &key, &name).ok();
    }
    let mut kind = REG_NONE;
    let known = RegGetValueW(root, &key, &name, RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND, Some(&mut kind), None, None).is_ok();
    if value.contains('%') {
        kind = REG_EXPAND_SZ;
    } else if !known {
        kind = REG_SZ;
    }
    let units: Vec<u16> = value.encode_utf16().chain([0]).collect();
    RegSetKeyValueW(root, &key, &name, kind.0, Some(units.as_ptr().cast()), size_of_val(units.as_slice()) as u32).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_keep_their_kind() {
        const KEY: &str = r"Software\ksuite\test variables";
        let kind = |name: &str| unsafe {
            let mut kind = REG_NONE;
            RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(KEY), &HSTRING::from(name), RRF_RT_ANY | RRF_NOEXPAND, Some(&mut kind), None, None).ok().map(|()| kind)
        };
        unsafe {
            write(HKEY_CURRENT_USER, KEY, "A", "one").unwrap();
            write(HKEY_CURRENT_USER, KEY, "B", r"%USERPROFILE%\x").unwrap();
            assert!(kind("A") == Ok(REG_SZ) && kind("B") == Ok(REG_EXPAND_SZ));
            assert_eq!(value_of(HKEY_CURRENT_USER, KEY, "B").unwrap(), r"%USERPROFILE%\x");
            write(HKEY_CURRENT_USER, KEY, "B", "plain").unwrap();
            assert!(kind("B") == Ok(REG_EXPAND_SZ));
            write(HKEY_CURRENT_USER, KEY, "A", "").unwrap();
            assert!(kind("A").is_err());
            let long = "x;".repeat(3000);
            write(HKEY_CURRENT_USER, KEY, "C", &long).unwrap();
            assert_eq!(value_of(HKEY_CURRENT_USER, KEY, "C").unwrap(), long);
            RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(KEY)).ok().unwrap();
        }
    }

    #[test]
    fn lists_stay_lists_and_windows_keeps_what_it_needs() {
        assert_eq!(joined(&["a".into(), "".into(), "b".into()]), "a;b;");
        assert_eq!((joined(&["a".into()]), joined(&["".into()])), ("a;".into(), String::new()));
        assert!(!set_for_all("Path", "") && !set_for_all("a=b", "c") && !set_for_all("", "c"));
        assert!(!rows(true).is_empty() && is_hidden("SOME_API_KEY") && is_hidden("GithubToken") && !is_hidden("Path"));
    }
}
