//! Every speaker and microphone in full, and the sounds that Windows makes, instead of the Control Panel's "Sound".

use super::themes::words::Sounds;
use super::List;
use crate::audio::{self, Device, Flag, State, ALONE, FIRST, LISTEN, NO_EFFECTS};
use crate::pages::sound::balance;
use crate::picker;
use crate::rows::{percent, Group, Row};
use kit::registry::{number, set_text, string, subkeys, MACHINE, USER};
use std::path::Path;
use windows::core::*;
use windows::Win32::Media::Audio::*;
use windows::Win32::UI::Shell::SHLoadIndirectString;

const SCHEMES: &str = r"AppEvents\Schemes";
const LABELS: &str = r"AppEvents\EventLabels";
/// Where sounds that were chosen one by one are kept, so that they can be left and taken up again.
const OWN: &str = "ksuite";
const WINDOWS: &str = ".Default";
const NOW: &str = ".Current";
const NONE: &str = ".None";
const START: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Authentication\LogonUI\BootAnimation";

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let ([hear, mut away], [talk, silent]) = (side(eRender), side(eCapture));
    away.extend(silent);
    let devices = [("To hear with", hear), ("To talk into", talk), ("Off or not plugged in", away)];
    devices.into_iter().filter(|(_, rows)| !rows.is_empty()).map(|(title, rows)| Group::new(title, rows)).chain([Group::new("Sounds of Windows", windows())]).collect()
}

/// The devices that can be used, and the others.
fn side(flow: EDataFlow) -> [Vec<Row>; 2] {
    let used = audio::default_id(flow, eConsole).unwrap_or_default();
    let calls = audio::default_id(flow, eCommunications).unwrap_or_default();
    let mut rows = [Vec::new(), Vec::new()];
    for device in audio::all(flow).unwrap_or_default() {
        let state = match device.state {
            State::Off => "Switched off",
            State::Unplugged => "Not plugged in",
            State::Ready if device.id == used => "In use",
            State::Ready if device.id == calls => "In use for calls",
            State::Ready => "Ready",
        };
        let glyph = if flow == eRender { "\u{E7F5}" } else { "\u{E720}" };
        let entry = LIST.entry(&device.id, glyph, device.name.clone(), format!("{state}  \u{B7}  {}", device.from), || about(flow, &device, device.id == used, device.id == calls));
        rows[(device.state != State::Ready) as usize].extend(entry);
    }
    rows
}

fn about(flow: EDataFlow, device: &Device, is_used: bool, is_for_calls: bool) -> Vec<Row> {
    let id = device.id.clone();
    let mut rows = Vec::new();
    if device.state != State::Unplugged {
        let own = id.clone();
        rows.push(Row::switch("", "On", device.state == State::Ready, move |on| _ = audio::set_on(&own, on)));
    }
    if device.state == State::Ready {
        rows.extend(use_it(&id, "Use it for everything", &[eConsole, eMultimedia], is_used));
        rows.extend(use_it(&id, "Use it for calls", &[eCommunications], is_for_calls));
        rows.extend(loudness(device));
        rows.extend(quality(device));
    }
    rows.push(flag(&id, "Effects", "What the maker of the sound card or a program adds to the sound", &NO_EFFECTS, true));
    if flow == eCapture {
        rows.extend(listening(&id));
    }
    rows.push(flag(&id, "Programs may have it to themselves", "Others are silent meanwhile. Some music programs need this for the best sound", &ALONE, false));
    if audio::flag(&id, &ALONE) {
        rows.push(flag(&id, "Those programs come first", "", &FIRST, false));
    }
    rows.push(Row::field("", "Name", device.name.clone(), "A name for it", move |name| if !name.trim().is_empty() {
        let _ = audio::rename(&id, name.trim());
    }));
    rows
}

fn use_it(id: &str, title: &str, roles: &'static [ERole], is_so: bool) -> Option<Row> {
    let id = id.to_string();
    (!is_so).then(|| Row::button("", title, "Use it", move || _ = audio::make_default(&id, roles)))
}

/// `opposite` is for things that Windows writes down the other way round.
fn flag(id: &str, title: &str, note: &str, flag: &'static Flag, opposite: bool) -> Row {
    let own = id.to_string();
    Row::switch("", title, audio::flag(id, flag) != opposite, move |on| _ = audio::set_flag(&own, flag, on != opposite)).note(note)
}

