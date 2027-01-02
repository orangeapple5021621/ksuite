//! What clocks show at a moment, here and elsewhere. Moments are milliseconds since 1970. The rules for summer time
//! come from the files of zones that every Linux has.

use crate::places::day_number;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::SYSTEMTIME;

const DAY: i64 = 86_400;
const FOLDERS: [&str; 3] = ["/usr/share/zoneinfo", "/usr/lib/zoneinfo", "/etc/zoneinfo"];

/// Windows' names for zones, which the places are written down with, and everybody else's.
const ZONES: [(&str, &str); 77] = [
    ("Hawaiian Standard Time", "Pacific/Honolulu"),
    ("Alaskan Standard Time", "America/Anchorage"),
    ("Pacific Standard Time", "America/Los_Angeles"),
    ("Pacific Standard Time (Mexico)", "America/Tijuana"),
    ("US Mountain Standard Time", "America/Phoenix"),
    ("Mountain Standard Time", "America/Denver"),
    ("Central Standard Time", "America/Chicago"),
    ("Central Standard Time (Mexico)", "America/Mexico_City"),
    ("Canada Central Standard Time", "America/Regina"),
    ("Central America Standard Time", "America/Guatemala"),
    ("Eastern Standard Time", "America/New_York"),
    ("Eastern Standard Time (Mexico)", "America/Cancun"),
    ("SA Pacific Standard Time", "America/Bogota"),
    ("Cuba Standard Time", "America/Havana"),
    ("Venezuela Standard Time", "America/Caracas"),
    ("SA Western Standard Time", "America/La_Paz"),
    ("Atlantic Standard Time", "America/Halifax"),
    ("Pacific SA Standard Time", "America/Santiago"),
    ("Newfoundland Standard Time", "America/St_Johns"),
    ("E. South America Standard Time", "America/Sao_Paulo"),
    ("Argentina Standard Time", "America/Argentina/Buenos_Aires"),
    ("Montevideo Standard Time", "America/Montevideo"),
    ("Paraguay Standard Time", "America/Asuncion"),
    ("Greenland Standard Time", "America/Nuuk"),
    ("Azores Standard Time", "Atlantic/Azores"),
    ("Cape Verde Standard Time", "Atlantic/Cape_Verde"),
    ("UTC", "Etc/UTC"),
    ("GMT Standard Time", "Europe/London"),
    ("Greenwich Standard Time", "Atlantic/Reykjavik"),
    ("Morocco Standard Time", "Africa/Casablanca"),
    ("W. Europe Standard Time", "Europe/Berlin"),
    ("Romance Standard Time", "Europe/Paris"),
    ("Central Europe Standard Time", "Europe/Budapest"),
    ("Central European Standard Time", "Europe/Warsaw"),
    ("W. Central Africa Standard Time", "Africa/Lagos"),
    ("GTB Standard Time", "Europe/Bucharest"),
    ("FLE Standard Time", "Europe/Helsinki"),
    ("E. Europe Standard Time", "Europe/Chisinau"),
    ("Egypt Standard Time", "Africa/Cairo"),
    ("Israel Standard Time", "Asia/Jerusalem"),
    ("West Bank Standard Time", "Asia/Hebron"),
    ("Middle East Standard Time", "Asia/Beirut"),
    ("Libya Standard Time", "Africa/Tripoli"),
    ("South Africa Standard Time", "Africa/Johannesburg"),
    ("Jordan Standard Time", "Asia/Amman"),
    ("Syria Standard Time", "Asia/Damascus"),
    ("Turkey Standard Time", "Europe/Istanbul"),
    ("Russian Standard Time", "Europe/Moscow"),
    ("Belarus Standard Time", "Europe/Minsk"),
    ("Arab Standard Time", "Asia/Riyadh"),
    ("Arabic Standard Time", "Asia/Baghdad"),
    ("E. Africa Standard Time", "Africa/Nairobi"),
    ("Iran Standard Time", "Asia/Tehran"),
    ("Arabian Standard Time", "Asia/Dubai"),
    ("Azerbaijan Standard Time", "Asia/Baku"),
    ("Georgian Standard Time", "Asia/Tbilisi"),
    ("Caucasus Standard Time", "Asia/Yerevan"),
    ("Mauritius Standard Time", "Indian/Mauritius"),
    ("Afghanistan Standard Time", "Asia/Kabul"),
    ("Pakistan Standard Time", "Asia/Karachi"),
    ("West Asia Standard Time", "Asia/Tashkent"),
    ("Qyzylorda Standard Time", "Asia/Almaty"),
    ("India Standard Time", "Asia/Kolkata"),
    ("Sri Lanka Standard Time", "Asia/Colombo"),
    ("Nepal Standard Time", "Asia/Kathmandu"),
    ("Bangladesh Standard Time", "Asia/Dhaka"),
    ("Myanmar Standard Time", "Asia/Yangon"),
    ("SE Asia Standard Time", "Asia/Bangkok"),
    ("China Standard Time", "Asia/Shanghai"),
    ("Singapore Standard Time", "Asia/Singapore"),
    ("Taipei Standard Time", "Asia/Taipei"),
    ("W. Australia Standard Time", "Australia/Perth"),
    ("Tokyo Standard Time", "Asia/Tokyo"),
    ("Korea Standard Time", "Asia/Seoul"),
    ("Cen. Australia Standard Time", "Australia/Adelaide"),
    ("AUS Eastern Standard Time", "Australia/Sydney"),
    ("New Zealand Standard Time", "Pacific/Auckland"),
];

