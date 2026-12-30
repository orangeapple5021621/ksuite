//! Changes to the registry in the words of a `.reg` file: reading and writing them, carrying them out, and what takes
//! them back. Everything that changes the registry by hand goes this way, so all of it can be undone.

use std::fmt::Write;
use windows::core::*;
use windows::Win32::Foundation::{CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, HANDLE, HLOCAL};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

const HEAD: &str = "Windows Registry Editor Version 5.00";
const OLD_HEAD: &str = "REGEDIT4";
/// More than this is not kept for taking a change back.
const MOST: usize = 32 << 20;

pub const ROOTS: [(&str, &str, HKEY); 5] = [
    ("HKEY_CURRENT_USER", "HKCU", HKEY_CURRENT_USER),
    ("HKEY_LOCAL_MACHINE", "HKLM", HKEY_LOCAL_MACHINE),
    ("HKEY_CLASSES_ROOT", "HKCR", HKEY_CLASSES_ROOT),
    ("HKEY_USERS", "HKU", HKEY_USERS),
    ("HKEY_CURRENT_CONFIG", "HKCC", HKEY_CURRENT_CONFIG),
];

#[derive(Clone, PartialEq, Debug)]
pub struct Value {
    pub kind: u32,
    pub bytes: Vec<u8>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Step {
    /// The key is there afterwards.
    Key(String),
    KeyGone(String),
    Set(String, String, Value),
    ValueGone(String, String),
}

impl Step {
    pub fn key(&self) -> &str {
        match self {
            Self::Key(key) | Self::KeyGone(key) | Self::Set(key, ..) | Self::ValueGone(key, _) => key,
        }
    }
}

/// `Computer\HKLM\Software\` and all its other spellings as `HKEY_LOCAL_MACHINE\Software`. None if it begins with no root.
pub fn tidy(path: &str) -> Option<String> {
    let path = path.trim().trim_matches('"').trim_start_matches("Computer\\").trim_matches('\\');
    let (root, rest) = path.split_once('\\').unwrap_or((path, ""));
    let (long, ..) = ROOTS.iter().find(|(long, short, _)| root.eq_ignore_ascii_case(long) || root.eq_ignore_ascii_case(short))?;
    let rest: Vec<&str> = rest.split('\\').filter(|part| !part.is_empty()).collect();
    Some(if rest.is_empty() { long.to_string() } else { format!("{long}\\{}", rest.join("\\")) })
}

pub fn root(path: &str) -> Option<(HKEY, &str)> {
    let (root, rest) = path.split_once('\\').unwrap_or((path, ""));
    ROOTS.iter().find(|(long, ..)| *long == root).map(|(.., key)| (*key, rest))
}

/// Whether nobody but this person is affected, which takes no administrator rights.
pub fn is_own(steps: &[Step]) -> bool {
    steps.iter().all(|step| step.key().split('\\').next() == Some(ROOTS[0].0))
}

/// The same steps in the words of somebody else, for whom `HKEY_CURRENT_USER` would be another person.
pub fn by_owner(steps: &[Step]) -> Vec<Step> {
    let Some(id) = own_id() else { return steps.to_vec() };
    let theirs = |key: &str| key.strip_prefix(ROOTS[0].0).map_or_else(|| key.to_string(), |rest| format!(r"HKEY_USERS\{id}{rest}"));
    steps.iter().map(|step| match step {
        Step::Key(key) => Step::Key(theirs(key)),
        Step::KeyGone(key) => Step::KeyGone(theirs(key)),
        Step::Set(key, name, value) => Step::Set(theirs(key), name.clone(), value.clone()),
        Step::ValueGone(key, name) => Step::ValueGone(theirs(key), name.clone()),
    }).collect()
}

/// The number that Windows knows this person by.
fn own_id() -> Option<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
        let (mut about, mut size) = ([0u64; 32], 0);
        let known = GetTokenInformation(token, TokenUser, Some(about.as_mut_ptr().cast()), size_of_val(&about) as u32, &mut size);
        let _ = CloseHandle(token);
        known.ok()?;
        let mut words = PWSTR::null();
        ConvertSidToStringSidW((*about.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut words).ok()?;
        let id = words.to_string().ok();
        LocalFree(Some(HLOCAL(words.0.cast())));
        id
    }
}

