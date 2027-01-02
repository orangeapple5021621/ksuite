//! Keys in KDE Plasma, which has a list of who has which. Before Plasma 6.3 Super by itself was a setting of KWin.

use super::{about, word, Key, ALL, FILE};
use kit::bus::{Bus, Message, Sort, Value};
use kit::{homes, ini, keep};
use std::time::Duration;
use windows::core::Result;

const LIST: (&str, &str, &str) = ("org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel");
/// Counts at once, whatever was kept from an earlier time.
const NOW: Value = Value::Number(2 | 4);

/// Under which KWin finds the bar, and where it looks that up.
const BUS: (&str, &str) = ("org.ksuite.Bar", "/Bar");
const KWIN: (&str, &str) = ("ModifierOnlyShortcuts", "Meta");

/// Where it is kept who had the key before, as in the list, or what stood in the setting.
fn before(key: Key) -> String {
    format!("{} before", word(key))
}

/// The program, what it does, and both in the words of people.
fn own(key: Key) -> [&'static str; 4] {
    ["ksuite-kshell", if key == Key::Super { "toggle" } else { "snip" }, "K Suite", about(key)]
}

/// The number that Qt has for it.
fn code(key: Key) -> i32 {
    match key {
        Key::Super => 0x0100_0022,
        Key::Print => 0x0100_0009,
    }
}

/// Calls `pressed` with the keys that were taken. Only returns if something goes wrong.
pub fn follow(pressed: impl Fn(Key)) -> Result<()> {
    const LONG: Duration = Duration::from_secs(1 << 20);
    let mut bus = Bus::session()?;
    bus.watch("type='signal',interface='org.kde.kglobalaccel.Component',member='globalShortcutPressed'")?;
    bus.own(BUS.0)?;
    loop {
        let Some(heard) = bus.next(LONG)? else { continue };
        let is_call = heard.sort == Sort::Call;
        let key = if is_call && heard.name == "Toggle" { Some(Key::Super) } else { ALL.into_iter().find(|key| is_pressed(&heard, *key)) };
        key.into_iter().for_each(&pressed);
        if is_call {
            bus.answer(&heard, &[])?;
        }
    }
}

pub fn take(key: Key) -> Result<()> {
    let mut bus = Bus::session()?;
    if take_from_list(&mut bus, key)? { Ok(()) } else { tell_kwin(&mut bus, true) }
}

/// Lets the one that had the key have it again.
pub fn give_back(key: Key) -> Result<()> {
    let mut bus = Bus::session()?;
    let (own, before) = (own(key), before(key));
    let owner = keep::get(FILE, &before).unwrap_or_default();
    if key == Key::Super && !owner.contains('\t') {
        return tell_kwin(&mut bus, false);
    }
    ask(&mut bus, "setShortcutKeys", &[Value::texts(own), keys(Vec::new()), NOW])?;
    ask(&mut bus, "unregister", &[own[0].into(), own[1].into()])?;
    if owner.contains('\t') {
        change(&mut bus, &owner.split('\t').collect::<Vec<_>>(), |all| {
            if !all.iter().any(|one| is(one, key)) {
                all.insert(0, listed(key));
            }
        })?;
        keep::set(FILE, &before, None);
    }
    Ok(())
}

fn keys(all: Vec<Value>) -> Value {
    Value::List("(ai)".into(), all)
}

/// Up to four keys one after the other.
fn listed(key: Key) -> Value {
    Value::Group(vec![Value::List("i".into(), [code(key), 0, 0, 0].map(Value::Int).to_vec())])
}

fn is(one: &Value, key: Key) -> bool {
    one.items().first().and_then(|codes| codes.items().first()).and_then(Value::as_int) == Some(code(key) as i64)
}

fn is_pressed(heard: &Message, key: Key) -> bool {
    let (own, said) = (own(key), |at: usize| heard.values.get(at).map(Value::text).unwrap_or_default());
    heard.name == "globalShortcutPressed" && said(0) == own[0] && said(1) == own[1]
}

fn ask(bus: &mut Bus, name: &str, with: &[Value]) -> Result<Vec<Value>> {
    bus.ask(LIST.0, LIST.1, LIST.2, name, with)
}

fn change(bus: &mut Bus, whose: &[&str], how: impl Fn(&mut Vec<Value>)) -> Result<()> {
    let whose = Value::texts(whose.iter().copied());
    let mut all = ask(bus, "shortcutKeys", std::slice::from_ref(&whose))?.first().map(|all| all.items().to_vec()).unwrap_or_default();
    how(&mut all);
    ask(bus, "setForeignShortcutKeys", &[whose, keys(all)]).map(|_| ())
}

/// False if the key does not go through the list, as Super in earlier versions.
fn take_from_list(bus: &mut Bus, key: Key) -> Result<bool> {
    let (own, before, exactly) = (own(key), before(key), Value::Group(vec![Value::Int(0)]));
    let found = ask(bus, "globalShortcutsByKey", &[listed(key), exactly])?;
    let owners: Vec<[String; 4]> = found.first().map(Value::items).unwrap_or_default().iter().map(|one| [2, 0, 3, 1].map(|at| one.items().get(at).map(Value::text).unwrap_or_default())).collect();
    for owner in owners.iter().filter(|owner| owner[0] != own[0]) {
        change(bus, &owner.each_ref().map(String::as_str), |all| all.retain(|one| !is(one, key)))?;
        keep::set(FILE, &before, Some(&owner.join("\t")));
    }
    if key == Key::Super && owners.is_empty() && !keep::get(FILE, &before).is_some_and(|before| before.contains('\t')) {
        return Ok(false);
    }
    ask(bus, "doRegister", &[Value::texts(own)])?;
    ask(bus, "setShortcutKeys", &[Value::texts(own), keys(vec![listed(key)]), NOW])?;
    Ok(true)
}

fn tell_kwin(bus: &mut Bus, on: bool) -> Result<()> {
    let file = homes::config().join("kwinrc");
    let text = std::fs::read_to_string(&file).unwrap_or_default();
    let own = format!("{},{},{},Toggle", BUS.0, BUS.1, BUS.0);
    let now = ini::parts(&text).get(KWIN.0).and_then(|part| part.get(KWIN.1)).map(|now| now.to_string());
    if (now.as_deref() == Some(&*own)) == on {
        return Ok(());
    }
    let wanted = if on {
        keep::set(FILE, &before(Key::Super), now.as_deref());
        Some(own)
    } else {
        keep::get(FILE, &before(Key::Super))
    };
    std::fs::write(&file, ini::with(&text, KWIN.0, KWIN.1, wanted.as_deref()))?;
    bus.ask("org.kde.KWin", "/KWin", "org.kde.KWin", "reconfigure", &[]).map(|_| ())
}
