//! Rules that stand above the settings: for passwords, for signing in, and those that somebody set for the whole PC,
//! instead of `secpol.msc` and `gpedit.msc`.

use super::{ask, policies, registry, List};
use crate::policy::book;
use crate::regfile::{self, Step, Value};
use crate::rows::{Group, Row};
use kit::registry::{number, MACHINE};
use windows::Win32::NetworkManagement::NetManagement::*;

const DAY: u32 = 86_400;
const MINUTE: u32 = 60;
const EVER: u32 = u32::MAX;
const POLICIES: [&str; 4] = [
    r"HKEY_LOCAL_MACHINE\SOFTWARE\Policies",
    r"HKEY_CURRENT_USER\Software\Policies",
    r"HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies",
    r"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Policies",
];
/// Windows itself fills these, and nobody set them.
const USUAL: [&str; 6] = [r"\SystemCertificates", r"\Policies\System", r"\Policies\NonEnum", r"\Policies\Ratings", r"\Policies\DataCollection", r"\Policies\Attachments"];

const SYSTEM: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
/// Its name for the copy with administrator rights, its sign, how it is called and what it means, its key, its name, and its number for on.
const SWITCHES: [(&str, &str, &str, &str, &str, &str, u32); 6] = [
    ("no last name", "\u{E77B}", "Do not show who signed in last", "Whoever wants in has to know the name as well", SYSTEM, "dontdisplaylastusername", 1),
    ("three keys", "\u{E765}", "Ctrl+Alt+Del before signing in", "No program can fake the sign-in screen then", SYSTEM, "DisableCAD", 0),
    ("no lock screen", "\u{E72E}", "Skip the picture before signing in", "", r"SOFTWARE\Policies\Microsoft\Windows\Personalization", "NoLockScreen", 1),
    ("no restart", "\u{E777}", "Never restart for updates while somebody is signed in", "They wait until you restart yourself", r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU", "NoAutoRebootWithLoggedOnUsers", 1),
    ("sticks read only", "\u{E88E}", "Nothing can be written to sticks", "For all that are plugged in from now on", r"SYSTEM\CurrentControlSet\Control\StorageDevicePolicies", "WriteProtect", 1),
    ("no reports", "\u{E7BA}", "Send no reports about crashes", "", r"SOFTWARE\Policies\Microsoft\Windows\Windows Error Reporting", "Disabled", 1),
];

type Choices = &'static [(&'static str, u32)];
const LENGTHS: Choices = &[("Any", 0), ("6 characters", 6), ("8 characters", 8), ("10 characters", 10), ("12 characters", 12), ("14 characters", 14)];
const AGES: Choices = &[("For ever", EVER), ("A month", 30 * DAY), ("42 days", 42 * DAY), ("Three months", 90 * DAY), ("Half a year", 180 * DAY), ("A year", 365 * DAY)];
const OLD: Choices = &[("Right away", 0), ("After 3 others", 3), ("After 5 others", 5), ("After 10 others", 10), ("After 24 others", 24)];
const TRIES: Choices = &[("As many as you like", 0), ("3", 3), ("5", 5), ("10", 10), ("20", 20)];
const PAUSES: Choices = &[("5 minutes", 5 * MINUTE), ("10 minutes", 10 * MINUTE), ("15 minutes", 15 * MINUTE), ("30 minutes", 30 * MINUTE), ("An hour", 60 * MINUTE), ("Until an administrator helps", EVER)];

static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut groups = Vec::new();
    if let (Some(passwords), Some(tries)) = (modals::<USER_MODALS_INFO_0>(0), modals::<USER_MODALS_INFO_3>(3)) {
        let mut rows = vec![
            choice("\u{E8D7}", "A password needs at least", LENGTHS, passwords.usrmod0_min_passwd_len, "length"),
            choice("\u{E823}", "It is good for", AGES, passwords.usrmod0_max_passwd_age, "age"),
            choice("\u{E81C}", "An old one can be used again", OLD, passwords.usrmod0_password_hist_len, "old"),
            choice("\u{E72E}", "Wrong tries before an account is locked", TRIES, tries.usrmod3_lockout_threshold, "tries"),
        ];
        if tries.usrmod3_lockout_threshold > 0 {
            rows.push(choice("\u{E916}", "It stays locked for", PAUSES, tries.usrmod3_lockout_duration, "pause"));
        }
        groups.push(Group::new("Passwords of this PC", rows));
    }
    groups.push(Group::new("For everybody on this PC", SWITCHES.iter().map(|&(own, glyph, title, note, key, name, on)| {
        Row::switch(glyph, title, number(MACHINE, key, name) == Some(on), move |is_on| ask(&["rule", own, if is_on { "on" } else { "off" }])).note(note)
    }).collect()));
    groups.push(Group::new("Set by somebody or some program", set_already()));
    groups
}

