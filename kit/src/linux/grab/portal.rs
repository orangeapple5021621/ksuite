//! Desktops that keep their screens to themselves let the user choose instead, and hand over what they chose.

use crate::linux::bus::{Bus, Sort, Value};
use crate::linux::pictures::{self, Flat};
use std::time::{Duration, Instant};
use windows::core::Result;

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PATH: &str = "/org/freedesktop/portal/desktop";

/// What the user has chosen, or nothing if they have called it off.
pub fn asked() -> Result<Option<Flat>> {
    let Some(about) = ask("Screenshot", &[("interactive", true.into())])? else { return Ok(None) };
    let path = about.get("uri").and_then(|uri| crate::linux::uri::to_path(&uri.text())).ok_or("the desktop did not say where its picture is")?;
    let bytes = std::fs::read(&path)?;
    // It was only on its way here.
    let _ = std::fs::remove_file(path);
    pictures::read(&bytes).ok_or("the desktop gave something that is no picture".into()).map(Some)
}

/// The colour of a place that the user points at, as 0xRRGGBB.
pub fn asked_colour() -> Result<Option<u32>> {
    let Some(about) = ask("PickColor", &[])? else { return Ok(None) };
    let parts: Vec<f64> = about.get("color").map(|colour| colour.inner().items().iter().filter_map(Value::as_real).collect()).unwrap_or_default();
    let [red, green, blue] = parts[..] else { return Err("the desktop did not say which colour".into()) };
    Ok(Some([red, green, blue].iter().fold(0, |all, part| all << 8 | (part.clamp(0.0, 1.0) * 255.0).round() as u32)))
}

/// Asks the desktop for something that it lets the user decide.
fn ask(what: &str, how: &[(&str, Value)]) -> Result<Option<Value>> {
    /// Somebody may think about it for a while.
    const PATIENCE: Duration = Duration::from_secs(600);
    let mut bus = Bus::session()?;
    bus.watch("type='signal',interface='org.freedesktop.portal.Request',member='Response'")?;
    let how = Value::options(how.iter().cloned().chain([("handle_token", "ksuite".into())]));
    let request = bus.ask(PORTAL, PATH, "org.freedesktop.portal.Screenshot", what, &["".into(), how])?.first().map(Value::text).unwrap_or_default();
    let end = Instant::now() + PATIENCE;
    while let Some(message) = bus.next(end.saturating_duration_since(Instant::now()))? {
        if message.sort == Sort::Signal && message.path == request {
            let [Value::Number(0), about] = &message.values[..] else { return Ok(None) };
            return Ok(Some(about.clone()));
        }
    }
    Ok(None)
}
