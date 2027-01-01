//! Whether Windows is activated, and how it gets another product key.

use super::Page;
use crate::rows::Row;
use crate::wmi::{Directory, Thing};
use crate::{admin, dates, worker};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Authentication::Identity::*;
use windows::Win32::System::Variant::VARIANT;

/// How Windows calls itself among everything that Microsoft licenses.
const WINDOWS: GUID = GUID::from_u128(0x55c92734_d682_4d71_983e_d6ec3f16059f);
const GLYPH: &str = "\u{E8D7}";
/// Every letter and digit that keys are made of.
const LETTERS: &str = "BCDFGHJKMNPQRTVWXY2346789";

static ANSWER: Mutex<&str> = Mutex::new("");

pub fn rows() -> Vec<Row> {
    let Ok(now) = now() else { return Vec::new() };
    let mut rows = vec![Row::value(GLYPH, "Activation", words(now.as_ref(), dates::now())).note(*ANSWER.lock().unwrap())];
    if !now.is_some_and(|now| now.eStatus == SL_LICENSING_STATUS_LICENSED) {
        rows.push(Row::button("", "Activate Windows", "Try", || say(if admin::ask(&["licence", "activate"]) { "" } else { "Microsoft did not activate it" })).note("Needs the internet and a key that fits"));
    }
    rows.push(Row::secret("", "Product key", "Type another one", |typed| match tidy(typed) {
        Some(key) => say(if admin::ask(&["licence", "key", &admin::seal(&key)]) { "" } else { "Windows did not take this key" }),
        None if typed.is_empty() => {}
        None => say("A key has 25 letters and digits"),
    }).note("The one in use is replaced"));
    rows
}

fn say(words: &'static str) {
    *ANSWER.lock().unwrap() = words;
    worker::load(Page::About);
}

/// Of all editions that Windows knows, the one that counts here.
fn now() -> Result<Option<SL_LICENSING_STATUS>> {
    unsafe {
        let mut handle = std::ptr::null_mut();
        SLOpen(&mut handle)?;
        let (mut count, mut all) = (0, std::ptr::null_mut());
        let asked = SLGetLicensingStatusInformation(handle, Some(&WINDOWS), None, None, &mut count, &mut all);
        let _ = SLClose(handle);
        asked?;
        let list = std::slice::from_raw_parts(all, count as usize);
        let best = list.iter().filter(|one| one.eStatus != SL_LICENSING_STATUS_UNLICENSED).min_by_key(|one| one.eStatus.0).copied();
        let _ = LocalFree(Some(HLOCAL(all.cast())));
        Ok(best)
    }
}

fn words(now: Option<&SL_LICENSING_STATUS>, today: u64) -> String {
    const MINUTES: u64 = 24 * 60;
    let left = |days: u64| if days == 1 { "1 day".to_string() } else { format!("{days} days") };
    match now {
        // Editions to try out and those of companies only say how many minutes are left.
        Some(now) if now.eStatus == SL_LICENSING_STATUS_LICENSED => match (now.qwValidityExpiration, now.dwGraceTime as u64) {
            (0, 0) => "Done".into(),
            (0, minutes) => format!("Done, for {} more", left(minutes.div_ceil(MINUTES))),
            (end, _) => format!("Done, for {} more", left(end.saturating_sub(today).div_ceil(dates::DAY))),
        },
        Some(now) if now.eStatus == SL_LICENSING_STATUS_IN_GRACE_PERIOD => format!("Needed within {}", left((now.dwGraceTime as u64).div_ceil(MINUTES))),
        _ => "Not done".into(),
    }
}

/// The key as Windows wants it, whether or not it was typed with its dashes.
fn tidy(typed: &str) -> Option<String> {
    let key: Vec<char> = typed.chars().filter(|c| !matches!(c, '-' | ' ')).map(|c| c.to_ascii_uppercase()).collect();
    let fits = key.len() == 25 && key.iter().all(|c| LETTERS.contains(*c));
    fits.then(|| key.chunks(5).map(|part| part.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

/// What the copy with administrator rights does.
pub fn run(what: &[&str]) -> Result<()> {
    let directory = Directory::open(r"root\cimv2")?;
    let one = |question: &str| directory.find(question)?.into_iter().next().ok_or_else(Error::empty);
    let service = || one("SELECT Version FROM SoftwareLicensingService");
    let activate = || -> Result<Thing> {
        let windows = one(&format!("SELECT ID FROM SoftwareLicensingProduct WHERE ApplicationID='{WINDOWS:?}' AND PartialProductKey IS NOT NULL"))?;
        let done = directory.have(&windows, "Activate", &[]);
        directory.have(&service()?, "RefreshLicenseStatus", &[])?;
        done
    };
    match what {
        ["activate"] => activate().map(drop),
        ["key", sealed] => {
            let key = admin::unseal(sealed).and_then(|key| tidy(&key)).ok_or_else(Error::empty)?;
            directory.have(&service()?, "InstallProductKey", &[("ProductKey", VARIANT::from(key.as_str()))])?;
            // Without the internet, Windows tries again by itself later.
            let _ = activate();
            Ok(())
        }
        _ => Err(Error::empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_read_however_it_is_typed() {
        let made_up = "BCDFG-HJKMN-PQRTV-WXY23-46789";
        assert_eq!(tidy("bcdfg hjkmn pqrtv wxy23 46789").as_deref(), Some(made_up));
        assert_eq!(tidy("BCDFGHJKMNPQRTVWXY2346789").as_deref(), Some(made_up));
        assert!(tidy(made_up).is_some() && tidy(&made_up[1..]).is_none() && tidy("ACDFG-HJKMN-PQRTV-WXY23-46789").is_none() && tidy("").is_none());
    }

    #[test]
    fn windows_says_how_it_stands() {
        assert!(now().unwrap().is_some());
    }

    #[test]
    fn what_is_left_is_counted_in_days() {
        let state = |state, minutes, end| SL_LICENSING_STATUS { eStatus: state, dwGraceTime: minutes, qwValidityExpiration: end, ..Default::default() };
        let today = 100 * dates::DAY;
        assert_eq!(words(Some(&state(SL_LICENSING_STATUS_LICENSED, 0, 0)), today), "Done");
        assert_eq!(words(Some(&state(SL_LICENSING_STATUS_LICENSED, 0, 189 * dates::DAY + 5)), today), "Done, for 90 days more");
        assert_eq!(words(Some(&state(SL_LICENSING_STATUS_LICENSED, 125_264, 0)), today), "Done, for 87 days more");
        assert_eq!(words(Some(&state(SL_LICENSING_STATUS_IN_GRACE_PERIOD, 1440, 0)), today), "Needed within 1 day");
        assert_eq!(words(Some(&state(SL_LICENSING_STATUS_NOTIFICATION, 0, 0)), today), "Not done");
        assert_eq!(words(None, today), "Not done");
    }
}