/// A file as the steps in it. The words around them may be of any version of Windows.
pub fn read(text: &str) -> Option<Vec<Step>> {
    let mut lines = text.trim_start_matches('\u{FEFF}').lines();
    let head = lines.by_ref().map(str::trim).find(|line| !line.is_empty())?;
    let is_old = head == OLD_HEAD;
    if head != HEAD && !is_old {
        return None;
    }
    let (mut steps, mut key, mut open) = (Vec::new(), None::<String>, String::new());
    for line in lines {
        if open.is_empty() && (line.trim().is_empty() || line.trim_start().starts_with(';')) {
            continue;
        }
        // Bytes go on after a stroke at the end of a line, and a text until its quotation mark.
        if let Some(part) = line.trim_end().strip_suffix('\\').filter(|_| !is_in_text(&open)) {
            open.push_str(part.trim());
            continue;
        }
        if is_in_text(&open) { open.push_str("\r\n") }
        open.push_str(line);
        if is_in_text(&open) {
            continue;
        }
        let line = std::mem::take(&mut open).trim().to_string();
        if let Some(path) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            let gone = path.strip_prefix('-');
            let path = tidy(gone.unwrap_or(path))?;
            key = gone.is_none().then(|| path.clone());
            steps.push(if gone.is_some() { Step::KeyGone(path) } else { Step::Key(path) });
            continue;
        }
        let key = key.clone()?;
        let (name, rest) = if let Some(rest) = line.strip_prefix('@') { (String::new(), rest) } else { quoted(&line)? };
        let data = rest.trim_start().strip_prefix('=')?.trim();
        steps.push(if data == "-" { Step::ValueGone(key, name) } else { Step::Set(key, name, value(data, is_old)?) });
    }
    open.is_empty().then_some(steps)
}

/// The text of a value has begun but not ended.
fn is_in_text(line: &str) -> bool {
    let after_name = |line: &str| if let Some(rest) = line.strip_prefix('@') { Some(rest.to_string()) } else { quoted(line).map(|(_, rest)| rest.to_string()) };
    let data = after_name(line.trim_start()).and_then(|rest| Some(rest.trim_start().strip_prefix('=')?.trim_start().to_string()));
    data.is_some_and(|data| data.starts_with('"') && quoted(&data).is_none())
}

/// The words in quotation marks at the start, and what follows them.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut words = String::new();
    let mut letters = text.strip_prefix('"')?.char_indices();
    while let Some((at, letter)) = letters.next() {
        match letter {
            '"' => return Some((words, &text[at + 2..])),
            '\\' => words.push(letters.next()?.1),
            _ => words.push(letter),
        }
    }
    None
}

fn value(data: &str, is_old: bool) -> Option<Value> {
    if data.starts_with('"') {
        let (words, rest) = quoted(data)?;
        return (rest.is_empty() || rest.trim_start().starts_with(';')).then(|| Value { kind: REG_SZ.0, bytes: text_bytes(&words) });
    }
    let (kind, digits) = data.split_once(':')?;
    if kind == "dword" {
        return Some(Value { kind: REG_DWORD.0, bytes: u32::from_str_radix(digits.trim(), 16).ok()?.to_le_bytes().to_vec() });
    }
    let kind = match kind.strip_prefix("hex")? {
        "" => REG_BINARY.0,
        number => u32::from_str_radix(number.strip_prefix('(')?.strip_suffix(')')?, 16).ok()?,
    };
    let bytes: Vec<u8> = digits.split(',').map(str::trim).filter(|two| !two.is_empty()).map(|two| u8::from_str_radix(two, 16).ok()).collect::<Option<_>>()?;
    // Before Windows 2000 the letters in these had one byte each.
    let is_text = [REG_EXPAND_SZ.0, REG_MULTI_SZ.0].contains(&kind);
    Some(Value { kind, bytes: if is_old && is_text { bytes.iter().flat_map(|byte| [*byte, 0]).collect() } else { bytes } })
}

pub fn text_bytes(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

pub fn as_text(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|two| u16::from_le_bytes([two[0], two[1]])).collect();
    let end = units.iter().rposition(|unit| *unit != 0).map_or(0, |last| last + 1);
    String::from_utf16_lossy(&units[..end])
}

