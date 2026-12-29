//! Night light. Windows keeps it in two records that were never documented; writing them is what its own
//! Settings does too, and the screen follows at once.

use crate::dates;
use kit::registry::{bytes, set_bytes, USER};

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current";
const HEAD: [u8; 4] = [0x43, 0x42, 1, 0];
/// The light of a lamp in Kelvin, as far as Windows goes in both directions.
pub const WARMEST: u16 = 1200;
pub const COOLEST: u16 = 6500;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Night {
    pub on: bool,
    pub kelvin: u16,
    /// The hours it starts and ends by itself.
    pub hours: Option<(u8, u8)>,
}

fn key(name: &str) -> String {
    let name = format!("windows.data.bluelightreduction.{name}");
    format!(r"{STORE}\default${name}\{name}")
}

pub fn read() -> Night {
    let record = |name: &str| bytes(USER, &key(name), "Data").unwrap_or_default();
    understood(&record("bluelightreductionstate"), &record("settings"))
}

pub fn write(night: Night) {
    let seconds = dates::now() / 10_000_000 - 11_644_473_600;
    let (state, settings) = records(night, dates::now());
    set_bytes(&key("settings"), "Data", &wrapped(&settings, seconds));
    set_bytes(&key("bluelightreductionstate"), "Data", &wrapped(&state, seconds));
}

/// The part of a record that is its own, behind when and by whom it was written.
fn inner(record: &[u8]) -> &[u8] {
    let from = record.windows(4).rposition(|part| part == HEAD).unwrap_or(record.len());
    record.get(from + 4..).unwrap_or_default()
}

fn understood(state: &[u8], settings: &[u8]) -> Night {
    let settings = inner(settings);
    let after = |mark: &[u8]| settings.windows(mark.len()).position(|part| part == mark).map(|at| &settings[at + mark.len()..]);
    let hour = |mark: &[u8]| after(mark).map_or(0, |rest| if rest.first() == Some(&0x0E) { rest.get(1).copied().unwrap_or(0) } else { 0 });
    let kelvin = after(&[0xCF, 0x28]).map_or(0, |rest| number(rest) / 2) as u16;
    Night {
        on: inner(state).starts_with(&[0x10, 0]),
        kelvin: if kelvin == 0 { 4000 } else { kelvin.clamp(WARMEST, COOLEST) },
        hours: settings.starts_with(&[2, 1]).then(|| (hour(&[0xCA, 0x14]), hour(&[0xCA, 0x1E]))),
    }
}

fn records(night: Night, now: u64) -> (Vec<u8>, Vec<u8>) {
    let mut state = Vec::new();
    if night.on {
        state.extend([0x10, 0]);
    }
    state.extend([0xD0, 0x0A, 2, 0xC6, 0x14]);
    state.extend(digits(now));
    state.push(0);

    let mut settings = Vec::new();
    if night.hours.is_some() {
        // By the clock instead of by the sun, which would need to know where the PC is.
        settings.extend([2, 1, 0xC2, 0x0A, 0]);
    }
    let (from, to) = night.hours.unwrap_or((21, 7));
    settings.extend([0xCA, 0x14, 0x0E, from, 0, 0xCA, 0x1E, 0x0E, to, 0, 0xCF, 0x28]);
    settings.extend(digits(night.kelvin as u64 * 2));
    settings.extend([0xCA, 0x32, 0, 0xCA, 0x3C, 0, 0]);
    (state, settings)
}

fn wrapped(inner: &[u8], seconds: u64) -> Vec<u8> {
    let mut record = [&HEAD[..], &[0x0A, 2, 1, 0, 0x2A, 6]].concat();
    record.extend(digits(seconds));
    record.extend([0x2A, 0x2B, 0x0E, (inner.len() + HEAD.len()) as u8]);
    record.extend(HEAD);
    record.extend(inner);
    record.extend([0; 3]);
    record
}

/// Seven bits at a time, the lowest first.
fn digits(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let low = (value & 127) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return out;
        }
        out.push(low | 128);
    }
}

fn number(digits: &[u8]) -> u64 {
    let mut value = 0;
    for (i, digit) in digits.iter().take(9).enumerate() {
        value |= (*digit as u64 & 127) << (i * 7);
        if digit & 128 == 0 {
            break;
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_are_understood_again() {
        for night in [Night { on: true, kelvin: 3400, hours: Some((21, 7)) }, Night { on: false, kelvin: 1200, hours: None }] {
            let (state, settings) = records(night, dates::now());
            assert_eq!(understood(&wrapped(&state, 1_700_000_000), &wrapped(&settings, 1_700_000_000)), night);
        }
    }

    /// What Windows itself wrote on a PC where nobody has touched it yet, and once it was on.
    #[test]
    fn records_look_like_those_of_windows() {
        let untouched = [0x43, 0x42, 1, 0, 0x0A, 2, 1, 0, 0x2A, 6, 0x83, 0x9A, 0xB8, 0xD5, 6, 0x2A, 0x2B, 0x0E, 5, 0x43, 0x42, 1, 0, 0, 0, 0, 0];
        assert_eq!(understood(&untouched, &untouched), Night { on: false, kelvin: 4000, hours: None });
        assert_eq!(wrapped(&[0], number(&untouched[10..])), untouched);
        let (state, _) = records(Night { on: true, kelvin: 4000, hours: None }, 134_428_908_836_183_988);
        assert_eq!(state.len() + 4, 0x15, "the length Windows writes while it is on");
    }
}
