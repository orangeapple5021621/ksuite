//! Headphones, mice and everything else that talks by Bluetooth, as BlueZ has it.

use super::{beyond, complain, heed, Page};
use crate::rows::{Group, Row};
use crate::worker;
use kit::bus::{Bus, Sort, Value};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::Result;

const KEEPER: &str = "org.bluez";
const ADAPTER: &str = "org.bluez.Adapter1";
const DEVICE: &str = "org.bluez.Device1";
const AGENT: &str = "org.bluez.Agent1";

/// A search ends as soon as the one who wanted it is gone, so its bus stays here for a while.
static SEARCH: Mutex<Option<(Bus, String, Instant)>> = Mutex::new(None);
/// What a device wants to know while it is being added, and who waits for the answer.
static QUESTION: Mutex<Option<(String, Option<Sender<bool>>)>> = Mutex::new(None);

struct Device {
    path: String,
    name: String,
    /// What kind of thing it is, as an icon.
    kind: String,
    is_known: bool,
    is_connected: bool,
    /// From 0 to 1, where it tells.
    full: Option<f32>,
    /// How near it is. None for what is not there.
    near: Option<i64>,
}

pub fn read() -> Vec<Group> {
    let more = ["systemsettings kcm_bluetooth", "blueman-manager", "blueberry", "gnome-control-center bluetooth", "overskride"];
    let more = Group::new("More", beyond("\u{E702}", "Everything about each device", &more).into_iter().collect());
    let none = |title: &str, note: &str| vec![Group::new("", vec![Row::value("\u{E702}", title, "").note(note)])];
    let Ok(mut bus) = Bus::system() else { return Vec::new() };
    let Ok(found) = bus.ask(KEEPER, "/", "org.freedesktop.DBus.ObjectManager", "GetManagedObjects", &[]) else {
        return none("The service for Bluetooth does not run here", "It is called BlueZ, and its package bluez");
    };
    let all: Vec<(String, Value)> = found.first().into_iter().flat_map(Value::pairs).map(|(path, parts)| (path.text(), parts.clone())).collect();
    let Some((adapter, about)) = all.iter().find_map(|(path, parts)| Some((path.clone(), parts.get(ADAPTER)?))) else {
        return none("This PC has no Bluetooth", "Or its part for that is switched off by a key or in the firmware");
    };
    let is_on = about.get("Powered").is_some_and(Value::is_on);
    let own = adapter.clone();
    let mut top = vec![Row::switch("\u{E702}", "Bluetooth", is_on, move |on| switch(&own, on))];
    if !is_on {
        return vec![Group::new("", top), more];
    }
    let is_seen = about.get("Discoverable").is_some_and(Value::is_on);
    let own = adapter.clone();
    top.push(Row::switch("\u{E7B3}", "Others can find this PC", is_seen, move |on| _ = heed(set(&own, ADAPTER, "Discoverable", on))).note("For a few minutes, for what is added from the other side"));
    let searches = SEARCH.lock().unwrap().as_ref().is_some_and(|(_, _, until)| *until > Instant::now());
    let own = adapter.clone();
    top.push(Row::switch("\u{E721}", "Look for something new", searches, move |on| search(&own, on)).note(if searches { "Put the other device into the state in which it can be added" } else { "" }));
    let mut devices: Vec<Device> = all.iter().filter_map(|(path, parts)| device(path, parts)).collect();
    devices.sort_by_key(|one| (!one.is_connected, one.near.map_or(i64::MAX, |near| -near), one.name.to_lowercase()));
    let (known, new): (Vec<Device>, Vec<Device>) = devices.into_iter().partition(|one| one.is_known);
    vec![
        Group::new("", question()),
        Group::new("", top),
        Group::new("Your devices", known.iter().map(own_row).collect()),
        Group::new("New", new.iter().filter(|one| searches && one.near.is_some()).map(new_row).collect()),
        Group::new("Take out", known.iter().map(|one| {
            let (adapter, path) = (adapter.clone(), one.path.clone());
            Row::careful(glyph(&one.kind), one.name.as_str(), "Forget", move || _ = heed(Bus::system().and_then(|mut bus| bus.ask(KEEPER, &adapter, ADAPTER, "RemoveDevice", &[Value::Path(path.clone())]))))
        }).collect()),
        more,
    ]
}

