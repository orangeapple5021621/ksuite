//! All pictures of the user, the newest first, month by month.

use crate::files::is_picture;
use kit::folder;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Shell::FOLDERID_Pictures;

pub struct Month {
    pub name: String,
    /// Where its pictures begin and end in the list.
    pub from: usize,
    pub to: usize,
}

#[derive(Default)]
pub struct Gallery {
    pub files: Vec<PathBuf>,
    pub months: Vec<Month>,
}

/// Where things lie, for a window of a certain width. Everything counts from the top of the list.
pub struct Plan {
    pub across: usize,
    pub side: f32,
    /// Where each month starts.
    pub tops: Vec<f32>,
    pub height: f32,
}

pub const EDGE: f32 = 20.0;
pub const GAP: f32 = 6.0;
pub const TITLE: f32 = 44.0;
const SIDE: f32 = 148.0;

pub fn pictures() -> Option<PathBuf> {
    folder::known(&FOLDERID_Pictures)
}

/// The year and month in which that was here.
fn month(stamp: u64) -> (u16, u16) {
    let stamp = FILETIME { dwLowDateTime: stamp as u32, dwHighDateTime: (stamp >> 32) as u32 };
    let (mut utc, mut here) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    let _ = unsafe { FileTimeToSystemTime(&stamp, &mut utc).and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut here)) };
    (here.wYear, here.wMonth)
}

fn name_of((year, month): (u16, u16)) -> String {
    const NAMES: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{} {year}", NAMES[(month as usize).clamp(1, 12) - 1])
}

impl Gallery {
    pub fn of(folder: &Path) -> Self {
        Self::sorted(folder::all_in(folder, is_picture))
    }

    fn sorted(mut found: Vec<(u64, PathBuf)>) -> Self {
        found.sort_by(|a, b| b.cmp(a));
        let mut months: Vec<((u16, u16), Month)> = Vec::new();
        for (at, (stamp, _)) in found.iter().enumerate() {
            let now = month(*stamp);
            match months.last_mut() {
                Some((last, month)) if *last == now => month.to = at + 1,
                _ => months.push((now, Month { name: name_of(now), from: at, to: at + 1 })),
            }
        }
        Self { files: found.into_iter().map(|(_, path)| path).collect(), months: months.into_iter().map(|(_, month)| month).collect() }
    }

    pub fn plan(&self, w: f32) -> Plan {
        let room = w - EDGE * 2.0;
        let across = ((room + GAP) / (SIDE + GAP)).round().max(2.0);
        let side = (room - GAP * (across - 1.0)) / across;
        let mut height = 0.0;
        let tops = self.months.iter().map(|month| {
            let top = height;
            height += TITLE + (month.to - month.from).div_ceil(across as usize) as f32 * (side + GAP) + 10.0;
            top
        }).collect();
        Plan { across: across as usize, side, tops, height }
    }

    /// The month of a picture, and which one of it.
    fn month_of(&self, at: usize) -> Option<(usize, usize)> {
        let month = self.months.iter().position(|month| at < month.to)?;
        Some((month, at - self.months[month].from))
    }

    /// Where a picture lies: its left upper corner.
    pub fn spot(&self, plan: &Plan, at: usize) -> Option<(f32, f32)> {
        let (month, nth) = self.month_of(at)?;
        let step = plan.side + GAP;
        Some((EDGE + (nth % plan.across) as f32 * step, plan.tops[month] + TITLE + (nth / plan.across) as f32 * step))
    }

    /// Those of which something is to be seen between two heights.
    pub fn seen(&self, plan: &Plan, from: f32, to: f32) -> std::ops::Range<usize> {
        let step = plan.side + GAP;
        let row = |month: usize, y: f32| ((y - plan.tops[month] - TITLE) / step).max(0.0) as usize * plan.across;
        let month_at = |y: f32| plan.tops.partition_point(|top| *top <= y).saturating_sub(1);
        if self.files.is_empty() {
            return 0..0;
        }
        let (first, last) = (month_at(from), month_at(to));
        let start = (self.months[first].from + row(first, from)).min(self.months[first].to);
        start..(self.months[last].from + row(last, to) + plan.across).min(self.months[last].to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 864_000_000_000;
    /// Noon on the 15th of December 2026.
    const NOW: u64 = 134_418_960_000_000_000;

    fn gallery() -> Gallery {
        let found = (0..100).map(|i| (NOW - i * DAY, PathBuf::from(format!("{i}.png")))).rev().collect();
        Gallery::sorted(found)
    }

    #[test]
    fn months_follow_each_other() {
        let all = gallery();
        let months: Vec<_> = all.months.iter().map(|month| (month.name.as_str(), month.to - month.from)).collect();
        assert_eq!((months[0].0, months[1]), ("December 2026", ("November 2026", 30)));
        assert_eq!((all.files[0].to_str(), months.iter().map(|month| month.1).sum::<usize>()), (Some("0.png"), 100));
    }

    #[test]
    fn what_is_seen_is_what_lies_there() {
        let all = gallery();
        for w in [560.0, 1100.0, 2560.0] {
            let plan = all.plan(w);
            assert!((EDGE * 2.0 + plan.across as f32 * (plan.side + GAP) - GAP - w).abs() < 0.1);
            for from in (0..plan.height as i32).step_by(97) {
                let (from, to) = (from as f32, from as f32 + 300.0);
                let seen = all.seen(&plan, from, to);
                for at in 0..100 {
                    let (_, y) = all.spot(&plan, at).unwrap();
                    assert!(seen.contains(&at) || y + plan.side <= from || y >= to, "{at} at {y} is missing between {from} and {to}");
                }
                assert!(seen.len() <= plan.across * 5, "{} for {from} to {to}", seen.len());
            }
        }
        let none = Gallery::default();
        assert_eq!((none.plan(900.0).height, none.seen(&none.plan(900.0), 0.0, 500.0)), (0.0, 0..0));
    }
}
