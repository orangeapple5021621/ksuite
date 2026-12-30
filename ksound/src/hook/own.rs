//! Puts our own effect on a microphone. Windows keeps for every device which effects its sound runs through, in one of
//! three forms that came one after the other. Ours goes behind those that are there, and nothing of theirs is lost.

use kit::policy::policy;
use kit::registry::{lines, number, string, MACHINE};
use kit::sound::Listener;
use kmic::link::{Mapped, NAME};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::{ERROR_SUCCESS, PROPERTYKEY};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Registry::*;

const MICROPHONES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\Capture";
const ARE_OFF: &str = "{1da5d803-d492-4edd-8c23-e0c0ffee7f0e},5";
/// The ways of listening that the effects closest to the program are used for: everything, and then calls, speech,
/// films, music and warnings for themselves.
const WAYS: &str = "{d3993a3f-99c2-4402-b5ec-a92a0367664b},5";
const EVERYTHING: &str = "{C18E2F7E-933D-4965-B7D1-1EEF228D2AF3}";
const BEFORE: &str = "microphones before.txt";
const PATIENCE: Duration = Duration::from_secs(2);

/// Where effects are listed: closest to the program first.
fn place(number: u32) -> String {
    format!("{{d04e05a6-594b-4fb6-a80d-01af5eed7d1d}},{number}")
}
const LISTS: [u32; 3] = [13, 14, 15];
const SINGLE: [u32; 3] = [5, 6, 7];
const OLDEST: [u32; 2] = [1, 2];

#[derive(Clone, PartialEq, Debug)]
enum Entry {
    One(String),
    Many(Vec<String>),
}

type Entries = Vec<(String, Entry)>;

/// Which entries put our effect behind those that a microphone has.
fn plan(read: &dyn Fn(&str) -> Vec<String>) -> Entries {
    let at = |number: u32| read(&place(number));
    let has = |numbers: &[u32]| numbers.iter().any(|number| !at(*number).is_empty());
    let ours = kmic::effect::class();
    let behind = |mut others: Vec<String>| {
        others.push(ours.clone());
        Entry::Many(others)
    };
    let mut entries = match () {
        _ if has(&LISTS) => vec![(place(LISTS[0]), behind(at(LISTS[0])))],
        _ if at(SINGLE[0]).is_empty() && (has(&SINGLE) || !has(&OLDEST)) => vec![(place(SINGLE[0]), Entry::One(ours))],
        _ if has(&SINGLE) => {
            let rest = [1, 2].map(|i| (place(LISTS[i]), Entry::Many(at(SINGLE[i])))).into_iter().filter(|(_, entry)| *entry != Entry::Many(Vec::new()));
            [(place(LISTS[0]), behind(at(SINGLE[0])))].into_iter().chain(rest).collect()
        }
        // Effects of the oldest form don't understand the newer ones, and work without a word about ways of listening.
        _ => match OLDEST.into_iter().find(|number| at(*number).is_empty()) {
            Some(free) => return vec![(place(free), Entry::One(ours))],
            None => vec![(place(LISTS[0]), behind(at(OLDEST[0]))), (place(LISTS[1]), Entry::Many(at(OLDEST[1])))],
        },
    };
    let mut ways = read(WAYS);
    if !ways.iter().any(|way| way.eq_ignore_ascii_case(EVERYTHING)) {
        ways.insert(0, EVERYTHING.into());
        entries.push((WAYS.into(), Entry::Many(ways)));
    }
    entries
}

fn key(guid: &str) -> String {
    format!(r"{MICROPHONES}\{guid}\FxProperties")
}

fn is_ours(class: &String) -> bool {
    class.eq_ignore_ascii_case(&kmic::effect::class())
}

/// Whether Windows knows our effect, in the version that this program speaks with.
pub fn is_known() -> bool {
    let library = format!(r"SOFTWARE\Classes\CLSID\{}\InprocServer32", kmic::effect::class());
    string(MACHINE, &library, "").is_some_and(|file| PathBuf::from(file).exists())
}

pub fn is_on(guid: &str) -> bool {
    LISTS.iter().chain(&SINGLE).chain(&OLDEST).any(|number| lines(MACHINE, &key(guid), &place(*number)).iter().any(is_ours))
}

/// Whether the user has switched off all effects of a microphone.
pub fn are_effects_off(guid: &str) -> bool {
    number(MACHINE, &key(guid), ARE_OFF) == Some(1)
}

pub fn allow_effects(id: &str) -> Result<()> {
    const ARE_OFF: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 5 };
    unsafe { policy()?.set_property(PCWSTR(HSTRING::from(id).as_ptr()), 1, &ARE_OFF, &0u32.into()).ok() }
}

