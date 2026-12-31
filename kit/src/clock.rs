//! Alarms, timers, the stopwatch and other places. The clock changes them, and the bar has it ring when one is due,
//! so none of this needs a program of its own in the background.
//!
//! Moments are milliseconds since 1970.

use std::path::PathBuf;
use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};
use windows::Win32::System::Time::*;

pub const SECOND: u64 = 1000;
pub const MINUTE: u64 = 60 * SECOND;
pub const HOUR: u64 = 60 * MINUTE;
const DAY: u64 = 24 * HOUR;
/// Later than this, it was missed: the PC slept or was off.
const LATE: u64 = 5 * MINUTE;
/// From 1601, where Windows starts to count, to 1970.
const EPOCH: u64 = 11_644_473_600_000;

#[derive(Clone, PartialEq, Debug)]
pub struct Alarm {
    /// Of the day.
    pub minute: u16,
    /// One bit for each, from Monday on. Without any, it rings once.
    pub days: u8,
    pub is_on: bool,
    pub name: String,
    pub tune: usize,
    /// In minutes; 0 if it can only be stopped.
    pub snooze: u16,
    /// It was switched on then, or rang last.
    pub since: u64,
    /// Snoozed until then.
    pub again: Option<u64>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Timer {
    pub name: String,
    pub length: u64,
    /// What is left while it rests.
    pub left: u64,
    /// While it runs.
    pub ends: Option<u64>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Stopwatch {
    /// Running since then, on top of what was there before.
    pub since: Option<u64>,
    pub before: u64,
    /// What it showed at each.
    pub laps: Vec<u64>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Clock {
    pub alarms: Vec<Alarm>,
    pub timers: Vec<Timer>,
    pub watch: Stopwatch,
    pub places: Vec<String>,
}

/// Something that rings.
#[derive(Clone, PartialEq, Debug)]
pub struct Due {
    pub at: u64,
    pub name: String,
    pub tune: usize,
    /// The alarm it is, by its time of day, and how many minutes it may be put off. A timer has neither.
    pub alarm: Option<(u16, u16)>,
    pub is_missed: bool,
}

pub fn file() -> PathBuf {
    crate::settings::folder().join("clock.txt")
}

pub fn now() -> u64 {
    moment(unsafe { GetSystemTimeAsFileTime() })
}

fn moment(time: FILETIME) -> u64 {
    (((time.dwHighDateTime as u64) << 32 | time.dwLowDateTime as u64) / 10_000).saturating_sub(EPOCH)
}

/// What clocks here show at that moment.
pub fn local(at: u64) -> SYSTEMTIME {
    let ticks = (at + EPOCH) * 10_000;
    let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut here) = Default::default();
    let _ = unsafe { FileTimeToSystemTime(&time, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)) };
    here
}

/// Such as `07:05`, or `7:05 AM`.
pub fn time(hour: u16, minute: u16, half_day: bool) -> String {
    if half_day {
        let half = if hour < 12 { "AM" } else { "PM" };
        format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// When clocks here show this minute on the day of `day`.
fn at_minute(day: &SYSTEMTIME, minute: u16) -> Option<u64> {
    let here = SYSTEMTIME { wHour: minute / 60, wMinute: minute % 60, wSecond: 0, wMilliseconds: 0, ..*day };
    let (mut utc, mut time) = Default::default();
    unsafe { TzSpecificLocalTimeToSystemTime(None, &here, &mut utc).and_then(|_| SystemTimeToFileTime(&utc, &mut time)) }.ok()?;
    Some(moment(time))
}

impl Alarm {
    /// The first time it rings after that moment, as its days say.
    fn after(&self, since: u64) -> Option<u64> {
        // Noon, as a day may have an hour more or less.
        let noon = at_minute(&local(since), 12 * 60)?;
        (0..=8).find_map(|day| {
            let date = local(noon + day * DAY);
            let is_its_day = self.days == 0 || self.days >> ((date.wDayOfWeek + 6) % 7) & 1 == 1;
            at_minute(&date, self.minute).filter(|at| is_its_day && *at > since)
        })
    }

    pub fn next(&self) -> Option<u64> {
        let own = self.is_on.then(|| self.after(self.since)).flatten();
        [own, self.again].into_iter().flatten().min()
    }

    /// The last time it should have rung. Of a week that the PC was off, only that one counts.
    fn last(&self, now: u64) -> Option<u64> {
        let mut at = self.next().filter(|at| *at <= now)?;
        while let Some(later) = self.after(at).filter(|later| self.days != 0 && *later <= now) {
            at = later;
        }
        Some(at)
    }
}

impl Timer {
    pub fn new(length: u64) -> Self {
        Self { name: String::new(), length, left: length, ends: None }
    }

    pub fn rest(&self, now: u64) -> u64 {
        self.ends.map_or(self.left, |ends| ends.saturating_sub(now))
    }

    pub fn start(&mut self, now: u64) {
        let left = if self.left == 0 { self.length } else { self.left };
        self.ends = Some(now + left);
    }

    pub fn pause(&mut self, now: u64) {
        self.left = self.rest(now);
        self.ends = None;
    }

    pub fn reset(&mut self) {
        (self.left, self.ends) = (self.length, None);
    }
}

impl Stopwatch {
    pub fn shows(&self, now: u64) -> u64 {
        self.before + self.since.map_or(0, |since| now.saturating_sub(since))
    }
}

impl Clock {
    pub fn read() -> Self {
        std::fs::read_to_string(file()).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    /// When something rings next.
    pub fn next(&self) -> Option<u64> {
        self.alarms.iter().filter_map(Alarm::next).chain(self.timers.iter().filter_map(|timer| timer.ends)).min()
    }

    /// Everything that has to ring by now. It is done with then, and does not ring twice.
    pub fn take_due(&mut self, now: u64) -> Vec<Due> {
        let mut due = Vec::new();
        for alarm in &mut self.alarms {
            let Some(at) = alarm.last(now) else { continue };
            // Once only means the time it was set to, not the one it was put off to.
            alarm.is_on &= alarm.days != 0;
            (alarm.since, alarm.again) = (now, None);
            due.push(Due { at, name: alarm.name.clone(), tune: alarm.tune, alarm: Some((alarm.minute, alarm.snooze)), is_missed: now - at > LATE });
        }
        for timer in &mut self.timers {
            let Some(at) = timer.ends.filter(|ends| *ends <= now) else { continue };
            timer.reset();
            due.push(Due { at, name: timer.name.clone(), tune: 0, alarm: None, is_missed: now - at > LATE });
        }
        due.sort_by_key(|due| due.at);
        due
    }

    fn parse(text: &str) -> Self {
        let mut clock = Self::default();
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            let number = |at: usize| parts.get(at).and_then(|part| part.parse::<u64>().ok());
            let word = |at: usize| parts.get(at).map(|part| part.to_string()).unwrap_or_default();
            match parts[0] {
                "alarm" => clock.alarms.push(Alarm {
                    minute: number(1).unwrap_or(0).min(24 * 60 - 1) as u16,
                    days: number(2).unwrap_or(0) as u8 & 0x7F,
                    is_on: number(3) == Some(1),
                    tune: number(4).unwrap_or(0) as usize,
                    snooze: number(5).unwrap_or(0).min(60) as u16,
                    since: number(6).unwrap_or_else(now),
                    again: number(7),
                    name: word(8),
                }),
                "timer" => {
                    let length = number(1).unwrap_or(0).max(SECOND);
                    clock.timers.push(Timer { length, left: number(2).unwrap_or(length).min(length.max(DAY)), ends: number(3), name: word(4) });
                }
                "watch" => clock.watch = Stopwatch { since: number(1), before: number(2).unwrap_or(0), laps: parts.iter().skip(3).filter_map(|lap| lap.parse().ok()).collect() },
                "place" => clock.places.push(word(1)),
                _ => {}
            }
        }
        clock
    }

    fn text(&self) -> String {
        let maybe = |at: Option<u64>| at.map(|at| at.to_string()).unwrap_or_default();
        let clean = |name: &str| name.replace(['\t', '\r', '\n'], " ");
        let mut lines = Vec::new();
        for a in &self.alarms {
            lines.push(format!("alarm\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}", a.minute, a.days, a.is_on as u8, a.tune, a.snooze, a.since, maybe(a.again), clean(&a.name)));
        }
        for t in &self.timers {
            lines.push(format!("timer\t{}\t{}\t{}\t{}", t.length, t.left, maybe(t.ends), clean(&t.name)));
        }
        let laps: String = self.watch.laps.iter().map(|lap| format!("\t{lap}")).collect();
        lines.push(format!("watch\t{}\t{}{laps}", maybe(self.watch.since), self.watch.before));
        lines.extend(self.places.iter().map(|place| format!("place\t{}", clean(place))));
        lines.join("\n")
    }
}

/// Changes what is kept. The window and what rings may both be about to.
pub fn change<T>(how: impl FnOnce(&mut Clock) -> T) -> T {
    const PATIENCE: u32 = 2000;
    unsafe {
        let turn = CreateMutexW(None, false, w!("ksuite clock")).unwrap_or_default();
        WaitForSingleObject(turn, PATIENCE);
        let mut clock = Clock::read();
        let before = clock.clone();
        let answer = how(&mut clock);
        if clock != before {
            // Whoever reads it finds the old one or the new one, never half of it.
            let fresh = file().with_extension("new");
            let _ = std::fs::write(&fresh, clock.text()).and_then(|_| std::fs::rename(&fresh, file()));
        }
        let _ = ReleaseMutex(turn);
        let _ = CloseHandle(turn);
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alarm(minute: u16, days: u8, since: u64) -> Alarm {
        Alarm { minute, days, is_on: true, name: "Up".into(), tune: 2, snooze: 10, since, again: None }
    }

    /// Wednesday, December 30, 2026, at this minute.
    fn wednesday(minute: u16) -> u64 {
        at_minute(&SYSTEMTIME { wYear: 2026, wMonth: 12, wDay: 30, ..Default::default() }, minute).unwrap()
    }

    #[test]
    fn once_rings_today_or_tomorrow() {
        let ten = wednesday(600);
        assert_eq!(alarm(601, 0, ten).next(), Some(ten + MINUTE));
        assert_eq!(alarm(600, 0, ten).next(), Some(ten + DAY));
        let mut clock = Clock { alarms: vec![alarm(601, 0, ten)], ..Default::default() };
        assert!(clock.take_due(ten).is_empty());
        let due = clock.take_due(ten + MINUTE + 40);
        assert_eq!((due.len(), due[0].at, due[0].alarm, due[0].is_missed), (1, ten + MINUTE, Some((601, 10)), false));
        assert_eq!((clock.next(), clock.alarms[0].is_on), (None, false));
    }

    #[test]
    fn days_are_counted_from_monday() {
        let ten = wednesday(600);
        let (friday, wednesdays) = (alarm(480, 1 << 4, ten), alarm(480, 1 << 2, ten));
        assert_eq!(friday.next(), Some(wednesday(480) + 2 * DAY));
        assert_eq!(wednesdays.next(), Some(wednesday(480) + 7 * DAY));
        assert_eq!(local(friday.next().unwrap()).wDayOfWeek, 5);
    }

    #[test]
    fn a_week_away_is_told_once() {
        let ten = wednesday(600);
        let mut clock = Clock { alarms: vec![alarm(480, 0x7F, ten)], ..Default::default() };
        let due = clock.take_due(ten + 6 * DAY);
        assert_eq!((due.len(), due[0].at, due[0].is_missed), (1, wednesday(480) + 6 * DAY, true));
        assert_eq!(clock.next(), Some(wednesday(480) + 7 * DAY));
    }

    #[test]
    fn put_off_rings_again() {
        let ten = wednesday(600);
        let mut clock = Clock { alarms: vec![Alarm { is_on: false, again: Some(ten + 5), ..alarm(590, 0, ten) }], ..Default::default() };
        assert_eq!(clock.take_due(ten + 6).len(), 1);
        assert_eq!(clock.next(), None);
    }

    #[test]
    fn timers_pause_and_go_on() {
        let mut timer = Timer::new(MINUTE);
        timer.start(1000);
        assert_eq!(timer.rest(21_000), 40_000);
        timer.pause(21_000);
        assert_eq!(timer.rest(90_000), 40_000);
        timer.start(100_000);
        let mut clock = Clock { timers: vec![timer], ..Default::default() };
        assert_eq!(clock.next(), Some(140_000));
        assert_eq!(clock.take_due(140_000).len(), 1);
        assert_eq!((clock.next(), clock.timers[0].left), (None, MINUTE));
    }

    #[test]
    fn everything_is_kept() {
        let clock = Clock {
            alarms: vec![Alarm { again: Some(5), ..alarm(75, 3, 9) }, alarm(0, 0, 1)],
            timers: vec![Timer { name: "Tea".into(), ..Timer::new(180_000) }, Timer { ends: Some(77), ..Timer::new(5000) }],
            watch: Stopwatch { since: None, before: 1234, laps: vec![500, 900] },
            places: vec!["Tokyo".into()],
        };
        assert_eq!(Clock::parse(&clock.text()), clock);
        assert_eq!(Clock::parse("alarm\nnonsense\t1\n\ntimer\nwatch").alarms.len(), 1);
    }
}