/// When clocks were or will be changed, and how many seconds they are ahead of Greenwich from then on.
struct Zone {
    changes: Vec<(i64, i64)>,
    first: i64,
    /// For all the time after the last change that is written down.
    rule: Option<Rule>,
}

/// Such as `CET-1CEST,M3.5.0,M10.5.0/3`.
struct Rule {
    usual: i64,
    summer: Option<Summer>,
}

struct Summer {
    ahead: i64,
    from: Day,
    to: Day,
}

/// A day that is found anew every year, and the second of it.
struct Day {
    at: When,
    second: i64,
}

enum When {
    /// Month, which of its weeks, and the day of the week.
    Week(i64, i64, i64),
    /// Of the year, from 1 on and without the 29th of February, or from 0 on and with it.
    Plain(i64),
    Counted(i64),
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |passed| passed.as_millis() as u64)
}

/// What clocks here show at that moment.
pub fn local(at: u64) -> SYSTEMTIME {
    let second = at as i64 / 1000;
    shown(here().map_or(second, |zone| second + zone.ahead(second)), (at % 1000) as u16)
}

/// When clocks here show that.
pub fn at(here_: &SYSTEMTIME) -> Option<u64> {
    let day = day_number(here_.wYear as i64, here_.wMonth as i64, here_.wDay as i64);
    let shown = day * DAY + here_.wHour as i64 * 3600 + here_.wMinute as i64 * 60 + here_.wSecond as i64;
    let zone = here();
    let ahead = |second| zone.as_ref().map_or(0, |zone| zone.ahead(second));
    // Close to a change the first guess may use what counts on its other side.
    let guess = shown - ahead(shown);
    let second = shown - ahead(guess);
    u64::try_from(second * 1000 + here_.wMilliseconds as i64).ok()
}

/// What clocks show at that moment in one of Windows' zones.
pub fn in_zone(name: &str, at: u64) -> Option<SYSTEMTIME> {
    let (_, own) = ZONES.iter().find(|(known, _)| *known == name)?;
    let zone = FOLDERS.iter().find_map(|folder| Zone::read(&Path::new(folder).join(own)))?;
    let second = at as i64 / 1000;
    Some(shown(second + zone.ahead(second), (at % 1000) as u16))
}

fn here() -> Option<Zone> {
    let named = std::env::var("TZ").ok().filter(|name| !name.is_empty()).map(|name| {
        let name = name.trim_start_matches(':').to_string();
        if name.starts_with('/') { PathBuf::from(name) } else { Path::new(FOLDERS[0]).join(name) }
    });
    named.and_then(|path| Zone::read(&path)).or_else(|| Zone::read(Path::new("/etc/localtime")))
}