/// `id` is what Windows calls the microphone.
pub fn put_on(id: &str, guid: &str) -> Result<()> {
    let entries = plan(&|name| lines(MACHINE, &key(guid), name));
    let mut notes = notes();
    notes.insert(guid.into(), entries.iter().map(|(name, _)| (name.clone(), raw(guid, name))).collect());
    keep(&notes);
    if !exists(&key(guid)) {
        make_room(id)?;
    }
    entries.iter().try_for_each(|(name, entry)| write(guid, name, Some(&bytes(entry))))?;
    restart(id)
}

/// Listens for a moment, because only then Windows makes the effect. It does not without having been told to.
pub fn is_at_work(id: &str) -> bool {
    let Ok(listener) = Listener::microphone(id) else { return false };
    let start = Instant::now();
    let mut first = None;
    while start.elapsed() < PATIENCE {
        let _ = listener.hear(|_| ());
        let beats = Mapped::open(NAME).ok().map(|link| link.beats());
        if first.is_some() && beats != first {
            return true;
        }
        first = first.or(beats);
    }
    false
}

/// Takes the effect off every microphone and puts back what was there.
pub fn take_off_all() {
    take_off(&kit::registry::subkeys(MACHINE, MICROPHONES).into_iter().filter(|guid| is_on(guid)).collect::<Vec<_>>());
}

pub fn take_off(guids: &[String]) {
    let mut notes = notes();
    for guid in guids {
        for (name, before) in notes.remove(guid).unwrap_or_default() {
            let _ = write(guid, &name, before.as_ref());
        }
        // Without a note, or if another program has changed the list since.
        for number in LISTS.iter().chain(&SINGLE).chain(&OLDEST) {
            let all = lines(MACHINE, &key(guid), &place(*number));
            let others: Vec<String> = all.iter().filter(|class| !is_ours(class)).cloned().collect();
            if others.len() < all.len() {
                let _ = write(guid, &place(*number), Some(others).filter(|others| !others.is_empty()).map(|others| bytes(&Entry::Many(others))).as_ref());
            }
        }
        let _ = restart(&format!("{{0.0.1.00000000}}.{guid}"));
    }
    keep(&notes);
}

/// A kind and its content, as the registry has it.
type Raw = (u32, Vec<u8>);

fn bytes(entry: &Entry) -> Raw {
    let ends = |text: &str| text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    match entry {
        Entry::One(text) => (REG_SZ.0, ends(text)),
        Entry::Many(all) => (REG_MULTI_SZ.0, all.iter().flat_map(|text| ends(text)).chain([0, 0]).collect()),
    }
}

fn exists(key: &str) -> bool {
    let mut open = HKEY::default();
    unsafe { RegOpenKeyExW(MACHINE, &HSTRING::from(key), None, KEY_QUERY_VALUE, &mut open).is_ok() && RegCloseKey(open).is_ok() }
}

fn raw(guid: &str, name: &str) -> Option<Raw> {
    let (mut kind, data) = (REG_VALUE_TYPE(0), kit::registry::bytes(MACHINE, &key(guid), name)?);
    let status = unsafe { RegGetValueW(MACHINE, &HSTRING::from(key(guid)), &HSTRING::from(name), RRF_RT_ANY, Some(&mut kind), None, None) };
    (status == ERROR_SUCCESS).then_some((kind.0, data))
}

/// Everybody may change these values, but not make or remove their key.
fn write(guid: &str, name: &str, to: Option<&Raw>) -> Result<()> {
    let name = HSTRING::from(name);
    unsafe {
        let mut open = HKEY::default();
        RegOpenKeyExW(MACHINE, &HSTRING::from(key(guid)), None, KEY_SET_VALUE, &mut open).ok()?;
        let done = match to {
            Some((kind, data)) => RegSetValueExW(open, &name, None, REG_VALUE_TYPE(*kind), Some(data)),
            None => RegDeleteValueW(open, &name),
        };
        let _ = RegCloseKey(open);
        done.ok()
    }
}

/// A microphone that never had effects lacks the key for them. Windows' sound service makes it for the first value.
fn make_room(id: &str) -> Result<()> {
    const NAME_OF_EFFECTS: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb725f130_47ef_101a_a5f1_02608c9eebac), pid: 10 };
    unsafe { policy()?.set_property(PCWSTR(HSTRING::from(id).as_ptr()), 1, &NAME_OF_EFFECTS, &"K Suite Soundboard".into()).ok() }
}

