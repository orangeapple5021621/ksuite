//! The clock, how dates and numbers are written, and the keyboards for other languages.

use crate::admin::{self, quietly};
use crate::dates;
use crate::rows::{Group, Row};
use kit::registry::{lines, number, set_number, set_text, subkeys, text, values, MACHINE, USER};
use windows::core::*;
use windows::Win32::Foundation::{LPARAM, SYSTEMTIME};
use windows::Win32::Globalization::*;
use windows::Win32::System::SystemInformation::{GetLocalTime, SetLocalTime};
use windows::Win32::System::Time::*;

const LOCALE_SSHORTTIME: u32 = 0x79;
const FORMATS: &str = r"Control Panel\International";
const PROFILE: &str = r"Control Panel\International\User Profile";
const ZONES: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones";
const SERVICE: &str = r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
const LAYOUTS: &str = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
const DATES: [&str; 8] = ["dd/MM/yyyy", "d/M/yyyy", "M/d/yyyy", "MM/dd/yyyy", "dd.MM.yyyy", "dd-MM-yyyy", "yyyy-MM-dd", "d MMM yyyy"];
/// What stands before the fraction and between the thousands.
const NUMBERS: [(&str, &str); 4] = [(".", ","), (",", "."), (",", "\u{A0}"), (".", "'")];
const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const CLOCKS: &str = r"Control Panel\TimeDate\AdditionalClocks";
const LAYOUT_NAME: &str = "Layout Text";

pub fn read() -> Vec<Group> {
    let own = |name: &str| text(USER, FORMATS, name).unwrap_or_default();
    let now = unsafe { GetLocalTime() };
    let by_internet = text(MACHINE, SERVICE, "Type").as_deref() != Some("NoSync");
    let clock = format!("{}, {:02}:{:02}", dates::date(&now, Some("dddd, d MMMM yyyy")), now.wHour, now.wMinute);
    let mut rows = vec![
        Row::value("\u{E823}", "Now", clock),
        zone(),
        Row::switch("\u{E774}", "Set the clock by the internet", by_internet, |on| {
            admin::ask(&["clock by internet", if on { "yes" } else { "no" }]);
        }),
    ];
    rows.push(if by_internet {
        Row::button("\u{E895}", "Compare with the internet", "Do it now", || _ = admin::ask(&["internet clock"]))
    } else {
        let hint = "Year-month-day hour:minute";
        Row::field("\u{E823}", "Set the clock yourself", dates::stamp_local(&now), hint, |when| _ = admin::ask(&["clock", when]))
    });

    let halves = own("sShortTime").contains('h');
    // On this day every way to write it looks different.
    let example = SYSTEMTIME { wMonth: 3, wDay: 25, ..now };
    let shown = |pattern: &str| dates::date(&example, Some(pattern));
    let mut patterns: Vec<String> = DATES.map(String::from).to_vec();
    let pattern = own("sShortDate");
    if !patterns.contains(&pattern) {
        patterns.insert(0, pattern.clone());
    }
    let written = patterns.iter().map(|pattern| shown(pattern)).collect();
    let chosen = patterns.iter().position(|known| *known == pattern).unwrap_or(0);
    let signs = (own("sDecimal"), string_or(&own("sThousand"), "\u{A0}"));
    let number = NUMBERS.iter().position(|(point, comma)| *point == signs.0 && *comma == signs.1).unwrap_or(0);
    let first = own("iFirstDayOfWeek").parse::<usize>().unwrap_or(0).min(6);
    vec![
        Group::new("Clock", rows),
        Group::new("How things are written", vec![
            Row::pick("\u{E823}", "Time", vec!["19:30".into(), "7:30 PM".into()], halves as usize, |i| {
                set(LOCALE_SSHORTTIME, ["HH:mm", "h:mm tt"][i]);
                set(LOCALE_STIMEFORMAT, ["HH:mm:ss", "h:mm:ss tt"][i]);
            }),
            Row::pick("\u{E787}", "Date", written, chosen, move |i| set(LOCALE_SSHORTDATE, &patterns[i])),
            Row::pick("\u{E787}", "First day of the week", DAYS.map(String::from).to_vec(), first, |i| set(LOCALE_IFIRSTDAYOFWEEK, &i.to_string())),
            Row::pick("\u{E8EF}", "Numbers", NUMBERS.map(|(point, comma)| format!("1{comma}234{point}5")).to_vec(), number, |i| {
                set(LOCALE_SDECIMAL, NUMBERS[i].0);
                set(LOCALE_STHOUSAND, NUMBERS[i].1);
            }),
            country(),
        ]),
        Group::new("More clocks", clocks()),
        Group::new("Keyboards", keyboards()),
    ]
}

