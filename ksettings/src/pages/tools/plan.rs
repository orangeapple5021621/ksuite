//! Every single setting of the power plan in use, also those that Windows keeps to itself.

use super::List;
use crate::rows::{Group, Row};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::core::GUID;
use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Power::*;
use windows::Win32::System::SystemServices::NO_SUBGROUP_GUID;

const HIDDEN: u32 = 1;

static LIST: List = List::new();
static EVERYTHING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
struct Setting {
    plan: GUID,
    group: GUID,
    id: GUID,
}

#[derive(PartialEq, Debug)]
enum Kind {
    /// One of these, by its place.
    Choice(Vec<String>),
    /// From, to, in steps of, and what it counts.
    Number(u32, u32, u32, String),
}

pub fn read() -> Vec<Group> {
    let everything = EVERYTHING.load(Relaxed);
    let mut head = vec![LIST.search("Such as processor, USB or sleep")];
    head.push(Row::switch("\u{E7BA}", "Show what Windows hides", everything, |on| EVERYTHING.store(on, Relaxed)).note("Some of these can make the PC slow, hot or loud"));
    let Some(plan) = super::super::power::active() else { return vec![Group::new("", head)] };
    let on_battery = super::super::power::battery().is_some();
    let mut groups = vec![Group::new("", head)];
    let subgroups = std::iter::once(NO_SUBGROUP_GUID).chain(all(&plan, None));
    for group in subgroups {
        let title = if group == NO_SUBGROUP_GUID { "Other".into() } else { words(|buffer, size| unsafe { PowerReadFriendlyName(None, Some(&plan), Some(&group), None, buffer, size) }) };
        let settings = all(&plan, Some(&group)).into_iter().map(|id| Setting { plan, group, id });
        let shown = settings.filter(|setting| everything || !setting.is_hidden());
        let rows: Vec<Row> = shown.filter_map(|setting| {
            let name = setting.name();
            LIST.fits(&format!("{title} {name}")).then(|| setting.rows(name, on_battery))
        }).flatten().collect();
        if !rows.is_empty() {
            groups.push(Group::new(&title, rows));
        }
    }
    // Those without a group read best at the end.
    if groups.get(1).is_some_and(|group| group.title == "Other") {
        let other = groups.remove(1);
        groups.push(other);
    }
    groups.push(Group::new("The whole plan", vec![Row::careful("\u{E72C}", "Set this plan back to how it came", "Set back", move || unsafe {
        let _ = PowerRestoreIndividualDefaultPowerScheme(&plan);
        let _ = PowerSetActiveScheme(None, Some(&plan));
    })]));
    groups
}

/// The groups of a plan, or the settings in one of them.
fn all(plan: &GUID, group: Option<&GUID>) -> Vec<GUID> {
    let what = if group.is_some() { ACCESS_INDIVIDUAL_SETTING } else { ACCESS_SUBGROUP };
    let one = |i| {
        let (mut id, mut size) = (GUID::default(), size_of::<GUID>() as u32);
        let read = unsafe { PowerEnumerate(None, Some(plan), group.map(|group| group as *const GUID), what, i, Some((&raw mut id).cast()), &mut size) };
        (read == ERROR_SUCCESS).then_some(id)
    };
    (0..).map_while(one).collect()
}

/// Asks for a text the way all of these functions want it: first its length, then itself.
fn words(ask: impl Fn(Option<*mut u8>, &mut u32) -> WIN32_ERROR) -> String {
    let mut size = 0;
    let _ = ask(None, &mut size);
    let mut units = vec![0u16; size as usize / 2 + 1];
    let read = ask(Some(units.as_mut_ptr().cast()), &mut size);
    units.truncate(if read == ERROR_SUCCESS { size as usize / 2 } else { 0 });
    String::from_utf16_lossy(&units).trim_end_matches('\0').trim().into()
}

impl Setting {
    fn is_hidden(&self) -> bool {
        unsafe { PowerReadSettingAttributes(Some(&self.group), Some(&self.id)) & HIDDEN != 0 }
    }

    fn name(&self) -> String {
        words(|buffer, size| unsafe { PowerReadFriendlyName(None, Some(&self.plan), Some(&self.group), Some(&self.id), buffer, size) })
    }

    fn about(&self) -> String {
        words(|buffer, size| unsafe { PowerReadDescription(None, Some(&self.plan), Some(&self.group), Some(&self.id), buffer, size) })
    }