/// Windows reads the list when a microphone appears, so it goes for a moment. Meanwhile others may take its place.
fn restart(id: &str) -> Result<()> {
    const GONE: Duration = Duration::from_millis(300);
    let roles = [eConsole, eMultimedia, eCommunications].into_iter().filter(|role| is_default(id, *role)).collect::<Vec<_>>();
    unsafe {
        let (policy, name) = (policy()?, HSTRING::from(id));
        policy.set_visible(PCWSTR(name.as_ptr()), 0).ok()?;
        std::thread::sleep(GONE);
        policy.set_visible(PCWSTR(name.as_ptr()), 1).ok()?;
        let device = kit::sound::devices()?.GetDevice(&name)?;
        let start = Instant::now();
        while device.GetState()? != DEVICE_STATE_ACTIVE && start.elapsed() < PATIENCE {
            std::thread::sleep(Duration::from_millis(20));
        }
        roles.iter().filter(|role| !is_default(id, **role)).for_each(|role| _ = policy.set_default(PCWSTR(name.as_ptr()), *role));
    }
    Ok(())
}

fn is_default(id: &str, role: ERole) -> bool {
    let default = || unsafe { kit::sound::id(&kit::sound::devices()?.GetDefaultAudioEndpoint(eCapture, role)?) };
    default().is_ok_and(|default| default == id)
}

/// What was there before, for every microphone that carries the effect.
type Notes = BTreeMap<String, Vec<(String, Option<Raw>)>>;

fn notes() -> Notes {
    let mut notes = Notes::new();
    for line in std::fs::read_to_string(kit::settings::folder().join(BEFORE)).unwrap_or_default().lines() {
        if let [guid, name, before] = line.split('\t').collect::<Vec<_>>()[..] {
            let raw = before.split_once(' ').and_then(|(kind, data)| Some((kind.parse().ok()?, (0..data.len()).step_by(2).filter_map(|i| u8::from_str_radix(data.get(i..i + 2)?, 16).ok()).collect())));
            notes.entry(guid.into()).or_default().push((name.into(), raw));
        }
    }
    notes
}

fn keep(notes: &Notes) {
    let raw = |raw: &Option<Raw>| raw.as_ref().map_or("nothing".into(), |(kind, data)| format!("{kind} {}", data.iter().map(|byte| format!("{byte:02x}")).collect::<String>()));
    let text: String = notes.iter().flat_map(|(guid, all)| all.iter().map(move |(name, before)| format!("{guid}\t{name}\t{}\n", raw(before)))).collect();
    let file = kit::settings::folder().join(BEFORE);
    let _ = if text.is_empty() { std::fs::remove_file(file) } else { std::fs::write(file, text) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planned(there: &[(u32, &[&str])]) -> Entries {
        plan(&|name| there.iter().find(|(number, _)| place(*number) == name).map(|(_, all)| all.iter().map(|class| class.to_string()).collect()).unwrap_or_default())
    }

    #[test]
    fn ours_comes_last_and_the_others_stay() {
        let ours = kmic::effect::class();
        let many = |all: &[&str]| Entry::Many(all.iter().map(|class| class.to_string()).collect());
        let ways = (WAYS.to_string(), many(&[EVERYTHING]));
        assert_eq!(planned(&[]), [(place(5), Entry::One(ours.clone())), ways.clone()]);
        assert_eq!(planned(&[(6, &["{b}"])]), [(place(5), Entry::One(ours.clone())), ways.clone()]);
        assert_eq!(planned(&[(5, &["{a}"]), (6, &["{b}"])]), [(place(13), many(&["{a}", &ours])), (place(14), many(&["{b}"])), ways.clone()]);
        assert_eq!(planned(&[(13, &["{a}", "{c}"]), (5, &["{old}"])]), [(place(13), many(&["{a}", "{c}", &ours])), ways.clone()]);
        assert_eq!(planned(&[(1, &["{a}"])]), [(place(2), Entry::One(ours.clone()))]);
        assert_eq!(planned(&[(1, &["{a}"]), (2, &["{b}"])]), [(place(13), many(&["{a}", &ours])), (place(14), many(&["{b}"])), ways]);
    }

    #[test]
    fn lists_are_written_the_way_the_registry_wants() {
        assert_eq!(bytes(&Entry::One("a".into())), (REG_SZ.0, vec![97, 0, 0, 0]));
        assert_eq!(bytes(&Entry::Many(vec!["a".into(), "b".into()])), (REG_MULTI_SZ.0, vec![97, 0, 0, 0, 98, 0, 0, 0, 0, 0]));
    }
}