pub fn write(steps: &[Step]) -> String {
    let (mut text, mut key) = (format!("{HEAD}\r\n"), "");
    for step in steps {
        if step.key() != key || matches!(step, Step::Key(_) | Step::KeyGone(_)) {
            let gone = if matches!(step, Step::KeyGone(_)) { "-" } else { "" };
            let _ = write!(text, "\r\n[{gone}{}]\r\n", step.key());
            key = if gone.is_empty() { step.key() } else { "" };
        }
        let name = |name: &str| if name.is_empty() { "@".into() } else { in_quotes(name) };
        let _ = match step {
            Step::Set(_, own, value) => write!(text, "{}={}\r\n", name(own), data(value)),
            Step::ValueGone(_, own) => write!(text, "{}=-\r\n", name(own)),
            _ => Ok(()),
        };
    }
    text
}

fn in_quotes(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn data(value: &Value) -> String {
    match (value.kind, value.bytes.as_slice()) {
        (1, bytes) if text_bytes(&as_text(bytes)) == bytes && !as_text(bytes).contains(['\r', '\n']) => in_quotes(&as_text(bytes)),
        (4, &[a, b, c, d]) => format!("dword:{:08x}", u32::from_le_bytes([a, b, c, d])),
        (kind, bytes) => {
            let kind = if kind == REG_BINARY.0 { String::new() } else { format!("({kind:x})") };
            let mut text = format!("hex{kind}:");
            for (i, byte) in bytes.iter().enumerate() {
                let end = if i + 1 == bytes.len() { "" } else if i % 24 == 23 { ",\\\r\n  " } else { "," };
                let _ = write!(text, "{byte:02x}{end}");
            }
            text
        }
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(path: &str, rights: REG_SAM_FLAGS) -> Result<Key> {
    let (root, rest) = root(path).ok_or_else(Error::empty)?;
    let mut key = HKEY::default();
    unsafe { RegOpenKeyExW(root, &HSTRING::from(rest), None, rights, &mut key) }.ok()?;
    Ok(Key(key))
}

/// The path in the letters that the keys themselves have. None if there is no such key.
pub fn spelled(path: &str) -> Option<String> {
    let (top, rest) = root(path)?;
    let (mut own, mut open) = (path[..path.len() - rest.len()].trim_end_matches('\\').to_string(), String::new());
    for part in rest.split('\\').filter(|part| !part.is_empty()) {
        let name = kit::registry::subkeys(top, &open).into_iter().find(|name| name.to_lowercase() == part.to_lowercase())?;
        own = format!("{own}\\{name}");
        open = if open.is_empty() { name } else { format!("{open}\\{name}") };
    }
    Some(own)
}

pub fn exists(path: &str) -> bool {
    open(path, KEY_READ).is_ok()
}

pub fn get(path: &str, name: &str) -> Option<Value> {
    let key = open(path, KEY_READ).ok()?;
    let (name, mut kind, mut size) = (HSTRING::from(name), REG_VALUE_TYPE::default(), 0);
    unsafe {
        RegQueryValueExW(key.0, &name, None, Some(&mut kind), None, Some(&mut size)).ok().ok()?;
        let mut bytes = vec![0; size as usize];
        RegQueryValueExW(key.0, &name, None, Some(&mut kind), Some(bytes.as_mut_ptr()), Some(&mut size)).ok().ok()?;
        bytes.truncate(size as usize);
        Some(Value { kind: kind.0, bytes })
    }
}

/// Carries all of it out and stops at the first that does not work.
pub fn apply(steps: &[Step]) -> Result<()> {
    for step in steps {
        match step {
            Step::Key(path) => create(path).map(drop)?,
            Step::KeyGone(path) => {
                let (above, own) = path.rsplit_once('\\').filter(|_| may_go(path)).ok_or_else(Error::empty)?;
                let gone = open(above, KEY_ALL_ACCESS).and_then(|above| unsafe { RegDeleteTreeW(above.0, &HSTRING::from(own)) }.ok());
                forgiving(gone)?;
            }
            Step::Set(path, name, value) => unsafe {
                RegSetValueExW(create(path)?.0, &HSTRING::from(name), None, REG_VALUE_TYPE(value.kind), Some(&value.bytes)).ok()?;
            },
            Step::ValueGone(path, name) => forgiving(open(path, KEY_SET_VALUE).and_then(|key| unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) }.ok()))?,
        }
    }
    Ok(())
}

/// What is not there does not have to be removed.
fn forgiving(gone: Result<()>) -> Result<()> {
    gone.or_else(|error| if error.code() == ERROR_FILE_NOT_FOUND.to_hresult() { Ok(()) } else { Err(error) })
}

/// Without a root or what lies right below it Windows does not start again.
pub fn may_go(path: &str) -> bool {
    path.split('\\').count() > 2
}

fn create(path: &str) -> Result<Key> {
    let (root, rest) = root(path).ok_or_else(Error::empty)?;
    let mut key = HKEY::default();
    unsafe { RegCreateKeyExW(root, &HSTRING::from(rest), None, None, REG_OPTION_NON_VOLATILE, KEY_READ | KEY_WRITE, None, &mut key, None) }.ok()?;
    Ok(Key(key))
}

/// Everything in a key and below it. None if that is more than can be kept.
pub fn all_of(path: &str) -> Option<Vec<Step>> {
    let (mut steps, mut waiting, mut size) = (Vec::new(), vec![path.to_string()], 0);
    while let Some(path) = waiting.pop() {
        let (root, rest) = root(&path)?;
        steps.push(Step::Key(path.clone()));
        for name in kit::registry::values(root, rest) {
            if let Some(value) = get(&path, &name) {
                size += value.bytes.len() + name.len() + path.len();
                steps.push(Step::Set(path.clone(), name, value));
            }
        }
        size += path.len();
        if size > MOST {
            return None;
        }
        waiting.extend(kit::registry::subkeys(root, rest).into_iter().rev().map(|name| format!("{path}\\{name}")));
    }
    Some(steps)
}

/// What takes the steps back, looked up before they are carried out.
pub fn undo(steps: &[Step]) -> Option<Vec<Step>> {
    let mut back = Vec::new();
    for step in steps {
        match step {
            Step::Key(path) => back.extend(created(path)),
            Step::KeyGone(path) => if exists(path) {
                back.push(all_of(path)?);
            }
            Step::Set(path, name, _) | Step::ValueGone(path, name) => {
                let before = match get(path, name) {
                    Some(value) => Step::Set(path.clone(), name.clone(), value),
                    None => Step::ValueGone(path.clone(), name.clone()),
                };
                back.push(vec![before]);
                back.extend(created(path).filter(|_| !matches!(step, Step::ValueGone(..))));
            }
        }
    }
    Some(back.into_iter().rev().flatten().collect())
}

/// The highest of the keys above `path` that is not there yet goes again, and everything below with it.
fn created(path: &str) -> Option<Vec<Step>> {
    let mut missing = None;
    let mut path = path;
    while !exists(path) {
        missing = Some(path);
        path = path.rsplit_once('\\')?.0;
    }
    missing.map(|path| vec![Step::KeyGone(path.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = r"HKEY_CURRENT_USER\Software\ksuite test\regfile";

    fn sz(text: &str) -> Value {
        Value { kind: 1, bytes: text_bytes(text) }
    }

    #[test]
    fn paths_have_one_spelling() {
        assert_eq!(tidy(r"Computer\HKLM\Software\\Test\").as_deref(), Some(r"HKEY_LOCAL_MACHINE\Software\Test"));
        assert_eq!(tidy("hkcu").as_deref(), Some("HKEY_CURRENT_USER"));
        assert_eq!((tidy(r"C:\Windows"), tidy("")), (None, None));
        assert_eq!(spelled(r"HKEY_LOCAL_MACHINE\software\MICROSOFT").as_deref(), Some(r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft"));
        assert_eq!((spelled("HKEY_USERS").as_deref(), spelled(r"HKEY_USERS\nobody at all")), (Some("HKEY_USERS"), None));
    }

    #[test]
    fn a_file_says_the_same_after_reading_and_writing() {
        let key = format!(r"{HOME}\A [strange] key");
        let steps = vec![
            Step::KeyGone(format!(r"{HOME}\old")),
            Step::Key(key.clone()),
            Step::Set(key.clone(), String::new(), sz("default")),
            Step::Set(key.clone(), r#"a "quoted" \ name"#.into(), sz(r#""C:\Program Files\x.exe" "%1""#)),
            Step::Set(key.clone(), "number".into(), Value { kind: 4, bytes: vec![1, 2, 3, 4] }),
            Step::Set(key.clone(), "bytes".into(), Value { kind: 3, bytes: (0..=99).collect() }),
            Step::Set(key.clone(), "nothing".into(), Value { kind: 3, bytes: Vec::new() }),
            Step::Set(key.clone(), "lines".into(), sz("one\r\ntwo")),
            Step::Set(key.clone(), "large".into(), Value { kind: 11, bytes: vec![0; 8] }),
            Step::ValueGone(key, "gone".into()),
        ];
        assert_eq!(read(&write(&steps)).as_deref(), Some(&steps[..]));
    }

    #[test]
    fn files_of_others_are_understood() {
        let text = "\u{FEFF}Windows Registry Editor Version 5.00\r\n\r\n; words\r\n[HKLM\\Software\\X]\r\n\"Path\"=hex(2):25,00,\\\r\n  41,00,00,00\r\n@=\"a\"\r\n\"n\"=dword:0000000a\r\n";
        let steps = read(text).unwrap();
        assert_eq!(steps[1], Step::Set(r"HKEY_LOCAL_MACHINE\Software\X".into(), "Path".into(), Value { kind: 2, bytes: vec![0x25, 0, 0x41, 0, 0, 0] }));
        assert_eq!(steps.len(), 4);
        let lines = read("Windows Registry Editor Version 5.00\r\n[HKCU\\X]\r\n\"t\"=\"one\r\n; two\"\r\n\"u\"=\"C:\\\\\"\r\n").unwrap();
        assert_eq!(lines[1], Step::Set(r"HKEY_CURRENT_USER\X".into(), "t".into(), sz("one\r\n; two")));
        assert_eq!(lines[2], Step::Set(r"HKEY_CURRENT_USER\X".into(), "u".into(), sz("C:\\")));
        let old = read("REGEDIT4\n[HKCU\\X]\n\"p\"=hex(2):41,00\n").unwrap();
        assert_eq!(old[1], Step::Set(r"HKEY_CURRENT_USER\X".into(), "p".into(), Value { kind: 2, bytes: vec![0x41, 0, 0, 0] }));
        for wrong in ["", "words", "Windows Registry Editor Version 5.00\n\"a\"=\"b\"", "Windows Registry Editor Version 5.00\n[HKCU\\X]\n\"a\"=nonsense", "Windows Registry Editor Version 5.00\n[C:\\X]"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn every_change_can_be_taken_back() {
        let start = [Step::Set(HOME.into(), "keeps".into(), sz("before")), Step::Set(format!(r"{HOME}\below"), "deep".into(), sz("down"))];
        apply(&start).unwrap();
        let before = all_of(HOME).unwrap();
        for change in [
            vec![Step::Set(HOME.into(), "keeps".into(), sz("after")), Step::Set(HOME.into(), "keeps".into(), sz("later"))],
            vec![Step::Set(format!(r"{HOME}\new\newer"), "x".into(), sz("y"))],
            vec![Step::ValueGone(HOME.into(), "keeps".into()), Step::ValueGone(HOME.into(), "never was".into())],
            vec![Step::KeyGone(format!(r"{HOME}\below")), Step::Key(format!(r"{HOME}\below")), Step::KeyGone(format!(r"{HOME}\never was"))],
        ] {
            let back = undo(&change).unwrap();
            apply(&change).unwrap();
            assert_ne!(all_of(HOME).unwrap(), before, "{change:?}");
            apply(&back).unwrap();
            assert_eq!(all_of(HOME).unwrap(), before, "{change:?}");
        }
        apply(&[Step::KeyGone(HOME.into())]).unwrap();
        assert!(!exists(HOME));
    }

    #[test]
    fn others_write_to_the_same_place() {
        apply(&[Step::Set(format!(r"{HOME} owner"), "x".into(), sz("mine"))]).unwrap();
        let theirs = by_owner(&[Step::Key(format!(r"{HOME} owner")), Step::Key(r"HKEY_LOCAL_MACHINE\SOFTWARE".into())]);
        assert!(theirs[0].key().starts_with(r"HKEY_USERS\S-1-5-") && theirs[1].key() == r"HKEY_LOCAL_MACHINE\SOFTWARE");
        assert_eq!(get(theirs[0].key(), "x"), Some(sz("mine")));
        apply(&[Step::KeyGone(format!(r"{HOME} owner"))]).unwrap();
    }

    #[test]
    fn what_windows_stands_on_stays() {
        assert!(!may_go("HKEY_LOCAL_MACHINE") && !may_go(r"HKEY_LOCAL_MACHINE\SYSTEM") && may_go(HOME));
    }
}