fn device(path: &str, parts: &Value) -> Option<Device> {
    let about = parts.get(DEVICE)?;
    let (text, says) = (|name: &str| about.get(name).map(Value::text).unwrap_or_default(), |name: &str| about.get(name).is_some_and(Value::is_on));
    let is_known = says("Paired") || says("Trusted");
    // What has no name only has a number, which helps nobody.
    let name = Some(text("Name")).filter(|name| !name.is_empty()).or_else(|| is_known.then(|| text("Alias")))?;
    let full = parts.get("org.bluez.Battery1").and_then(|battery| battery.get("Percentage")).and_then(Value::as_int).map(|full| full as f32 / 100.0);
    Some(Device { path: path.into(), name, kind: text("Icon"), is_known, is_connected: says("Connected"), full, near: about.get("RSSI").and_then(Value::as_int) })
}

fn glyph(kind: &str) -> &'static str {
    match kind {
        "input-mouse" => "\u{E962}",
        "input-keyboard" => "\u{E765}",
        "input-gaming" => "\u{E7FC}",
        "phone" => "\u{E717}",
        "computer" => "\u{E770}",
        "printer" => "\u{E749}",
        kind if kind.starts_with("audio") => "\u{E767}",
        _ => "\u{E702}",
    }
}

fn own_row(one: &Device) -> Row {
    let (path, is_connected) = (one.path.clone(), one.is_connected);
    let battery = one.full.map(|full| format!(", {:.0}% full", full * 100.0)).unwrap_or_default();
    let note = if is_connected { format!("Connected{battery}") } else { String::new() };
    Row::button(glyph(&one.kind), one.name.as_str(), if is_connected { "Disconnect" } else { "Connect" }, move || {
        let (path, what) = (path.clone(), if is_connected { "Disconnect" } else { "Connect" });
        aside(move || {
            let mut bus = Bus::system()?;
            bus.ask_for(PATIENCE, KEEPER, &path, DEVICE, what, &[]).map(drop)
        });
    }).note(note)
}

fn new_row(one: &Device) -> Row {
    let path = one.path.clone();
    Row::button(glyph(&one.kind), one.name.as_str(), "Add", move || {
        let path = path.clone();
        aside(move || add(&path));
    })
}

const PATIENCE: Duration = Duration::from_secs(60);

/// Devices take their time, and the page goes on meanwhile.
fn aside(job: impl FnOnce() -> Result<()> + Send + 'static) {
    std::thread::spawn(move || {
        if let Err(error) = job() {
            complain(&plain(&error.to_string()));
        }
        *QUESTION.lock().unwrap() = None;
        worker::load(Page::Bluetooth);
    });
}

/// The service speaks to programmers.
fn plain(error: &str) -> String {
    const WORDS: [(&str, &str); 6] = [
        ("page-timeout", "It does not answer. Is it on and near?"),
        ("Host is down", "It does not answer. Is it on and near?"),
        ("AuthenticationFailed", "It does not want to be added"),
        ("Authentication", "It does not want to be added"),
        ("profile-unavailable", "This PC has nothing that it could be used for. For sound that is a part of PipeWire or PulseAudio"),
        ("InProgress", "It is still busy with that"),
    ];
    WORDS.iter().find(|(part, _)| error.contains(part)).map_or(error, |(_, words)| words).into()
}

fn set(path: &str, part: &str, name: &str, on: bool) -> Result<()> {
    Bus::system()?.set(KEEPER, path, part, name, on.into())
}

fn switch(adapter: &str, on: bool) {
    if on {
        // A key for flights may hold it back, and that is asked first.
        let _ = std::process::Command::new("rfkill").args(["unblock", "bluetooth"]).status();
    }
    heed(set(adapter, ADAPTER, "Powered", on));
}

fn search(adapter: &str, on: bool) {
    const LONG: Duration = Duration::from_secs(120);
    let mut search = SEARCH.lock().unwrap();
    if let Some((mut bus, adapter, _)) = search.take() {
        let _ = bus.ask(KEEPER, &adapter, ADAPTER, "StopDiscovery", &[]);
    }
    if on {
        *search = heed(Bus::system().and_then(|mut bus| bus.ask(KEEPER, adapter, ADAPTER, "StartDiscovery", &[]).map(|_| bus))).map(|bus| (bus, adapter.into(), Instant::now() + LONG));
    }
}