fn loudness(device: &Device) -> Vec<Row> {
    let Ok(volume) = device.volume() else { return Vec::new() };
    let mut rows = Vec::new();
    unsafe {
        if let Ok(level) = volume.GetMasterVolumeLevelScalar() {
            let own = Shared(volume.clone());
            rows.push(Row::level("", "Volume", level, percent, move |at| _ = own.get().SetMasterVolumeLevelScalar(at, std::ptr::null())));
        }
        rows.extend(balance(&volume, Shared(volume.clone())));
        if let Some(boost) = device.boost() {
            let (at, most) = (boost.at(), boost.most());
            let boost = Shared(boost);
            rows.push(Row::level("", "Boost", at, percent, move |at| boost.get().set(at)).note(format!("Up to {most:.0} dB louder, for a quiet microphone. It makes noise louder too")));
        }
    }
    rows
}

/// Windows' sound objects may be used from every thread of the kind that pages are read on.
pub struct Shared<T>(pub T);
unsafe impl<T> Send for Shared<T> {}
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    pub fn get(&self) -> &T {
        &self.0
    }
}

fn quality(device: &Device) -> Option<Row> {
    let (all, now) = device.qualities().ok()?;
    let id = device.id.clone();
    let shown = all.iter().map(|quality| quality.shown()).collect();
    let chosen = all.iter().position(|quality| *quality == now)?;
    Some(Row::pick("", "Quality", shown, chosen, move |i| _ = audio::set_quality(&id, all[i])))
}

/// Hearing a microphone through the speakers.
fn listening(id: &str) -> Vec<Row> {
    let mut rows = vec![flag(id, "Hear it yourself", "Everything this microphone hears comes out of your speakers", &LISTEN, false)];
    if audio::flag(id, &LISTEN) {
        let (ids, names): (Vec<String>, Vec<String>) = audio::ready(eRender).unwrap_or_default().into_iter().unzip();
        let ids: Vec<String> = [String::new()].into_iter().chain(ids).collect();
        let names = ["The speakers in use".to_string()].into_iter().chain(names).collect();
        let with = audio::listens_with(id);
        let own = id.to_string();
        rows.push(Row::pick("", "Hear it with", names, ids.iter().position(|id| *id == with).unwrap_or(0), move |i| _ = audio::listen_with(&own, &ids[i])));
    }
    rows
}

/// Something that Windows makes a sound for.
struct Event {
    /// Its key below `SCHEMES`, with the program it belongs to.
    key: String,
    name: String,
}

fn events() -> Vec<Event> {
    let apps = format!(r"{SCHEMES}\Apps");
    let mut all: Vec<Event> = subkeys(USER, &apps).iter().flat_map(|app| {
        let app = format!(r"{apps}\{app}");
        subkeys(USER, &app).into_iter().map(move |event| Event { key: format!(r"{app}\{event}"), name: label(&event) }).collect::<Vec<_>>()
    }).collect();
    all.sort_by_key(|event| event.name.to_lowercase());
    all
}

fn label(event: &str) -> String {
    let key = format!(r"{LABELS}\{event}");
    let kept = string(USER, &key, "DispFileName").and_then(|address| indirect(&address)).or_else(|| string(USER, &key, ""));
    kept.filter(|name| !name.is_empty()).unwrap_or_else(|| event.to_string())
}

/// The words behind an address such as `@mmres.dll,-5824`.
fn indirect(address: &str) -> Option<String> {
    let mut words = [0u16; 256];
    unsafe { SHLoadIndirectString(&HSTRING::from(address), &mut words, None) }.ok()?;
    Some(String::from_utf16_lossy(&words).trim_end_matches('\0').to_string())
}

fn sound_of(event: &Event, scheme: &str) -> String {
    string(USER, &format!(r"{}\{scheme}", event.key), "").unwrap_or_default()
}

