//! Turns off what Windows does for Microsoft and not for the user: reports, advertising, suggestions and
//! work in the background. Updates, virus protection, the firewall and everything else that keeps the PC
//! safe stay exactly as they are.

mod lists;

use crate::change::{self, lines, number, text, Change, State};
use crate::machine::{self, Part};
use crate::packages;
use kit::registry::{self, string, subkeys, MACHINE as COMPUTER};
use lists::TOPICS;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::HKEY_USERS;
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

const POLICIES: &str = r"SOFTWARE\Policies\Microsoft\Windows";
const USER: &str = r"Software\Microsoft\Windows\CurrentVersion";
/// Of the user, but only for administrators to change.
const RULES: &str = r"Software\Policies";
const MANAGED: &str = r"SOFTWARE\Microsoft\PolicyManager\current";
const CONTROL: &str = r"SYSTEM\CurrentControlSet\Control";
const DISABLED: u32 = 4;
/// The topics that the user has switched off in Settings.
const WITHOUT: &str = "TuneWithout";

/// Closed apps that still have to be heard: alarms and messages.
const HEARD: [&str; 3] = ["Microsoft.WindowsAlarms_8wekyb3d8bbwe", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm", "TelegramMessengerLLP.TelegramDesktop_t4vj0pshhgkwm"];

/// Parts of Windows that it calls its own and does not offer to uninstall: advertising, the bar of people,
/// phone calls, the browser for exams, the screen of shop displays, the tools of the first Edge, and the
/// question whether to pin something to a Start menu that is gone. Signing in, safety and what helps people
/// to use the PC are not among them.
pub const SYSTEM_APPS: [&str; 7] = [
    "Microsoft.Windows.ContentDeliveryManager",
    "Microsoft.Windows.PeopleExperienceHost",
    "Microsoft.Windows.CallingShellApp",
    "Microsoft.Windows.SecureAssessmentBrowser",
    "Microsoft.Windows.AssignedAccessLockApp",
    "Microsoft.MicrosoftEdgeDevToolsClient",
    "Microsoft.Windows.PinningConfirmationDialog",
];
/// The topic of these.
pub const BACKGROUND: &str = "background";

/// Windows lets go of its own apps once they are listed here.
const ENDED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife";

/// What belongs together and has a switch of its own in Settings.
struct Topic {
    name: &'static str,
    parts: &'static [(When, Lists)],
}

/// Which PCs it is turned off on. The others would miss it.
#[derive(Clone, Copy, PartialEq)]
enum When {
    Always,
    /// It stays in one place.
    Desktop,
    /// Location is off anyway.
    Unlocated,
    NoOutlook,
    NoXbox,
    /// No phone and no other PC is linked with it.
    Alone,
    /// No company or school looks after it.
    AtHome,
    /// This key of the machine is there.
    Has(&'static str),
}

struct Lists {
    /// Below `POLICIES`.
    policies: &'static [(&'static str, &'static str, u32)],
    /// Elsewhere on the machine.
    values: &'static [(&'static str, &'static str, u32)],
    /// Of the user, below `USER`.
    own: &'static [(&'static str, &'static str, u32)],
    /// Of the user elsewhere.
    own_values: &'static [(&'static str, &'static str, u32)],
    texts: &'static [Text],
    services: &'static [&'static str],
    /// A star at the end stands for anything.
    tasks: &'static [&'static str],
    /// Records that begin with Windows.
    traces: &'static [&'static str],
    /// Rules of the user that Windows only reads where companies put them: their area, name and number.
    managed: &'static [(&'static str, &'static str, u32)],
}

const NONE: Lists = Lists { policies: &[], values: &[], own: &[], own_values: &[], texts: &[], services: &[], tasks: &[], traces: &[], managed: &[] };

struct Text {
    of_machine: bool,
    key: &'static str,
    name: &'static str,
    to: &'static str,
}

impl Text {
    const fn own(key: &'static str, name: &'static str, to: &'static str) -> Self {
        Self { of_machine: false, key, name, to }
    }