/// Two other places, shown under the calendar in the bar.
fn clocks() -> Vec<Row> {
    let zones = zones();
    let mut names = vec!["None".to_string()];
    names.extend(zones.iter().map(|zone| zone.1.clone()));
    let mut rows = Vec::new();
    for (which, title) in [("1", "A second clock"), ("2", "A third clock")] {
        let key = format!(r"{CLOCKS}\{which}");
        let now = (number(USER, &key, "Enable") == Some(1)).then(|| text(USER, &key, "TzRegKeyName")).flatten();
        let chosen = now.as_ref().and_then(|now| zones.iter().position(|zone| zone.2 == *now)).map_or(0, |at| at + 1);
        let (keys, own): (Vec<String>, String) = (zones.iter().map(|zone| zone.2.clone()).collect(), key.clone());
        rows.push(Row::pick("\u{E823}", title, names.clone(), chosen, move |i| {
            set_number(&own, "Enable", (i > 0) as u32);
            if i > 0 {
                set_text(&own, "TzRegKeyName", &keys[i - 1]);
                set_text(&own, "DisplayName", &place_of(&keys[i - 1]));
            }
        }));
        if now.is_some() {
            let name = text(USER, &key, "DisplayName").unwrap_or_default();
            rows.push(Row::field("", "Its name", name, "Such as a friend's town", move |name| set_text(&key, "DisplayName", name.trim())));
        }
    }
    rows
}

/// `Tokyo Standard Time` is only `Tokyo` for most people.
fn place_of(zone: &str) -> String {
    zone.trim_end_matches(" Standard Time").into()
}

fn string_or(text: &str, other: &str) -> String {
    if text.is_empty() { other } else { text }.to_string()
}

/// Programs that are open hear of it and use the new way at once.
fn set(what: u32, value: &str) {
    let _ = unsafe { SetLocaleInfoW(LOCALE_USER_DEFAULT, what, &HSTRING::from(value)) };
    crate::announce(w!("intl"));
}

/// How far each is from the middle, what it is called, and its name in Windows.
fn zones() -> Vec<(i32, String, String)> {
    let read = |i| {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        (unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } == 0).then_some(zone)
    };
    let mut zones: Vec<(i32, String, String)> = (0..).map_while(read).map(|zone| {
        let key = words(&zone.TimeZoneKeyName);
        let shown = text(MACHINE, &format!(r"{ZONES}\{key}"), "Display").unwrap_or_else(|| key.clone());
        (-zone.Bias, shown, key)
    }).collect();
    zones.sort();
    zones
}

fn zone() -> Row {
    let zones = zones();
    let mut now = DYNAMIC_TIME_ZONE_INFORMATION::default();
    unsafe { GetDynamicTimeZoneInformation(&mut now) };
    let key = words(&now.TimeZoneKeyName);
    let chosen = zones.iter().position(|zone| zone.2 == key).unwrap_or(0);
    let (names, keys): (Vec<String>, Vec<String>) = zones.into_iter().map(|zone| (zone.1, zone.2)).unzip();
    Row::pick("\u{E909}", "Time zone", names, chosen, move |i| _ = quietly("tzutil.exe", &["/s", &keys[i]]))
}