fn shown(second: i64, rest: u16) -> SYSTEMTIME {
    let (day, second) = (second.div_euclid(DAY), second.rem_euclid(DAY));
    let (year, month, date) = date_of(day);
    SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDayOfWeek: weekday(day) as u16,
        wDay: date as u16,
        wHour: (second / 3600) as u16,
        wMinute: (second / 60 % 60) as u16,
        wSecond: (second % 60) as u16,
        wMilliseconds: rest,
    }
}

/// From Sunday on. The first day of 1970 was a Thursday.
fn weekday(day: i64) -> i64 {
    (day + 4).rem_euclid(7)
}

fn date_of(day: i64) -> (i64, i64, i64) {
    let year = (1970 + day.div_euclid(366)..).find(|year| day_number(year + 1, 1, 1) > day).unwrap_or(1970);
    let month = (1..=12).rev().find(|month| day_number(year, *month, 1) <= day).unwrap_or(1);
    (year, month, day - day_number(year, month, 1) + 1)
}

impl Zone {
    fn read(file: &Path) -> Option<Self> {
        Self::parse(&std::fs::read(file).ok()?)
    }

    /// Such a file holds everything twice: first with numbers of 32 bits for old programs, then with 64.
    fn parse(bytes: &[u8]) -> Option<Self> {
        const HEAD: usize = 44;
        let counts = |at: usize| -> Option<[usize; 6]> {
            let head = bytes.get(at..at + HEAD).filter(|head| head.starts_with(b"TZif"))?;
            let count = |i: usize| u32::from_be_bytes([0, 1, 2, 3].map(|byte| head[20 + i * 4 + byte])) as usize;
            Some([0, 1, 2, 3, 4, 5].map(count))
        };
        // Their order: marks for universal time, for standard time, leap seconds, changes, kinds, letters of names.
        let long = |[universal, standard, leaps, changes, kinds, letters]: [usize; 6], wide: usize| changes * (wide + 1) + kinds * 6 + letters + leaps * (wide + 4) + standard + universal;
        let first = counts(0)?;
        let (start, wide) = if bytes[4] >= b'2' { (HEAD + long(first, 4), 8) } else { (0, 4) };
        let all = counts(start)?;
        let [.., changes, kinds, _] = all;
        let body = bytes.get(start + HEAD..start + HEAD + long(all, wide))?;
        let number = |at: usize, wide: usize| body[at..at + wide].iter().fold(if body[at] > 127 { -1i64 } else { 0 }, |all, byte| all << 8 | *byte as i64);
        let ahead = |kind: usize| (kind < kinds).then(|| number(changes * (wide + 1) + kind * 6, 4));
        let list = (0..changes).map(|i| Some((number(i * wide, wide), ahead(body[changes * wide + i] as usize)?))).collect::<Option<Vec<_>>>()?;
        let tail = (wide == 8).then(|| &bytes[start + HEAD + body.len()..]);
        let rule = tail.and_then(|tail| Rule::parse(std::str::from_utf8(tail).ok()?.trim()));
        Some(Self { first: ahead(0)?, changes: list, rule })
    }

    fn ahead(&self, second: i64) -> i64 {
        let next = self.changes.partition_point(|(at, _)| *at <= second);
        match &self.rule {
            Some(rule) if next == self.changes.len() => rule.ahead(second),
            _ => next.checked_sub(1).map_or(self.first, |last| self.changes[last].1),
        }
    }
}

/// The next part of a rule, up to one of these signs.
fn part<'a>(text: &mut &'a str, is_in: impl Fn(char) -> bool) -> &'a str {
    let end = text.find(|c| !is_in(c)).unwrap_or(text.len());
    let (part, rest) = text.split_at(end);
    *text = rest;
    part
}

fn name(text: &mut &str) -> Option<()> {
    if let Some(rest) = text.strip_prefix('<') {
        *text = rest.split_once('>')?.1;
        return Some(());
    }
    (!part(text, |c| c.is_ascii_alphabetic()).is_empty()).then_some(())
}

/// Hours, minutes and seconds, as seconds.
fn clock(text: &mut &str) -> Option<i64> {
    let own = part(text, |c| c.is_ascii_digit() || "+-:".contains(c));
    let sign = if own.starts_with('-') { -1 } else { 1 };
    let mut numbers = own.trim_start_matches(['+', '-']).split(':').map(|number| number.parse::<i64>().ok());
    let mut next = || numbers.next().unwrap_or(Some(0));
    Some(sign * (next()? * 3600 + next()? * 60 + next()?))
}