    const fn machine(key: &'static str, name: &'static str, to: &'static str) -> Self {
        Self { of_machine: true, key, name, to }
    }
}

impl When {
    /// Why it is left alone on this PC. Empty where there is nothing to say about it.
    fn hinders(self, user: &str) -> Option<&'static str> {
        let has = |names: &[&str]| !packages::full_names(names, user).is_empty();
        let (is_met, why) = match self {
            Self::Always => (true, ""),
            Self::Desktop => (!has_battery(), "Worth more on a laptop"),
            Self::Unlocated => (is_location_off(), "Location is on"),
            Self::NoOutlook => (string(COMPUTER, r"SOFTWARE\Classes\Outlook.Application\CurVer", "").is_none(), "Outlook needs it"),
            Self::NoXbox => (!has(&["Microsoft.GamingApp", "Microsoft.GamingServices", "Microsoft.XboxIdentityProvider"]), "Xbox needs it"),
            Self::Alone => (!has(&["Microsoft.YourPhone", "MicrosoftWindows.CrossDevice"]) && !shares_nearby(user), "Phone Link or nearby sharing needs it"),
            Self::AtHome => (!is_managed(), "This PC belongs to a company or school"),
            Self::Has(key) => (registry::has(COMPUTER, key), ""),
        };
        (!is_met).then_some(why)
    }
}

impl Lists {
    fn changes(&self, user: &str, tasks: &[String]) -> Vec<Change> {
        let below = |of_machine: bool, top: &'static str| move |(key, name, to): &(&str, &str, u32)| number(of_machine, &if top.is_empty() { key.to_string() } else { format!(r"{top}\{key}") }, name, *to);
        let traces = format!(r"{CONTROL}\WMI\Autologger");
        let known = subkeys(COMPUTER, &traces);
        let mut changes: Vec<Change> = self.policies.iter().map(below(true, POLICIES)).collect();
        changes.extend(self.values.iter().map(below(true, "")));
        changes.extend(self.own.iter().map(below(false, USER)));
        changes.extend(self.own_values.iter().map(|value| match *value {
            (key, name, to) if key.starts_with(RULES) => Change::Rule { key: format!(r"{user}\{key}"), name: name.into(), to },
            value => below(false, "")(&value),
        }));
        changes.extend(self.texts.iter().map(|one| text(one.of_machine, one.key, one.name, one.to)));
        changes.extend(self.services.iter().map(|name| Change::Service { name: name.to_string(), start: DISABLED }));
        changes.extend(self.tasks.iter().flat_map(|path| named_like(path, tasks)).map(Change::Task));
        changes.extend(self.traces.iter().filter(|name| known.iter().any(|key| key == *name)).map(|name| number(true, &format!(r"{traces}\{name}"), "Start", 0)));
        changes.extend(self.managed.iter().flat_map(|(area, name, to)| {
            let key = format!(r"{MANAGED}\{user}\{area}");
            // Windows ignores a rule that nobody claims to have set.
            [number(true, &key, name, *to), number(true, &key, &format!("{name}_ProviderSet"), 1)]
        }));
        changes
    }
}

fn named_like(path: &str, tasks: &[String]) -> Vec<String> {
    match path.strip_suffix('*') {
        Some(start) => tasks.iter().filter(|task| task.to_lowercase().starts_with(&start.to_lowercase())).cloned().collect(),
        None => vec![path.into()],
    }
}

/// One thing to turn off, or that stays for a reason.
struct Item {
    topic: &'static str,
    change: Change,
    stays: Option<&'static str>,
}