fn choice(glyph: &'static str, title: &str, all: Choices, now: u32, name: &'static str) -> Row {
    let known = all.iter().position(|(_, value)| *value == now);
    let mut names: Vec<String> = all.iter().map(|(name, _)| name.to_string()).collect();
    names.extend(known.is_none().then(|| "Something of its own".to_string()));
    Row::pick(glyph, title, names, known.unwrap_or(all.len()), move |i| if let Some((_, value)) = all.get(i) {
        ask(&["rule", name, &value.to_string()]);
    })
}

/// Everything that stands where rules for the PC stand. Settings that such a rule is about cannot be changed elsewhere.
fn set_already() -> Vec<Row> {
    let (mut rows, mut count, mut known) = (Vec::new(), 0, Vec::new());
    for start in POLICIES {
        for step in regfile::all_of(start).unwrap_or_default() {
            let Step::Set(key, name, value) = step else { continue };
            if USUAL.iter().any(|usual| key[start.len()..].starts_with(usual) || key.contains(usual)) {
                continue;
            }
            count += 1;
            if let Some(at) = book().owner(&key, &name) {
                if !known.contains(&at) {
                    known.push(at);
                    let rule = &book().rules[at];
                    if LIST.fits(&rule.name) {
                        rows.push(Row::fold("\u{E8A5}", rule.name.clone(), false, move || policies::show(at)).note(policies::state_of(rule)));
                    }
                }
                continue;
            }
            let short = key.rsplit('\\').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" \u{203A} ");
            let title = if name.is_empty() { "(Default)".to_string() } else { name.clone() };
            if !LIST.fits(&format!("{key} {title}")) {
                continue;
            }
            rows.extend(LIST.entry(&format!("{key}\\{name}"), "\u{E8A5}", format!("{title}: {}", words(&value)), short, || {
                let (place, gone) = (key.clone(), Step::ValueGone(key.clone(), name.clone()));
                vec![
                    Row::button("", "See it in the registry", "Show", move || registry::show(&place)).note(key.clone()),
                    Row::careful("", "Take this rule away", "Remove", move || _ = registry::change(vec![gone.clone()])).note("Can be taken back on the page Registry"),
                ]
            }));
        }
    }
    if count > 12 {
        rows.insert(0, LIST.search("Any words"));
    }
    if count == 0 {
        rows.push(Row::value("\u{E73E}", "There are no other rules", ""));
    }
    rows
}

fn words(value: &Value) -> String {
    registry::shown(value).chars().take(60).collect()
}

fn modals<T: Copy>(level: u32) -> Option<T> {
    unsafe {
        let mut data = std::ptr::null_mut();
        let found = NetUserModalsGet(None, level, &mut data) == 0 && !data.is_null();
        let all = found.then(|| *data.cast::<T>());
        NetApiBufferFree(Some(data.cast()));
        all
    }
}

/// This runs with administrator rights.
pub fn set(what: &str, to: &str) -> bool {
    if let Some((.., key, name, on)) = SWITCHES.iter().find(|switch| switch.0 == what) {
        return match to {
            "on" => crate::admin::write_number(key, name, *on),
            // Without this one Windows asks for the three keys in a domain.
            "off" if what == "three keys" => crate::admin::write_number(key, name, 1),
            "off" => {
                crate::admin::remove(key, name);
                number(MACHINE, key, name).is_none()
            }
            _ => false,
        };
    }
    let listed = |all: Choices| to.parse().ok().filter(|value| all.iter().any(|(_, own)| own == value));
    let write = |level: u32, data: *const u8| unsafe { NetUserModalsSet(None, level, data, None) == 0 };
    match what {
        "length" | "age" | "old" => {
            let Some(mut all) = modals::<USER_MODALS_INFO_0>(0) else { return false };
            let (place, value) = match what {
                "length" => (&mut all.usrmod0_min_passwd_len, listed(LENGTHS)),
                "age" => (&mut all.usrmod0_max_passwd_age, listed(AGES)),
                _ => (&mut all.usrmod0_password_hist_len, listed(OLD)),
            };
            let Some(value) = value else { return false };
            *place = value;
            write(0, (&raw const all).cast())
        }
        "tries" | "pause" => {
            let Some(mut all) = modals::<USER_MODALS_INFO_3>(3) else { return false };
            let (place, value) = if what == "tries" { (&mut all.usrmod3_lockout_threshold, listed(TRIES)) } else { (&mut all.usrmod3_lockout_duration, listed(PAUSES)) };
            let Some(value) = value else { return false };
            *place = value;
            // Windows does not count longer than it locks.
            all.usrmod3_lockout_observation_window = all.usrmod3_lockout_observation_window.min(all.usrmod3_lockout_duration);
            write(3, (&raw const all).cast())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_rules_are_set() {
        for (what, to) in [("length", "7"), ("age", ""), ("tries", "-1"), ("something", "on"), ("no reports", "maybe")] {
            assert!(!set(what, to), "{what} {to}");
        }
    }

    #[test]
    fn this_pc_tells_its_rules() {
        assert!(modals::<USER_MODALS_INFO_0>(0).is_some_and(|all| all.usrmod0_min_passwd_len < 128));
        assert!(modals::<USER_MODALS_INFO_3>(3).is_some());
    }
}