fn words(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

fn country() -> Row {
    let mut codes: Vec<String> = Vec::new();
    let mut now = [0u16; 16];
    unsafe {
        let _ = EnumSystemGeoNames(GEOCLASS_NATION.0 as u32, Some(collect), LPARAM(&raw mut codes as isize));
        GetUserDefaultGeoName(&mut now);
    }
    let name = |code: &str| {
        let mut units = [0u16; 128];
        unsafe { GetGeoInfoEx(&HSTRING::from(code), GEO_FRIENDLYNAME, Some(&mut units)) };
        words(&units)
    };
    let mut all: Vec<(String, String)> = codes.into_iter().map(|code| (name(&code), code)).filter(|(name, _)| !name.is_empty()).collect();
    all.sort();
    let now = words(&now);
    let chosen = all.iter().position(|(_, code)| *code == now).unwrap_or(0);
    let (names, codes): (Vec<String>, Vec<String>) = all.into_iter().unzip();
    Row::pick("\u{E707}", "Country", names, chosen, move |i| _ = unsafe { SetUserGeoName(&HSTRING::from(codes[i].as_str())) }).note("For local content in apps")
}

unsafe extern "system" fn collect(code: PCWSTR, into: LPARAM) -> BOOL {
    let code = code.to_string().unwrap_or_default();
    // The rest are numbers for parts of the world.
    if code.len() == 2 && code.chars().all(|c| c.is_ascii_alphabetic()) {
        (*(into.0 as *mut Vec<String>)).push(code);
    }
    true.into()
}

fn keyboards() -> Vec<Row> {
    let layout = |id: &str| text(MACHINE, &format!(r"{LAYOUTS}\{id}"), LAYOUT_NAME);
    // Such as `0409:00000409`: the language, then the keyboard. Other writing systems have longer names.
    let mut own: Vec<(String, String, String)> = Vec::new();
    for language in lines(USER, PROFILE, "Languages") {
        for tip in values(USER, &format!(r"{PROFILE}\{language}")) {
            if let Some((_, keyboard)) = tip.split_once(':') {
                let name = layout(keyboard).unwrap_or_else(|| "Its own way to write".into());
                own.push((language_name(&language), name, tip.clone()));
            }
        }
    }
    let only = own.len() < 2;
    let mut rows: Vec<Row> = own.iter().map(|(language, name, tip)| {
        let tip = tip.clone();
        let row = if only {
            Row::value("\u{E765}", language, "In use")
        } else {
            Row::careful("\u{E765}", language, "Remove", move || install(&tip, false))
        };
        row.note(name)
    }).collect();

    let mut all: Vec<(String, String)> = subkeys(MACHINE, LAYOUTS).into_iter().filter(|id| id.len() == 8).filter_map(|id| Some((layout(&id)?, format!("{}:{id}", &id[4..])))).collect();
    all.sort();
    all.insert(0, ("Choose\u{2026}".into(), String::new()));
    let (names, tips): (Vec<String>, Vec<String>) = all.into_iter().unzip();
    rows.push(Row::pick("\u{E710}", "Add a keyboard", names, 0, move |i| install(&tips[i], true)).note("Win+Space changes between them"));
    rows
}

fn language_name(tag: &str) -> String {
    let mut units = [0u16; 128];
    unsafe { GetLocaleInfoEx(&HSTRING::from(tag), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut units)) };
    string_or(&words(&units), tag)
}

fn install(tip: &str, on: bool) {
    windows_core::link!("input.dll" "system" fn InstallLayoutOrTip(tip: PCWSTR, flags: u32) -> BOOL);
    const UNINSTALL: u32 = 1;
    if !tip.is_empty() {
        let _ = unsafe { InstallLayoutOrTip(PCWSTR(HSTRING::from(tip).as_ptr()), if on { 0 } else { UNINSTALL }) };
    }
}

/// These three run with administrator rights.
pub fn set_clock(when: &str) -> bool {
    dates::read_parts(when).is_some_and(|time| unsafe { SetLocalTime(&time) }.is_ok())
}

pub fn follow_the_internet(on: bool) -> bool {
    admin::write_text(SERVICE, "Type", if on { "NTP" } else { "NoSync" }) && quietly("w32tm.exe", &["/config", "/update"])
}

pub fn ask_the_internet() -> bool {
    quietly("net.exe", &["start", "w32time"]);
    quietly("w32tm.exe", &["/resync", "/force"])
}
