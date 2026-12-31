//! Where one dials from, and what dials, instead of the Control Panel's "Phone and Modem".

use super::ask;
use crate::admin::{write_number, write_text};
use crate::pages::Page;
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use kit::registry::{number, string, MACHINE};
use windows::Win32::Devices::Tapi::*;

const PLACES: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Telephony\Locations";
/// The version of the telephone service that Windows has had since 2000.
const VERSION: u32 = 0x0002_0000;
const TONES: u32 = 1;

#[derive(Clone, PartialEq, Debug, Default)]
struct Place {
    country: u32,
    area: String,
    /// What to dial to get a line, in town and out of it.
    line: String,
    far: String,
    tones: bool,
}

pub fn read() -> Vec<Group> {
    let place = now().unwrap_or(Place { country: 1, tones: true, ..Place::default() });
    let countries = countries();
    let mut rows = Vec::new();
    if countries.is_empty() {
        rows.push(Row::lead("\u{E707}", "You are in", Page::Services, "").note("Windows' service for telephones (TapiSrv) is switched off, and only it knows the countries"));
    } else {
        let chosen = countries.iter().position(|(id, _)| *id == place.country).unwrap_or(0);
        let (ids, names): (Vec<u32>, Vec<String>) = countries.into_iter().unzip();
        let old = place.clone();
        rows.push(Row::pick("\u{E707}", "You are in", names, chosen, move |i| save(Place { country: ids[i], ..old.clone() })));
    }
    let field = |title: &str, now: &str, hint: &'static str, set: fn(&mut Place, String)| {
        let old = place.clone();
        Row::field("\u{E717}", title, now, hint, move |digits| {
            let mut new = old.clone();
            set(&mut new, digits.into());
            save(new);
        })
    };
    rows.extend([
        field("Area code", &place.area, "None", |place, digits| place.area = digits),
        field("Dialled first for a line", &place.line, "Nothing", |place, digits| place.line = digits),
        field("Dialled first for a line out of town", &place.far, "Nothing", |place, digits| place.far = digits),
    ]);
    let old = place.clone();
    rows.push(Row::pick("\u{E767}", "It dials with", vec!["Tones".into(), "Clicks".into()], !place.tones as usize, move |i| save(Place { tones: i == 0, ..old.clone() })));
    vec![Group::new("Where you dial from", rows), Group::new("Modems", modems())]
}

fn modems() -> Vec<Row> {
    let all = Directory::open(r"root\cimv2").and_then(|directory| directory.find("SELECT Name, AttachedTo, Status FROM Win32_POTSModem")).unwrap_or_default();
    if all.is_empty() {
        return vec![Row::value("\u{E717}", "No modem is connected", "").note("One that is plugged in shows up here by itself")];
    }
    all.iter().map(|modem| Row::value("\u{E717}", modem.text("Name"), modem.text("AttachedTo")).note(if modem.text("Status") == "OK" { "Works" } else { "Does not work" })).collect()
}

fn now() -> Option<Place> {
    let place = format!(r"{PLACES}\Location{}", number(MACHINE, PLACES, "CurrentID")?);
    let text = |name| string(MACHINE, &place, name).unwrap_or_default();
    Some(Place {
        country: number(MACHINE, &place, "Country")?,
        area: text("AreaCode"),
        line: text("OutsideAccess"),
        far: text("LongDistanceAccess"),
        tones: number(MACHINE, &place, "Flags").unwrap_or(TONES) & TONES != 0,
    })
}

fn save(place: Place) {
    ask(&["dial from", &place.country.to_string(), &place.area, &place.line, &place.far, if place.tones { "tones" } else { "clicks" }]);
}

/// This runs with administrator rights.
pub fn set(country: &str, area: &str, line: &str, far: &str, how: &str) -> bool {
    let are_digits = [area, line, far].iter().all(|digits| digits.len() <= 12 && digits.chars().all(|c| c.is_ascii_digit() || "*#,".contains(c)));
    let Some(country) = country.parse().ok().filter(|_| are_digits) else { return false };
    let id = number(MACHINE, PLACES, "CurrentID").filter(|id| *id > 0).unwrap_or(1);
    let place = format!(r"{PLACES}\Location{id}");
    let flags = number(MACHINE, &place, "Flags").unwrap_or(0) & !TONES | if how == "tones" { TONES } else { 0 };
    if string(MACHINE, &place, "Name").is_none() {
        // The first one that is set up on this PC.
        let is_begun = write_text(&place, "Name", "My place") && write_number(&place, "ID", id) && write_number(PLACES, "NextID", id + 1);
        if !is_begun || !["DisableCallWaiting", "LongDistanceCarrierCode", "InternationalCarrierCode"].iter().all(|name| write_text(&place, name, "")) {
            return false;
        }
    }
    write_number(&place, "Country", country) && write_number(&place, "Flags", flags) && write_text(&place, "AreaCode", area)
        && write_text(&place, "OutsideAccess", line) && write_text(&place, "LongDistanceAccess", far) && write_number(PLACES, "CurrentID", id)
}

/// Each country with Windows' number for it, by name.
fn countries() -> Vec<(u32, String)> {
    unsafe {
        let mut buffer = vec![0u32; 16_384];
        loop {
            let size = size_of_val(buffer.as_slice()) as u32;
            buffer[0] = size;
            let list = buffer.as_mut_ptr().cast::<LINECOUNTRYLIST>();
            if lineGetCountryW(0, VERSION, list) != 0 {
                return Vec::new();
            }
            let head = list.read_unaligned();
            if head.dwNeededSize > size {
                buffer.resize(head.dwNeededSize as usize / 4 + 1, 0);
                continue;
            }
            let start = list.cast::<u8>();
            let mut all: Vec<(u32, String)> = (0..head.dwNumCountries as usize).map(|i| {
                let entry = start.add(head.dwCountryListOffset as usize).cast::<LINECOUNTRYENTRY>().add(i).read_unaligned();
                let units = std::slice::from_raw_parts(start.add(entry.dwCountryNameOffset as usize).cast::<u16>(), entry.dwCountryNameSize as usize / 2);
                let name = String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default());
                let (id, code) = (entry.dwCountryID, entry.dwCountryCode);
                (id, format!("{name} (+{code})"))
            }).collect();
            all.sort_by(|a, b| a.1.cmp(&b.1));
            return all;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countries_have_names_and_codes() {
        let all = countries();
        assert!(all.len() > 150 && all.iter().any(|(id, name)| *id == 1 && name.ends_with("(+1)")) && all.iter().any(|(_, name)| name.starts_with("Germany") && name.ends_with("(+49)")));
    }

    #[test]
    fn only_digits_can_be_dialled() {
        assert!(!set("1", "12a", "", "", "tones") && !set("x", "12", "", "", "tones") && !set("1", "1234567890123", "", "", "tones"));
    }

    #[test]
    #[ignore = "only for a test PC, as administrator"]
    fn a_place_is_kept() {
        assert!(set("49", "30", "0", "0,", "clicks"));
        assert_eq!(now(), Some(Place { country: 49, area: "30".into(), line: "0".into(), far: "0,".into(), tones: false }));
        let (mut country, mut city) = ([0u16; 8], [0u16; 8]);
        unsafe { tapiGetLocationInfoW(&mut country, &mut city) };
        assert_eq!((String::from_utf16_lossy(&country).trim_end_matches('\0'), String::from_utf16_lossy(&city).trim_end_matches('\0')), ("49", "30"));
    }
}
