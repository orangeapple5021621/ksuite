//! Menus that other programs have on offer, shown as our own.
//! https://github.com/gnustep/libs-dbuskit/blob/master/Bundles/DBusMenu/com.canonical.dbusmenu.xml

use kit::bus::{Bus, Value};
use kit::popup::{self, Item, Mark};
use kit::Win;
use std::time::Duration;
use windows::core::Result;
use windows::Win32::Foundation::POINT;

const MENU: &str = "com.canonical.dbusmenu";
/// A program that is busy must not hold up the bar for longer.
const PATIENCE: Duration = Duration::from_millis(900);
const WHOLE: i32 = 0;

/// Shows the menu of `service` and tells it what was chosen.
pub fn show(win: Win, at: POINT, service: &str, path: &str) -> Result<()> {
    let mut bus = Bus::session()?;
    // Many only write down what belongs there once somebody is about to look.
    let _ = bus.ask_for(PATIENCE, service, path, MENU, "AboutToShow", &[WHOLE.into()]);
    let every_level = Value::Int(-1);
    let layout = bus.ask_for(PATIENCE, service, path, MENU, "GetLayout", &[WHOLE.into(), every_level, Value::texts([])])?;
    let items = layout.get(1).map(items).unwrap_or_default();
    if let Some(chosen) = popup::show(win, at, items) {
        let when = (kit::clock::now() & u32::MAX as u64) as u32;
        bus.tell(service, path, MENU, "Event", &[Value::Int(chosen as i32), "clicked".into(), Value::any(Value::Int(0)), when.into()])?;
    }
    Ok(())
}

/// What lies in an entry: each is its number, what is said about it, and what lies in it.
fn items(of: &Value) -> Vec<Item> {
    of.items().get(2).map(Value::items).unwrap_or_default().iter().filter_map(|entry| item(entry.inner())).collect()
}

fn item(entry: &Value) -> Option<Item> {
    let (id, about) = (entry.items().first()?.as_int()?, entry.items().get(1)?);
    let is_off = |name: &str| about.get(name).is_some_and(|value| *value == Value::Flag(false));
    if is_off("visible") {
        return None;
    }
    let text = |name: &str| about.get(name).map(Value::text).unwrap_or_default();
    let label = plain(&text("label"));
    if text("type") == "separator" || label.is_empty() {
        return Some(Item::line());
    }
    let mark = match &*text("toggle-type") {
        "checkmark" => Mark::Tick,
        "radio" => Mark::Dot,
        _ => Mark::None,
    };
    let is_on = about.get("toggle-state").and_then(Value::as_int) == Some(1);
    let item = Item::new(id as u32, label).off(is_off("enabled")).mark(mark, is_on);
    let inside = items(entry);
    Some(if inside.is_empty() { item } else { item.with(inside) })
}

/// Without the signs before the letters that can be pressed.
fn plain(label: &str) -> String {
    label.replace("__", "\u{0}").replace('_', "").replace('\u{0}', "_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_of_others_are_understood() {
        let entry = |id: i32, about: Vec<(&'static str, Value)>, inside: Vec<Value>| Value::Group(vec![id.into(), Value::options(about), Value::List("v".into(), inside.into_iter().map(Value::any).collect())]);
        let root = entry(0, vec![], vec![
            entry(1, vec![("label", "_Show a__b".into())], vec![]),
            entry(2, vec![("type", "separator".into())], vec![]),
            entry(3, vec![("label", "Hidden".into()), ("visible", false.into())], vec![]),
            entry(4, vec![("label", "More".into())], vec![entry(5, vec![("label", "Deep".into()), ("enabled", false.into())], vec![])]),
        ]);
        let all = items(&root);
        assert_eq!(all.iter().map(|item| (item.id, item.name.as_str(), item.is_line())).collect::<Vec<_>>(), [(1, "Show a_b", false), (0, "", true), (4, "More", false)]);
    }
}
