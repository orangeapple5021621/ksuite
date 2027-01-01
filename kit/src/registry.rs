//! Reading and writing single registry values.

use windows::core::*;
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::*;

pub const USER: HKEY = HKEY_CURRENT_USER;
/// Kinds of files and what opens them, for this user and for all.
pub const CLASSES: HKEY = HKEY_CLASSES_ROOT;
pub const MACHINE: HKEY = HKEY_LOCAL_MACHINE;

pub fn number(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4);
    let into = Some(&mut value as *mut u32 as *mut _);
    let status = unsafe { RegGetValueW(root, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_DWORD, None, into, Some(&mut size)) };
    (status == ERROR_SUCCESS).then_some(value)
}

/// A text that has something in it.
pub fn text(root: HKEY, key: &str, name: &str) -> Option<String> {
    string(root, key, name).map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
}

pub fn string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let mut units = vec![0u16; 512];
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let (mut size, mut status);
    loop {
        size = units.len() as u32 * 2;
        status = unsafe { RegGetValueW(root, &key, &name, RRF_RT_REG_SZ, None, Some(units.as_mut_ptr() as *mut _), Some(&mut size)) };
        if status != ERROR_MORE_DATA || units.len() > 1 << 20 {
            break;
        }
        units.resize((size as usize / 2 + 1).max(units.len() * 2), 0);
    }
    let text = &units[..(size as usize / 2).min(units.len())];
    // Rests of the text from before its variables were filled in may follow the end.
    let text = text.split(|unit| *unit == 0).next().unwrap_or_default();
    (status == ERROR_SUCCESS).then(|| String::from_utf16_lossy(text))
}

pub fn set_number(key: &str, name: &str, value: u32) {
    set(key, name, REG_DWORD, &value.to_le_bytes());
}

pub fn set_text(key: &str, name: &str, value: &str) {
    let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
    set(key, name, REG_SZ, &bytes);
}

/// Programs that want to start with Windows open this key without making it first.
const STAYS: &str = r"CurrentVersion\Run";

/// Removes a value, and the keys above it that are left with nothing in them.
pub fn forget(key: &str, name: &str) {
    let _ = unsafe { RegDeleteKeyValueW(USER, &HSTRING::from(key), &HSTRING::from(name)) };
    let mut key = key;
    // This refuses keys that hold other keys, so only values need a look.
    while !key.ends_with(STAYS) && is_bare(key) && unsafe { RegDeleteKeyW(USER, &HSTRING::from(key)) }.is_ok() {
        let Some((above, _)) = key.rsplit_once('\\') else { break };
        key = above;
    }
}

fn is_bare(key: &str) -> bool {
    let mut open = HKEY::default();
    unsafe {
        if RegOpenKeyExW(USER, &HSTRING::from(key), None, KEY_READ, &mut open).is_err() {
            return false;
        }
        let (mut keys, mut values) = (1, 1);
        let _ = RegQueryInfoKeyW(open, None, None, None, Some(&mut keys), None, None, Some(&mut values), None, None, None, None);
        let _ = RegCloseKey(open);
        keys == 0 && values == 0
    }
}

fn set(key: &str, name: &str, kind: REG_VALUE_TYPE, bytes: &[u8]) {
    let data = Some(bytes.as_ptr() as *const _);
    let _ = unsafe { RegSetKeyValueW(USER, &HSTRING::from(key), &HSTRING::from(name), kind.0, data, bytes.len() as u32) };
}

pub fn has(root: HKEY, key: &str) -> bool {
    let mut open = HKEY::default();
    unsafe { RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut open).is_ok() && RegCloseKey(open).is_ok() }
}

pub fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    names(root, key, |open, i, name, length| unsafe { RegEnumKeyExW(open, i, Some(name), length, None, None, None, None) })
}

/// The names of the values in a key.
pub fn values(root: HKEY, key: &str) -> Vec<String> {
    names(root, key, |open, i, name, length| unsafe { RegEnumValueW(open, i, Some(name), length, None, None, None, None) })
}

fn names(root: HKEY, key: &str, next: impl Fn(HKEY, u32, PWSTR, &mut u32) -> WIN32_ERROR) -> Vec<String> {
    let (mut found, mut open) = (Vec::new(), HKEY::default());
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut open).is_err() {
            return found;
        }
        for i in 0.. {
            let (mut name, mut length) = ([0u16; 1024], 1024);
            if next(open, i, PWSTR(name.as_mut_ptr()), &mut length).is_err() {
                break;
            }
            found.push(String::from_utf16_lossy(&name[..length as usize]));
        }
        let _ = RegCloseKey(open);
    }
    found
}

/// A value that is neither a number nor a text.
pub fn bytes(root: HKEY, key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name, mut size) = (HSTRING::from(key), HSTRING::from(name), 0);
    unsafe {
        RegGetValueW(root, &key, &name, RRF_RT_ANY, None, None, Some(&mut size)).ok().ok()?;
        let mut data = vec![0u8; size as usize];
        RegGetValueW(root, &key, &name, RRF_RT_ANY, None, Some(data.as_mut_ptr().cast()), Some(&mut size)).ok().ok()?;
        data.truncate(size as usize);
        Some(data)
    }
}

/// The lines of a value that holds several texts.
pub fn lines(root: HKEY, key: &str, name: &str) -> Vec<String> {
    let bytes = bytes(root, key, name).unwrap_or_default();
    let units: Vec<u16> = bytes.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
    units.split(|unit| *unit == 0).filter(|line| !line.is_empty()).map(String::from_utf16_lossy).collect()
}

pub fn set_bytes(key: &str, name: &str, value: &[u8]) {
    set(key, name, REG_BINARY, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_are_filled_in_and_nothing_follows() {
        let key = format!(r"Software\ksuite test {}", std::process::id());
        let bytes: Vec<u8> = r"%SystemRoot%\Cursors\arrow.cur".encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        set(&key, "short", REG_EXPAND_SZ, &bytes);
        let long = "words ".repeat(400);
        set_text(&key, "long", &long);
        let read = |name| string(USER, &key, name).unwrap();
        assert!(read("short").to_lowercase().ends_with(r"windows\cursors\arrow.cur"), "{}", read("short"));
        assert_eq!(read("long"), long);
        forget(&key, "short");
        forget(&key, "long");
        assert_eq!(string(USER, &key, "long"), None);
    }

    #[test]
    fn what_windows_needs_stays() {
        let above = format!(r"Software\ksuite stays {}", std::process::id());
        let key = format!(r"{above}\{STAYS}");
        set_text(&key, "one", "words");
        forget(&key, "one");
        assert!(is_bare(&key));
        unsafe { RegDeleteTreeW(USER, &HSTRING::from(above.as_str())) }.ok().unwrap();
    }
}