/// Everything there is to turn off, for the user with this number.
fn items(user: &str) -> Vec<Item> {
    let (tasks, mut all) = (change::tasks(), Vec::new());
    for topic in &TOPICS {
        for (when, lists) in topic.parts {
            let stays = when.hinders(user);
            if stays != Some("") {
                all.extend(lists.changes(user, &tasks).into_iter().map(|change| Item { topic: topic.name, change, stays }));
            }
        }
    }
    let mut more = vec![lines(true, &format!(r"{POLICIES}\AppPrivacy"), "LetAppsRunInBackground_ForceAllowTheseApps", &HEARD)];
    // With this much memory, Windows gives every service a program of its own: some fifty more. Twice what
    // is there leaves room for more memory later.
    more.extend(memory().map(|kilobytes| number(true, CONTROL, "SvcHostSplitThresholdInKB", kilobytes.saturating_mul(2))));
    more.extend(packages::full_names(&SYSTEM_APPS, user).iter().map(|name| Change::Key(format!(r"{ENDED}\{user}\{name}"))));
    all.extend(more.into_iter().map(|change| Item { topic: BACKGROUND, change, stays: None }));
    all
}

fn wanted(user: &str, of_machine: bool, is_meant: impl Fn(&str) -> bool) -> Vec<Change> {
    items(user).into_iter().filter(|item| item.stays.is_none() && item.change.is_of_machine() == of_machine && is_meant(item.topic)).map(|item| item.change).collect()
}

pub fn all() -> Vec<&'static str> {
    TOPICS.iter().map(|topic| topic.name).collect()
}

/// Reads names with commas between them. Nothing stands for all of them.
pub fn named(names: &str) -> Option<Vec<&'static str>> {
    if names.is_empty() {
        return Some(all());
    }
    names.split(',').map(|name| all().into_iter().find(|known| *known == name)).collect()
}

/// The topics that are not left out by this user.
fn chosen(user: &str) -> Vec<&'static str> {
    let without = registry::text(HKEY_USERS, &format!(r"{user}\{}", crate::install::ENTRY), WITHOUT).unwrap_or_default();
    all().into_iter().filter(|name| !without.split(',').any(|left_out| left_out == *name)).collect()
}