impl Rule {
    fn parse(text: &str) -> Option<Self> {
        let text = &mut { text };
        name(text)?;
        // These count how far Greenwich is ahead of here.
        let usual = -clock(text)?;
        if text.is_empty() {
            return Some(Self { usual, summer: None });
        }
        name(text)?;
        let ahead = if text.starts_with(',') { usual + 3600 } else { -clock(text)? };
        let mut days = text.strip_prefix(',')?.split(',').map(Day::parse);
        Some(Self { usual, summer: Some(Summer { ahead, from: days.next()??, to: days.next()?? }) })
    }

    fn ahead(&self, second: i64) -> i64 {
        let Some(summer) = &self.summer else { return self.usual };
        let (year, ..) = date_of((second + self.usual).div_euclid(DAY));
        let (from, to) = (summer.from.second_in(year) - self.usual, summer.to.second_in(year) - summer.ahead);
        // South of the equator summer goes on over the new year.
        let is_summer = if from < to { (from..to).contains(&second) } else { !(to..from).contains(&second) };
        if is_summer { summer.ahead } else { self.usual }
    }
}

impl Day {
    fn parse(text: &str) -> Option<Self> {
        let (day, mut time) = text.split_once('/').unwrap_or((text, "2"));
        let at = if let Some(day) = day.strip_prefix('M') {
            let mut numbers = day.split('.').map(|number| number.parse().ok());
            When::Week(numbers.next()??, numbers.next()??, numbers.next()??)
        } else if let Some(day) = day.strip_prefix('J') {
            When::Plain(day.parse().ok()?)
        } else {
            When::Counted(day.parse().ok()?)
        };
        Some(Self { at, second: clock(&mut time)? })
    }

    fn second_in(&self, year: i64) -> i64 {
        let day = match self.at {
            When::Week(month, week, day) => {
                let first = day_number(year, month, 1);
                let end = if month == 12 { day_number(year + 1, 1, 1) } else { day_number(year, month + 1, 1) };
                let at = first + (day - weekday(first)).rem_euclid(7) + (week - 1) * 7;
                // The fifth means the last one.
                if at >= end { at - 7 } else { at }
            }
            When::Plain(day) => {
                let is_leap = day_number(year, 3, 1) - day_number(year, 2, 1) == 29;
                day_number(year, 1, 1) + day - 1 + (is_leap && day >= 60) as i64
            }
            When::Counted(day) => day_number(year, 1, 1) + day,
        };
        day * DAY + self.second
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_say_when_summer_is() {
        let hours = |rule: &str, days: [(i64, i64, i64); 4]| {
            let rule = Rule::parse(rule).unwrap();
            days.map(|(year, month, day)| rule.ahead(day_number(year, month, day) * DAY) as f64 / 3600.0)
        };
        let days = [(2040, 1, 15), (2040, 3, 26), (2040, 7, 1), (2040, 10, 29)];
        assert_eq!(hours("CET-1CEST,M3.5.0,M10.5.0/3", days), [1.0, 2.0, 2.0, 1.0]);
        assert_eq!(hours("AEST-10AEDT,M10.1.0,M4.1.0/3", days), [11.0, 11.0, 10.0, 11.0]);
        assert_eq!(hours("<+0530>-5:30", days), [5.5; 4]);
        assert_eq!(hours("EST5EDT,M3.2.0,M11.1.0", days), [-5.0, -4.0, -4.0, -4.0]);
    }

    #[test]
    fn moments_come_back() {
        for at in [0, 951_782_399_000, 1_798_761_600_123, 4_102_444_800_000] {
            assert_eq!(super::at(&local(at)), Some(at));
        }
    }

    #[test]
    fn dates_are_right() {
        let all = [0, 11016, 20819, -1].map(date_of);
        assert_eq!(all, [(1970, 1, 1), (2000, 2, 29), (2027, 1, 1), (1969, 12, 31)]);
        assert_eq!(weekday(20819), 5, "the first of January 2027 is a Friday");
    }
}