/// Pairs, and has the device come back by itself from then on.
fn add(path: &str) -> Result<()> {
    let over = std::sync::Arc::new(());
    let still = std::sync::Arc::downgrade(&over);
    let mut agent = Bus::system()?;
    let own: Value = Value::Path(AT.into());
    let manager = |bus: &mut Bus, what: &str, with: &[Value]| bus.ask(KEEPER, "/org/bluez", "org.bluez.AgentManager1", what, with);
    manager(&mut agent, "RegisterAgent", &[own.clone(), "KeyboardDisplay".into()])?;
    let _ = manager(&mut agent, "RequestDefaultAgent", &[own]);
    let wanted = path.to_string();
    std::thread::spawn(move || {
        while still.strong_count() > 0 {
            if let Ok(Some(call)) = agent.next(Duration::from_millis(300)) {
                // Another device could use the moment in which everything is said yes to.
                let is_wanted = call.values.first().is_none_or(|device| device.text() == wanted);
                if call.sort == Sort::Call {
                    let _ = if is_wanted && call.interface == AGENT { reply(&mut agent, &call) } else { agent.refuse(&call, "no") };
                }
            }
        }
    });
    let mut bus = Bus::system()?;
    bus.ask_for(PATIENCE, KEEPER, path, DEVICE, "Pair", &[])?;
    bus.set(KEEPER, path, DEVICE, "Trusted", true.into())?;
    bus.ask_for(PATIENCE, KEEPER, path, DEVICE, "Connect", &[]).map(drop)
}

/// Where the one that answers questions of devices can be found.
const AT: &str = "/org/ksuite/agent";

fn reply(bus: &mut Bus, call: &kit::bus::Message) -> Result<()> {
    let code = call.values.get(1).and_then(Value::as_int).map(|code| format!("{code:06}")).unwrap_or_else(|| call.values.get(1).map(Value::text).unwrap_or_default());
    let show = |words: String, waits: Option<Sender<bool>>| {
        *QUESTION.lock().unwrap() = Some((words, waits));
        worker::load(Page::Bluetooth);
    };
    let is_fine = match &*call.name {
        "DisplayPasskey" | "DisplayPinCode" => {
            show(format!("Type {code} on it, and then Enter"), None);
            true
        }
        "RequestConfirmation" => {
            let (sender, answer) = channel();
            show(format!("Does it show {code}?"), Some(sender));
            answer.recv_timeout(PATIENCE).unwrap_or(false)
        }
        "RequestAuthorization" | "AuthorizeService" | "Release" | "Cancel" => true,
        // Old ones that want a number take this one.
        "RequestPinCode" => return bus.answer(call, &["0000".into()]),
        "RequestPasskey" => return bus.answer(call, &[0u32.into()]),
        _ => false,
    };
    if is_fine { bus.answer(call, &[]) } else { bus.refuse(call, "no") }
}

fn question() -> Vec<Row> {
    let asked = QUESTION.lock().unwrap();
    let Some((words, waits)) = asked.as_ref() else { return Vec::new() };
    let Some(waits) = waits else { return vec![Row::value("\u{E765}", words.as_str(), "")] };
    let row = |title: &str, label, answer| {
        let waits = Mutex::new(waits.clone());
        Row::button("\u{E702}", title, label, move || {
            let _ = waits.lock().unwrap().send(answer);
            *QUESTION.lock().unwrap() = None;
        })
    };
    vec![row(words, "Yes", true), row("It shows something else, or nothing", "No", false)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_without_a_name_are_left_out() {
        let of = |about: Vec<(&'static str, Value)>| {
            let parts = Value::List("{sa{sv}}".into(), vec![Value::Pair(Box::new((DEVICE.into(), Value::options(about)))), Value::Pair(Box::new(("org.bluez.Battery1".into(), Value::options([("Percentage", Value::Byte(70))]))))]);
            device("/dev", &parts)
        };
        assert!(of(vec![("Alias", "00-11-22".into()), ("Paired", false.into())]).is_none());
        let one = of(vec![("Name", "Buds".into()), ("Paired", true.into()), ("Connected", true.into()), ("Icon", "audio-headset".into())]).unwrap();
        assert_eq!((own_row(&one).note.as_str(), one.near), ("Connected, 70% full", None));
        assert_eq!(plain("br-connection-page-timeout"), "It does not answer. Is it on and near?");
    }
}