/// Remembers what the user wants, so that an update keeps to it.
pub fn choose(topics: &[&'static str], on: bool) {
    let user = kit::program::own_user().unwrap_or_default();
    let before = chosen(&user);
    let left_out = all().into_iter().filter(|name| if topics.contains(name) { !on } else { !before.contains(name) });
    registry::set_text(crate::install::ENTRY, WITHOUT, &left_out.collect::<Vec<_>>().join(","));
}

/// Turns off what needs an administrator. `topics` are those that somebody has just asked for; without them, everything
/// is meant that the user has not left out and nobody has turned on again.
pub fn turn_off(user: &str, topics: Option<&[&str]>) -> std::io::Result<()> {
    turn_off_all(|is_meant| wanted(user, true, is_meant), &chosen(user), topics, &Part::Tune.record(), &kept_by_machine())
}

/// The same for the settings of whoever runs this.
pub fn turn_off_own(topics: Option<&[&str]>) -> bool {
    let user = kit::program::own_user().unwrap_or_default();
    let done = turn_off_all(|is_meant| wanted(&user, false, is_meant), &chosen(&user), topics, &own_record(), &kept_by_user());
    tell_programs();
    done.is_ok()
}

fn turn_off_all(wanted: impl Fn(&dyn Fn(&str) -> bool) -> Vec<Change>, chosen: &[&str], topics: Option<&[&str]>, record: &Path, note: &Path) -> std::io::Result<()> {
    let mut kept = Kept::read(note);
    let changes = wanted(&|topic| topics.unwrap_or(chosen).contains(&topic));
    if topics.is_some() {
        changes.iter().for_each(|change| _ = kept.places.remove(&change.place()));
    }
    let changes: Vec<Change> = changes.into_iter().filter(|change| !kept.places.contains(&change.place())).collect();
    if changes.is_empty() && !record.exists() {
        return Ok(());
    }
    let places: Vec<String> = changes.iter().map(Change::place).collect();
    kept.locked.retain(|place| !places.contains(place));
    kept.handled.extend(places);
    kept.locked.extend(change::make(&changes, record)?.iter().map(Change::place));
    kept.build = build();
    kept.write(note)
}

/// Gives back what needs an administrator. Returns whether that was all of it.
pub fn give_back(user: &str, topics: &[&str]) -> bool {
    give_back_all(user, true, topics, &Part::Tune.record(), &kept_by_machine())
}

/// The same for the settings of whoever runs this.
pub fn give_back_own(topics: &[&str]) {
    give_back_all(&kit::program::own_user().unwrap_or_default(), false, topics, &own_record(), &kept_by_user());
    tell_programs();
}

fn give_back_all(user: &str, of_machine: bool, topics: &[&str], record: &Path, note: &Path) -> bool {
    let all = items(user).into_iter().filter(|item| item.change.is_of_machine() == of_machine);
    let (these, others): (Vec<Item>, Vec<Item>) = all.partition(|item| topics.contains(&item.topic));
    let [these, others] = [these, others].map(|items| items.iter().map(|item| item.change.place()).collect::<HashSet<String>>());
    // What only an older version has turned off belongs to no topic, and goes with the last of them.
    let is_last = change::noted(record).is_disjoint(&others);
    change::undo_where(record, |place| is_last || these.contains(place));
    if is_last {
        let _ = std::fs::remove_file(note);
    } else {
        let mut kept = Kept::read(note);
        [&mut kept.handled, &mut kept.places, &mut kept.locked].into_iter().for_each(|places| places.retain(|place| !these.contains(place)));
        let _ = kept.write(note);
    }
    is_last
}

/// Runs as Windows itself at every sign-in.
pub fn keep_up(user: &str) {
    if Part::Tune.record().exists() {
        keep_all_up(&wanted(user, true, |_| true), &Part::Tune.record(), &kept_by_machine());
    }
}

/// The same for the settings and apps of whoever runs this.
pub fn keep_up_own() {
    if own_record().exists() {
        let user = kit::program::own_user().unwrap_or_default();
        keep_all_up(&wanted(&user, false, |_| true), &own_record(), &kept_by_user());
        let ended = subkeys(COMPUTER, &format!(r"{ENDED}\{user}"));
        if packages::full_names(&SYSTEM_APPS, &user).iter().any(|name| ended.contains(name)) {
            let _ = packages::remove(&SYSTEM_APPS, &kit::settings::folder().join(crate::install::TUNED));
        }
    }
}

/// Windows turns things on again when it updates itself, and that is taken back. What is on again without an update
/// was wanted by somebody.
fn keep_all_up(changes: &[Change], record: &Path, note: &Path) {
    let (noted, mut kept, build) = (change::noted(record), Kept::read(note), build());
    let is_back = |change: &&Change| {
        let place = change.place();
        (noted.contains(&place) || kept.handled.contains(&place)) && !kept.places.contains(&place) && !kept.locked.contains(&place) && change.state() == State::Open
    };
    let back: Vec<Change> = changes.iter().filter(is_back).cloned().collect();
    if kept.build.is_empty() || kept.build == build {
        kept.places.extend(back.iter().map(Change::place));
    } else {
        let _ = change::make(&back, record);
    }
    kept.build = build;
    let _ = kept.write(note);
}

/// What is known from the last time.
#[derive(Default)]
struct Kept {
    /// The Windows that was here then.
    build: String,
    /// Was to be turned off, also if it was off already or this Windows did not have it.
    handled: HashSet<String>,
    /// Turned on again by somebody.
    places: HashSet<String>,
    /// Windows lets nobody change these.
    locked: HashSet<String>,
}

impl Kept {
    fn read(file: &Path) -> Self {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let (build, rest) = text.split_once('\n').unwrap_or((&text, ""));
        let mut all = Self { build: build.into(), ..Default::default() };
        for (kind, place) in rest.lines().filter_map(|line| line.split_once('\t')) {
            match kind {
                "handled" => all.handled.insert(place.into()),
                "kept" => all.places.insert(place.into()),
                "locked" => all.locked.insert(place.into()),
                _ => false,
            };
        }
        all
    }

    fn write(&self, file: &Path) -> std::io::Result<()> {
        let named = [("handled", &self.handled), ("kept", &self.places), ("locked", &self.locked)];
        let mut lines: Vec<String> = named.iter().flat_map(|(kind, places)| places.iter().map(move |place| format!("{kind}\t{place}"))).collect();
        lines.sort_unstable();
        lines.insert(0, self.build.clone());
        std::fs::write(file, lines.join("\n"))
    }
}

/// Grows with every update of Windows.
fn build() -> String {
    const VERSION: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    format!("{}.{}", string(COMPUTER, VERSION, "CurrentBuildNumber").unwrap_or_default(), registry::number(COMPUTER, VERSION, "UBR").unwrap_or(0))
}

/// Everything there is to turn off and how it stands, a line each: the topic, the state, the kind of thing, its name and
/// more about it. Settings reads this.
pub fn list() -> String {
    let user = kit::program::own_user().unwrap_or_default();
    let mut kept = Kept::read(&kept_by_machine());
    let own = Kept::read(&kept_by_user());
    kept.locked.extend(own.locked);
    kept.handled.extend(own.handled);
    let mut noted = change::noted(&Part::Tune.record());
    noted.extend(change::noted(&own_record()));
    let line = |item: &Item| {
        let (kind, name, about) = item.change.described();
        let is_noted = noted.contains(&item.change.place());
        let state = match (item.change.state(), item.stays) {
            (State::Missing, _) if !is_noted => return None,
            (_, Some(why)) => return Some(format!("{}\tstays\t{kind}\t{name}\t{why}\n", item.topic)),
            // Some tasks can only be seen by an administrator.
            (State::Done | State::Missing, _) => "off",
            (State::Open, _) if kept.locked.contains(&item.change.place()) => "locked",
            (State::Open, _) if is_noted || kept.handled.contains(&item.change.place()) => "back",
            (State::Open, _) => "on",
        };
        Some(format!("{}\t{state}\t{kind}\t{name}\t{about}\n", item.topic))
    };
    items(&user).iter().filter_map(line).collect()
}

/// How many things this version could turn off that are still on, among the topics that are wanted.
pub fn still_on() -> usize {
    let (user, all) = (kit::program::own_user().unwrap_or_default(), list());
    let chosen = chosen(&user);
    all.lines().filter(|line| line.split_once('\t').is_some_and(|(topic, rest)| chosen.contains(&topic) && rest.starts_with("on\t"))).count()
}

fn own_record() -> PathBuf {
    kit::settings::folder().join(crate::install::TUNED_VALUES)
}

fn kept_by_user() -> PathBuf {
    kit::settings::folder().join(crate::install::TUNED_KEPT)
}

fn kept_by_machine() -> PathBuf {
    machine::folder().join("tune kept.txt")
}

/// Programs that start from now on see the new variables.
fn tell_programs() {
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(w!("Environment").0 as isize), SMTO_ABORTIFHUNG, 200, None) };
}

