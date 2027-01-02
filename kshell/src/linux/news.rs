//! Says once that a newer version of the suite is there, in a program of its own, so nothing of it stays. Other warnings
//! of the bar are here as well.

use kit::bus::{Bus, Value};
use kit::{keep, newer};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};
use windows::core::Result;

const KEPT: &str = "newer";
/// A notice of the desktop, and what it says about it.
const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// GitHub is asked this often, if there is a connection by then.
const EVERY: u64 = 6 * 60 * 60;
/// The bar starts this so often.
pub const AGAIN: Duration = Duration::from_secs(30 * 60);
/// In thousandths of a second.
const SHOWN: i32 = 15_000;
const RAN_OUT: i64 = 1;
/// Nobody has clicked it by then.
const PATIENCE: Duration = Duration::from_secs(20 * 60);

pub fn look() {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    let looked = keep::get(KEPT, "looked").and_then(|at| at.parse::<u64>().ok()).unwrap_or(0);
    if kit::settings::Settings::load().text("updates") == "no" || (looked..looked + EVERY).contains(&now) {
        return;
    }
    let Ok(found) = newer::look(env!("CARGO_PKG_VERSION")) else { return };
    keep::set(KEPT, "looked", Some(&now.to_string()));
    let Some(package) = found.filter(|package| keep::get(KEPT, "told").as_ref() != Some(&package.version)) else { return };
    if let Ok(clicked) = tell(&package.version) {
        keep::set(KEPT, "told", Some(&package.version));
        if let (Some(pass), Some(settings)) = (clicked, kit::sibling("ksettings")) {
            let _ = kit::begin(Command::new(settings).arg("newest").env("XDG_ACTIVATION_TOKEN", pass));
        }
    }
}

/// Says something that nobody may miss. It stays until somebody has seen it.
pub fn warn(title: &str, words: &str) -> Result<()> {
    const CRITICAL: Value = Value::Byte(2);
    const FOR_GOOD: i32 = 0;
    let about = Value::options([("desktop-entry", "ksuite-kshell".into()), ("urgency", CRITICAL)]);
    Bus::session()?.ask(NAME, PATH, NAME, "Notify", &["K Suite".into(), 0u32.into(), "battery-caution".into(), title.into(), words.into(), Value::texts([]), about, FOR_GOOD.into()])?;
    Ok(())
}

/// Waits until the notice is gone. If it was clicked, this is what lets a window come to the front.
fn tell(version: &str) -> Result<Option<String>> {
    let mut bus = Bus::session()?;
    bus.watch(&format!("type='signal',interface='{NAME}'"))?;
    let about = Value::options([("desktop-entry", "ksuite-kshell".into())]);
    let (title, words) = (format!("K Suite {version} is there"), "Settings installs it when you like.");
    let said = bus.ask(NAME, PATH, NAME, "Notify", &["K Suite".into(), 0u32.into(), "ksuite-kshell".into(), (&*title).into(), words.into(), Value::texts(["default", "Show"]), about, SHOWN.into()])?;
    let (own, begin, mut pass) = (said.first().and_then(Value::as_int), Instant::now(), String::new());
    while let Some(left) = PATIENCE.checked_sub(begin.elapsed()) {
        let Some(news) = bus.next(left)?.filter(|news| news.values.first().and_then(Value::as_int) == own) else { continue };
        match news.name.as_str() {
            "ActivationToken" => pass = news.values.get(1).map(Value::text).unwrap_or_default(),
            "ActionInvoked" => return Ok(Some(pass)),
            // What has only run out of time lies in the history of most desktops and can be clicked there.
            "NotificationClosed" if news.values.get(1).and_then(Value::as_int) != Some(RAN_OUT) => break,
            _ => {}
        }
    }
    Ok(None)
}
