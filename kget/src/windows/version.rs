//! Which of two versions is the newer one, for versions of all makers: numbers, dates, letters behind numbers.

use std::cmp::Ordering;

/// The number at the beginning of a part, and what comes behind it.
fn parts(version: &str) -> Vec<(u64, String)> {
    let version = version.trim().trim_start_matches(['<', '>', ' ']);
    // "v1.2" and "Version 1.2" are 1.2.
    let first = version.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    let version = if version[..first].contains('.') { version } else { &version[first..] };
    let mut parts: Vec<(u64, String)> = version.split('.').map(|part| {
        let part = part.trim();
        let end = part.find(|c: char| !c.is_ascii_digit()).unwrap_or(part.len());
        (if end == 0 { 0 } else { part[..end].parse().unwrap_or(u64::MAX) }, part[end..].trim().to_lowercase())
    }).collect();
    while parts.last().is_some_and(|(number, rest)| *number == 0 && rest.is_empty()) {
        parts.pop();
    }
    parts
}

pub fn is_known(version: &str) -> bool {
    !version.trim().is_empty() && !version.trim().eq_ignore_ascii_case("unknown")
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (parts(a), parts(b));
    let none = (0, String::new());
    for i in 0..a.len().max(b.len()) {
        let ((one, behind), (other, behind_other)) = (a.get(i).unwrap_or(&none), b.get(i).unwrap_or(&none));
        // "2.0-beta" comes before "2.0".
        let order = one.cmp(other).then_with(|| match (behind.is_empty(), behind_other.is_empty()) {
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            _ => behind.cmp(behind_other),
        });
        if order != Ordering::Equal {
            return order;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newer_ones_are_found() {
        let newer = |a: &str, b: &str| compare(a, b) == Ordering::Greater && compare(b, a) == Ordering::Less;
        assert!(newer("1.10", "1.9") && newer("2", "1.99.99") && newer("2.0", "2.0-beta") && newer("2.0-rc2", "2.0-rc1") && newer("v3.1", "3.0"));
        assert!(newer("1.3.14.3042.gfdd7fef9", "1.2.88.483.g1") && newer("2026.12.31", "2026.2.1") && newer("1.2b", "1.2a"));
        let same = |a: &str, b: &str| compare(a, b) == Ordering::Equal;
        assert!(same("1.2", "1.2.0.0") && same("v1.2", "1.2") && same("8.9.9.1", " 8.9.9.1 ") && same("Version 7", "7.0"));
        assert!(is_known("0") && !is_known("Unknown") && !is_known(" "));
    }
}