fn has_battery() -> bool {
    const NONE: u8 = 128;
    let mut power = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut power) }.is_ok() && power.BatteryFlag & NONE == 0
}

/// The memory that Windows can use, in kilobytes.
fn memory() -> Option<u32> {
    let mut about = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut about) }.ok()?;
    u32::try_from(about.ullTotalPhys / 1024).ok().filter(|kilobytes| *kilobytes > 0)
}

fn is_location_off() -> bool {
    string(COMPUTER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location", "Value").is_some_and(|value| value == "Deny")
}

fn shares_nearby(user: &str) -> bool {
    registry::number(HKEY_USERS, &format!(r"{user}\{USER}\CDP"), "NearShareChannelUserAuthzPolicy").is_some_and(|with| with != 0)
}

fn is_managed() -> bool {
    string(COMPUTER, r"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters", "Domain").is_some_and(|domain| !domain.is_empty())
        || !subkeys(COMPUTER, r"SYSTEM\CurrentControlSet\Control\CloudDomainJoin\JoinInfo").is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn everything() -> Vec<Item> {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        items("S-1-5-21-1")
    }

    #[test]
    fn what_keeps_a_pc_safe_is_left_alone() {
        let all: String = everything().iter().map(|item| format!("{:?}", item.change)).collect();
        for word in ["Secure-Boot", "WinDefend", "Windows Defender", "MpsSvc", "BFE", "wuauserv", "UsoSvc", "AUOptions", "NoAutoUpdate", "EnableVirtualizationBasedSecurity", "HypervisorEnforced", "PhishingProtection", "webthreatdef", "WpcMonSvc", "FamilySafety", "Hotpatch", "ReconcileFeatures", "SmartScreen"] {
            assert!(!all.contains(word), "{word}");
        }
    }

    #[test]
    fn nothing_is_there_twice() {
        let mut seen = HashSet::new();
        for item in everything() {
            assert!(seen.insert(item.change.place()), "{}", item.change.place());
        }
    }

    #[test]
    fn services_share_programs_on_every_pc() {
        let kilobytes = memory().unwrap();
        assert!(kilobytes >= 1 << 20, "{kilobytes}");
    }

    #[test]
    fn topics_have_names() {
        assert_eq!(named("ads,ai"), Some(vec!["ads", "ai"]));
        assert_eq!(named("").unwrap().len(), TOPICS.len());
        assert!(named("ads,").is_none() && named("adverts").is_none());
        assert!(TOPICS.iter().any(|topic| topic.name == BACKGROUND));
    }

    #[test]
    fn a_star_stands_for_the_rest_of_a_name() {
        let tasks = [r"\SoftLanding\S-1\a".to_string(), r"\NvTmRep_1".into(), r"\Other".into()];
        assert_eq!(named_like(r"\softlanding\*", &tasks), [r"\SoftLanding\S-1\a"]);
        assert_eq!(named_like(r"\Never seen", &tasks), [r"\Never seen"]);
        assert!(named_like(r"\Nothing*", &tasks).is_empty());
    }

    #[test]
    fn an_update_of_windows_is_told_from_a_person() {
        const KEY: &str = r"Software\ksuite tune test";
        let folder = std::env::temp_dir().join(format!("ksetup tune {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (record, note) = (folder.join("record.txt"), folder.join("kept.txt"));
        let changes = [number(false, KEY, "a", 0), number(false, KEY, "b", 0), number(false, KEY, "never made", 0)];
        let is = |name: &str| registry::number(registry::USER, KEY, name);
        turn_off_all(|_| changes[..2].to_vec(), &["ads"], None, &record, &note).unwrap();
        assert_eq!((is("a"), is("b")), (Some(0), Some(0)));

        // Somebody turns the first on again.
        registry::set_number(KEY, "a", 1);
        keep_all_up(&changes, &record, &note);
        assert_eq!((is("a"), is("never made")), (Some(1), None));

        // An update turns on both.
        registry::set_number(KEY, "b", 1);
        let before = std::fs::read_to_string(&note).unwrap().replace(&build(), "1.0");
        std::fs::write(&note, before).unwrap();
        keep_all_up(&changes, &record, &note);
        assert_eq!((is("a"), is("b"), is("never made")), (Some(1), Some(0), None));

        // Installing again respects that, and asking for it does not.
        turn_off_all(|_| changes[..2].to_vec(), &["ads"], None, &record, &note).unwrap();
        assert_eq!(is("a"), Some(1));
        turn_off_all(|_| changes[..2].to_vec(), &["ads"], Some(&["ads"]), &record, &note).unwrap();
        assert_eq!(is("a"), Some(0));
        let mut kept = Kept::read(&note);
        assert!(kept.places.is_empty() && kept.locked.is_empty() && kept.handled.len() == 2 && kept.build == build());
        kept.locked.insert("value\tx".into());
        kept.places.insert("value\ty".into());
        kept.write(&note).unwrap();
        let kept = Kept::read(&note);
        assert!(kept.locked.contains("value\tx") && kept.locked.len() == 1 && kept.places.contains("value\ty") && kept.places.len() == 1);

        change::undo_where(&record, |place| place.ends_with("\ta"));
        assert_eq!((is("a"), is("b")), (None, Some(0)));
        change::undo(&record);
        assert_eq!(is("b"), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