fn windows() -> Vec<Row> {
    let (mut keys, mut names): (Vec<String>, Vec<String>) = subkeys(USER, &format!(r"{SCHEMES}\Names")).into_iter().map(|scheme| {
        let name = string(USER, &format!(r"{SCHEMES}\Names\{scheme}"), "").unwrap_or_default();
        let name = if scheme == WINDOWS { "Windows'".into() } else if scheme == NONE { "None".into() } else { indirect(&name).filter(|_| name.starts_with('@')).unwrap_or(name) };
        (scheme, name)
    }).unzip();
    let now = string(USER, SCHEMES, "").unwrap_or_default();
    if !keys.contains(&now) {
        keys.push(now.clone());
        names.push("Changed one by one".into());
    }
    let chosen = keys.iter().position(|key| *key == now).unwrap_or(0);
    let mut rows = vec![
        Row::pick("\u{E767}", "Sounds", names, chosen, move |i| wear(&keys[i])),
        Row::switch("\u{E7E8}", "Sound when the PC starts", number(MACHINE, START, "DisableStartupSound") == Some(0), |on| crate::admin::set_number("no start sound", !on as u32)),
    ];
    rows.extend(LIST.entry("sounds", "\u{E8D6}", "One by one", "Which sound goes with what", || events().iter().map(row).collect()));
    rows
}

fn row(event: &Event) -> Row {
    let (now, original) = (sound_of(event, NOW), sound_of(event, WINDOWS));
    let name = |file: &str| Path::new(file).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut files = vec![String::new()];
    files.extend([original, now.clone()].into_iter().filter(|file| !file.is_empty()));
    files.dedup_by_key(|file| file.to_lowercase());
    let mut shown: Vec<String> = files.iter().map(|file| if file.is_empty() { "None".into() } else { name(file) }).collect();
    shown.push("Another\u{2026}".into());
    let chosen = files.iter().position(|file| file.eq_ignore_ascii_case(&now)).unwrap_or(0);
    let key = event.key.clone();
    Row::pick("", event.name.clone(), shown, chosen, move |i| {
        let Some(file) = files.get(i).cloned().or_else(|| picker::ask(picker::SOUNDS)) else { return };
        set_text(&format!(r"{key}\{NOW}"), "", &file);
        play(&file);
        keep();
    })
}

fn play(file: &str) {
    let _ = unsafe { PlaySoundW(&HSTRING::from(file), None, SND_FILENAME | SND_ASYNC | SND_NODEFAULT) };
}

/// Has every event make the sound it has in this scheme.
fn wear(scheme: &str) {
    for event in events() {
        set_text(&format!(r"{}\{NOW}", event.key), "", &sound_of(&event, scheme));
    }
    set_text(SCHEMES, "", scheme);
}

/// The scheme by the name that Windows keeps, and every sound if somebody has changed one.
pub fn now() -> Sounds {
    let now = string(USER, SCHEMES, "").unwrap_or_default();
    let is_changed = now == OWN || !subkeys(USER, &format!(r"{SCHEMES}\Names")).contains(&now);
    let events = if is_changed { events() } else { Vec::new() };
    let events = events.iter().map(|event| (event.key.trim_start_matches(SCHEMES).trim_start_matches(r"\Apps\").to_string(), sound_of(event, NOW)));
    Sounds { scheme: string(USER, &format!(r"{SCHEMES}\Names\{now}"), "").unwrap_or_default(), events: events.filter(|(_, file)| !file.is_empty()).collect() }
}

pub fn take(sounds: &Sounds) {
    let said = |name: &str| indirect(name).filter(|_| name.starts_with('@')).unwrap_or(name.into());
    let wanted = said(&sounds.scheme);
    let schemes = subkeys(USER, &format!(r"{SCHEMES}\Names"));
    let known = schemes.into_iter().find(|scheme| string(USER, &format!(r"{SCHEMES}\Names\{scheme}"), "").is_some_and(|name| said(&name) == wanted));
    wear(known.as_deref().unwrap_or(if sounds.events.is_empty() { WINDOWS } else { NONE }));
    for (event, file) in &sounds.events {
        set_text(&format!(r"{SCHEMES}\Apps\{event}\{NOW}"), "", file);
    }
    if !sounds.events.is_empty() {
        keep();
    }
}

/// Keeps the sounds as they are now under a name of their own.
fn keep() {
    for event in events() {
        set_text(&format!(r"{}\{OWN}", event.key), "", &sound_of(&event, NOW));
    }
    set_text(&format!(r"{SCHEMES}\Names\{OWN}"), "", "Your own");
    set_text(SCHEMES, "", OWN);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_what_it_makes_sounds_for() {
        let all = events();
        assert!(all.iter().any(|event| event.key.ends_with("DeviceConnect") && event.name != "DeviceConnect"), "{} events", all.len());
        assert_eq!(label("no such event"), "no such event");
        assert_eq!(row(&all[0]).title, all[0].name);
    }
}
