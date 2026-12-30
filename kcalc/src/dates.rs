//! Days between two dates, and dates so many days, months and years away.

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Date {
    pub year: i32,
    pub month: i32,
    pub day: i32,
}

pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const YEARS: std::ops::RangeInclusive<i32> = 1..=9999;

pub fn days_in(year: i32, month: i32) -> i32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

impl Date {
    pub fn today() -> Self {
        let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        Self { year: now.wYear as i32, month: now.wMonth as i32, day: now.wDay as i32 }
    }

    /// Counted from the first of January of the year 1.
    pub fn number(self) -> i32 {
        let before = self.year - 1;
        let months: i32 = (1..self.month).map(|month| days_in(self.year, month)).sum();
        before * 365 + before / 4 - before / 100 + before / 400 + months + self.day - 1
    }

    fn at(number: i32) -> Self {
        let mut date = Self { year: (number / 366 + 1).clamp(*YEARS.start(), *YEARS.end()), month: 1, day: 1 };
        while date.year < *YEARS.end() && (Self { year: date.year + 1, ..date }).number() <= number {
            date.year += 1;
        }
        let mut rest = number - date.number();
        while date.month < 12 && rest >= days_in(date.year, date.month) {
            rest -= days_in(date.year, date.month);
            date.month += 1;
        }
        Self { day: (rest + 1).min(days_in(date.year, date.month)), ..date }
    }

    /// The last day of a shorter month stands in for the 31st. Months first, then days.
    pub fn moved(self, years: i32, months: i32, days: i32) -> Self {
        let count = (self.year + years) * 12 + self.month - 1 + months;
        let (year, month) = (count.div_euclid(12).clamp(*YEARS.start(), *YEARS.end()), count.rem_euclid(12) + 1);
        let there = Self { year, month, day: self.day.min(days_in(year, month)) };
        let last = Self { year: *YEARS.end(), month: 12, day: 31 };
        Self::at((there.number() + days).clamp(0, last.number()))
    }

    /// Years, months and days from here to `other`, whichever is first.
    pub fn until(self, other: Self) -> (i32, i32, i32) {
        let (first, last) = (self.min(other), self.max(other));
        let mut months = (last.year - first.year) * 12 + last.month - first.month;
        if first.moved(0, months, 0) > last {
            months -= 1;
        }
        (months / 12, months % 12, last.number() - first.moved(0, months, 0).number())
    }

    pub fn weekday(self) -> &'static str {
        WEEKDAYS[self.number().rem_euclid(7) as usize]
    }

    pub fn text(self) -> String {
        format!("{}, {} {}, {}", self.weekday(), MONTHS[self.month as usize - 1], self.day, self.year)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn date(year: i32, month: i32, day: i32) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn days_are_counted() {
        assert_eq!(date(1, 1, 1).number(), 0);
        assert_eq!(date(1970, 1, 1).number(), 719162);
        assert_eq!(date(2026, 12, 30).text(), "Wednesday, December 30, 2026");
        assert_eq!(date(2000, 2, 29).weekday(), "Tuesday");
        for number in (0..3652059).step_by(97) {
            assert_eq!(Date::at(number).number(), number);
        }
    }

    #[test]
    fn dates_move_and_measure() {
        assert_eq!(date(2024, 1, 31).moved(0, 1, 0), date(2024, 2, 29));
        assert_eq!(date(2023, 12, 31).moved(0, 0, 1), date(2024, 1, 1));
        assert_eq!(date(2024, 2, 29).moved(1, 0, 0), date(2025, 2, 28));
        assert_eq!(date(2026, 3, 1).moved(0, -1, -1), date(2026, 1, 31));
        assert_eq!(date(9999, 12, 31).moved(5, 0, 9), date(9999, 12, 31));
        assert_eq!(date(2026, 1, 15).until(date(2027, 3, 20)), (1, 2, 5));
        assert_eq!(date(2026, 3, 1).until(date(2026, 1, 31)), (0, 1, 1));
        assert_eq!(date(2026, 5, 5).until(date(2026, 5, 5)), (0, 0, 0));
    }
}
