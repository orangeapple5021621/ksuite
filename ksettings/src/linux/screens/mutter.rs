//! GNOME and Cinnamon, which took this over under another name.

use super::{Mode, Screen};
use kit::bus::{Bus, Value};
use windows::core::Result;

const NAMES: [(&str, &str); 2] = [("org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig"), ("org.cinnamon.Muffin.DisplayConfig", "/org/cinnamon/Muffin/DisplayConfig")];

#[derive(Clone, Debug, PartialEq)]
pub struct Desktop {
    name: &'static str,
    path: &'static str,
    /// It only takes changes from who knows its latest state.
    serial: u32,
    /// Whether places are counted in points that are as large as the scale says.
    pub counts_scale: bool,
}

pub fn read() -> Option<(Desktop, Vec<Screen>)> {
    let mut bus = Bus::session().ok()?;
    let (name, path) = NAMES.into_iter().find(|(name, _)| bus.has(name))?;
    let state = bus.ask(name, path, name, "GetCurrentState", &[]).ok()?;
    let (serial, counts_scale, screens) = understand(&state)?;
    Some((Desktop { name, path, serial, counts_scale }, screens))
}

fn understand(state: &[Value]) -> Option<(u32, bool, Vec<Screen>)> {
    const BY_PIXELS: i64 = 2;
    let [serial, monitors, places, about] = state else { return None };
    let number = |value: Option<&Value>| value.and_then(Value::as_int).unwrap_or(0) as i32;
    let screens = monitors.items().iter().filter_map(|one| {
        let [own, modes, about] = one.items() else { return None };
        let id = own.items().first()?.text();
        let place = places.items().iter().map(Value::items).find(|place| place.get(5).is_some_and(|all| all.items().iter().any(|one| one.items().first().is_some_and(|name| name.text() == id))))?;
        let modes = modes.items();
        let now = modes.iter().position(|mode| mode.items().get(6).and_then(|about| about.get("is-current")).is_some_and(Value::is_on))?;
        let scales = modes[now].items().get(5)?.items().iter().filter_map(Value::as_real).collect();
        let all = modes.iter().map(Value::items).map(|mode| Mode { id: mode[0].text(), size: (number(mode.get(1)), number(mode.get(2))), rate: mode.get(3).and_then(Value::as_real).unwrap_or(0.0) }).collect();
        let name = about.get("display-name").map(Value::text).filter(|name| !name.is_empty()).unwrap_or_else(|| super::name::of(&id));
        Some(Screen {
            name, modes: all, now, scales, id,
            scale: place.get(2)?.as_real()?,
            turned: number(place.get(3)) as u32,
            at: (number(place.first()), number(place.get(1))),
            is_main: place.get(4).is_some_and(Value::is_on),
        })
    }).collect();
    Some((u32::try_from(serial.as_int()?).ok()?, about.get("layout-mode").and_then(Value::as_int) != Some(BY_PIXELS), screens))
}

/// The desktop asks by itself whether it is to stay, and then writes it down.
pub fn apply(desktop: &Desktop, screens: &[Screen]) -> Result<()> {
    const FOR_GOOD: u32 = 2;
    let with = [desktop.serial.into(), FOR_GOOD.into(), places(screens), Value::options([])];
    Bus::session()?.ask(desktop.name, desktop.path, desktop.name, "ApplyMonitorsConfig", &with).map(drop)
}

/// Screens that show the same share one place.
fn places(screens: &[Screen]) -> Value {
    let mut all: Vec<(&Screen, Vec<Value>)> = Vec::new();
    for screen in screens {
        let own = Value::Group(vec![(&*screen.id).into(), (&*screen.mode().id).into(), Value::options([])]);
        match all.iter_mut().find(|(first, _)| first.at == screen.at) {
            Some((_, shown)) => shown.push(own),
            None => all.push((screen, vec![own])),
        }
    }
    let has_main = screens.iter().any(|screen| screen.is_main);
    Value::List("(iiduba(ssa{sv}))".into(), all.into_iter().enumerate().map(|(i, (first, shown))| {
        Value::Group(vec![first.at.0.into(), first.at.1.into(), first.scale.into(), first.turned.into(), (first.is_main || !has_main && i == 0).into(), Value::List("(ssa{sv})".into(), shown)])
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(of: &str, items: Vec<Value>) -> Value {
        Value::List(of.into(), items)
    }

    #[test]
    fn what_it_says_is_understood_and_said_again() {
        let mode = |id: &str, w: i32, h: i32, about: Value| Value::Group(vec![id.into(), w.into(), h.into(), 59.95.into(), 1.0.into(), list("d", vec![1.0.into(), 1.25.into()]), about]);
        let own = || Value::Group(["DP-1", "DEL", "U2720Q", "1"].map(Value::from).to_vec());
        let monitor = Value::Group(vec![own(), list("(siiddada{sv})", vec![mode("big", 3840, 2160, Value::options([])), mode("small", 1920, 1080, Value::options([("is-current", true.into())]))]), Value::options([("display-name", "Dell 27\"".into())])]);
        let place = Value::Group(vec![0.into(), 0.into(), 1.25.into(), 0u32.into(), true.into(), list("(ssss)", vec![own()]), Value::options([])]);
        let state = [7u32.into(), list("((ssss)a(siiddada{sv})a{sv})", vec![monitor]), list("(iiduba(ssss)a{sv})", vec![place]), Value::options([("layout-mode", 1u32.into())])];
        let (serial, counts_scale, screens) = understand(&state).unwrap();
        assert!(serial == 7 && counts_scale && screens.len() == 1);
        let screen = &screens[0];
        assert_eq!((&*screen.name, screen.now, screen.scale, &*screen.scales, screen.is_main), ("Dell 27\"", 1, 1.25, &[1.0, 1.25][..], true));
        let said = places(&screens);
        assert_eq!(said.kind(), "a(iiduba(ssa{sv}))");
        assert_eq!(said.items()[0].items()[5].items()[0].items()[1].text(), "small");
    }
}