    fn kind(&self) -> Option<Kind> {
        let (group, id) = (Some(&self.group as *const GUID), Some(&self.id as *const GUID));
        let option = |i| {
            let name = words(|buffer, size| unsafe { PowerReadPossibleFriendlyName(None, group, id, i, buffer, size) });
            (!name.is_empty()).then_some(name)
        };
        if !unsafe { PowerIsSettingRangeDefined(group, id) } {
            let options: Vec<String> = (0..64).map_while(option).collect();
            return (!options.is_empty()).then_some(Kind::Choice(options));
        }
        let (mut from, mut to, mut step) = (0, 0, 1);
        unsafe {
            (PowerReadValueMin(None, group, id, &mut from) == ERROR_SUCCESS && PowerReadValueMax(None, group, id, &mut to) == ERROR_SUCCESS).then_some(())?;
            let _ = PowerReadValueIncrement(None, group, id, &mut step);
        }
        let unit = words(|buffer, size| unsafe { PowerReadValueUnitsSpecifier(None, group, id, buffer, size) });
        Some(Kind::Number(from, to, step.max(1), unit))
    }

    fn value(&self, on_battery: bool) -> Option<u32> {
        let mut value = 0;
        let (plan, group, id) = (Some(&self.plan as *const GUID), Some(&self.group as *const GUID), Some(&self.id as *const GUID));
        let read = unsafe { if on_battery { WIN32_ERROR(PowerReadDCValueIndex(None, plan, group, id, &mut value)) } else { PowerReadACValueIndex(None, plan, group, id, &mut value) } };
        (read == ERROR_SUCCESS).then_some(value)
    }

    fn set(&self, on_battery: bool, value: u32) {
        unsafe {
            if on_battery {
                let _ = PowerWriteDCValueIndex(None, &self.plan, Some(&self.group), Some(&self.id), value);
            } else {
                let _ = PowerWriteACValueIndex(None, &self.plan, Some(&self.group), Some(&self.id), value);
            }
            let _ = PowerSetActiveScheme(None, Some(&self.plan));
        }
    }

    fn rows(self, name: String, has_battery: bool) -> Vec<Row> {
        let Some(kind) = self.kind() else { return Vec::new() };
        let row = |title: &str, on_battery| -> Option<Row> {
            let value = self.value(on_battery)?;
            Some(match &kind {
                Kind::Choice(options) => Row::pick("", title, options.clone(), (value as usize).min(options.len() - 1), move |i| self.set(on_battery, i as u32)),
                Kind::Number(from, to, step, unit) => {
                    let (from, to, step) = (*from, *to, *step);
                    let act = move |text: &str| if let Some(value) = fitted(text, from, to, step) { self.set(on_battery, value) };
                    let unit = unit.to_lowercase();
                    let range = if to < u32::MAX { format!("{from} to {to} {unit}") } else if unit.is_empty() { unit } else { format!("In {unit}") };
                    Row::field("", title, value.to_string(), "A number", act).note(range.trim_end())
                }
            })
        };
        if !has_battery {
            return row(&name, false).map(|row| if row.note.is_empty() { row.note(self.about()) } else { row }).into_iter().collect();
        }
        LIST.entry(&format!("{:?}", self.id), "", name, self.about(), || [row("Plugged in", false), row("On battery", true)].into_iter().flatten().collect())
    }
}

/// The nearest value that is allowed.
fn fitted(text: &str, from: u32, to: u32, step: u32) -> Option<u32> {
    let digits: String = text.trim().chars().take_while(char::is_ascii_digit).collect();
    let value = digits.parse::<u64>().ok()?.clamp(from.into(), to.into()) as u32;
    Some(from + (value - from + step / 2) / step * step).map(|value| if value > to { value - step } else { value })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_fitted() {
        assert_eq!([fitted("7", 0, 100, 5), fitted("8 %", 0, 100, 5), fitted("300", 0, 100, 1), fitted("x", 0, 1, 1)], [Some(5), Some(10), Some(100), None]);
        assert_eq!(fitted("4294967295", 0, u32::MAX, 1), Some(u32::MAX));
        assert_eq!(fitted("11", 1, 12, 7), Some(8));
    }

    #[test]
    fn the_plan_tells_about_itself() {
        let plan = super::super::super::power::active().unwrap();
        let groups = all(&plan, None);
        assert!(groups.len() > 4);
        let settings: Vec<Setting> = groups.iter().flat_map(|group| all(&plan, Some(group)).into_iter().map(|id| Setting { plan, group: *group, id })).collect();
        assert!(settings.len() > 20 && settings.iter().any(|setting| setting.is_hidden()) && settings.iter().any(|setting| !setting.is_hidden()));
        let named = settings.iter().filter(|setting| !setting.name().is_empty() && setting.kind().is_some() && setting.value(false).is_some()).count();
        assert!(named * 10 > settings.len() * 9, "{named} of {}", settings.len());
        assert!(settings.iter().any(|setting| matches!(setting.kind(), Some(Kind::Number(0, 100, _, unit)) if unit == "%")));
    }
}
