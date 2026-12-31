//! The time in other cities. Which hour it is there comes from Windows, with its rules for summer time.

use std::collections::HashMap;
use std::sync::OnceLock;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
use windows::Win32::System::Time::*;

/// Windows' names for zones, and who lives by them.
const ZONES: [(&str, &str); 77] = [
    ("Hawaiian Standard Time", "Honolulu, Hawaii"),
    ("Alaskan Standard Time", "Anchorage, Alaska"),
    ("Pacific Standard Time", "Los Angeles, USA|San Francisco, USA|Seattle, USA|San Diego, USA|Las Vegas, USA|Portland, USA|Vancouver, Canada"),
    ("Pacific Standard Time (Mexico)", "Tijuana, Mexico"),
    ("US Mountain Standard Time", "Phoenix, USA"),
    ("Mountain Standard Time", "Denver, USA|Salt Lake City, USA|Calgary, Canada|Edmonton, Canada"),
    ("Central Standard Time", "Chicago, USA|Houston, USA|Dallas, USA|Austin, USA|New Orleans, USA|Minneapolis, USA|Nashville, USA|Winnipeg, Canada"),
    ("Central Standard Time (Mexico)", "Mexico City, Mexico|Guadalajara, Mexico|Monterrey, Mexico"),
    ("Canada Central Standard Time", "Regina, Canada"),
    ("Central America Standard Time", "Guatemala City, Guatemala|San Jos\u{E9}, Costa Rica|San Salvador, El Salvador|Managua, Nicaragua"),
    ("Eastern Standard Time", "New York, USA|Washington, USA|Boston, USA|Philadelphia, USA|Atlanta, USA|Miami, USA|Orlando, USA|Detroit, USA|Toronto, Canada|Montreal, Canada|Ottawa, Canada"),
    ("Eastern Standard Time (Mexico)", "Canc\u{FA}n, Mexico"),
    ("SA Pacific Standard Time", "Bogot\u{E1}, Colombia|Lima, Peru|Quito, Ecuador|Panama City, Panama|Kingston, Jamaica"),
    ("Cuba Standard Time", "Havana, Cuba"),
    ("Venezuela Standard Time", "Caracas, Venezuela"),
    ("SA Western Standard Time", "San Juan, Puerto Rico|La Paz, Bolivia|Santo Domingo, Dominican Republic|Manaus, Brazil"),
    ("Atlantic Standard Time", "Halifax, Canada|Bermuda"),
    ("Pacific SA Standard Time", "Santiago, Chile"),
    ("Newfoundland Standard Time", "St. John's, Canada"),
    ("E. South America Standard Time", "S\u{E3}o Paulo, Brazil|Rio de Janeiro, Brazil|Bras\u{ED}lia, Brazil"),
    ("Argentina Standard Time", "Buenos Aires, Argentina"),
    ("Montevideo Standard Time", "Montevideo, Uruguay"),
    ("Paraguay Standard Time", "Asunci\u{F3}n, Paraguay"),
    ("Greenland Standard Time", "Nuuk, Greenland"),
    ("Azores Standard Time", "Azores, Portugal"),
    ("Cape Verde Standard Time", "Praia, Cape Verde"),
    ("UTC", "UTC"),
    ("GMT Standard Time", "London, United Kingdom|Manchester, United Kingdom|Edinburgh, United Kingdom|Dublin, Ireland|Lisbon, Portugal"),
    ("Greenwich Standard Time", "Reykjav\u{ED}k, Iceland|Accra, Ghana|Dakar, Senegal|Abidjan, Ivory Coast"),
    ("Morocco Standard Time", "Casablanca, Morocco"),
    ("W. Europe Standard Time", "Berlin, Germany|Hamburg, Germany|Munich, Germany|Frankfurt, Germany|Cologne, Germany|Amsterdam, Netherlands|Vienna, Austria|Zurich, Switzerland|Rome, Italy|Milan, Italy|Stockholm, Sweden|Oslo, Norway|Luxembourg"),
    ("Romance Standard Time", "Paris, France|Marseille, France|Brussels, Belgium|Madrid, Spain|Barcelona, Spain|Copenhagen, Denmark"),
    ("Central Europe Standard Time", "Prague, Czechia|Budapest, Hungary|Belgrade, Serbia|Bratislava, Slovakia|Ljubljana, Slovenia"),
    ("Central European Standard Time", "Warsaw, Poland|Krak\u{F3}w, Poland|Zagreb, Croatia|Sarajevo, Bosnia|Skopje, North Macedonia"),
    ("W. Central Africa Standard Time", "Lagos, Nigeria|Algiers, Algeria|Tunis, Tunisia|Kinshasa, Congo|Luanda, Angola"),
    ("GTB Standard Time", "Athens, Greece|Bucharest, Romania"),
    ("FLE Standard Time", "Helsinki, Finland|Kyiv, Ukraine|Riga, Latvia|Sofia, Bulgaria|Tallinn, Estonia|Vilnius, Lithuania"),
    ("E. Europe Standard Time", "Chi\u{219}in\u{103}u, Moldova"),
    ("Egypt Standard Time", "Cairo, Egypt"),
    ("Israel Standard Time", "Jerusalem, Israel|Tel Aviv, Israel"),
    ("West Bank Standard Time", "Gaza, Palestine|Ramallah, Palestine"),
    ("Middle East Standard Time", "Beirut, Lebanon"),
    ("Libya Standard Time", "Tripoli, Libya"),
    ("South Africa Standard Time", "Johannesburg, South Africa|Cape Town, South Africa|Harare, Zimbabwe|Lusaka, Zambia|Maputo, Mozambique"),
    ("Jordan Standard Time", "Amman, Jordan"),
    ("Syria Standard Time", "Damascus, Syria"),
    ("Turkey Standard Time", "Istanbul, Turkey|Ankara, Turkey"),
    ("Russian Standard Time", "Moscow, Russia|Saint Petersburg, Russia"),
    ("Belarus Standard Time", "Minsk, Belarus"),
    ("Arab Standard Time", "Riyadh, Saudi Arabia|Kuwait City, Kuwait|Doha, Qatar|Manama, Bahrain"),
    ("Arabic Standard Time", "Baghdad, Iraq"),
    ("E. Africa Standard Time", "Nairobi, Kenya|Addis Ababa, Ethiopia|Kampala, Uganda|Dar es Salaam, Tanzania|Mogadishu, Somalia"),
    ("Iran Standard Time", "Tehran, Iran"),
    ("Arabian Standard Time", "Dubai, United Arab Emirates|Abu Dhabi, United Arab Emirates|Muscat, Oman"),
    ("Azerbaijan Standard Time", "Baku, Azerbaijan"),
    ("Georgian Standard Time", "Tbilisi, Georgia"),
    ("Caucasus Standard Time", "Yerevan, Armenia"),
    ("Mauritius Standard Time", "Port Louis, Mauritius"),
    ("Afghanistan Standard Time", "Kabul, Afghanistan"),
    ("Pakistan Standard Time", "Karachi, Pakistan|Lahore, Pakistan|Islamabad, Pakistan"),
    ("West Asia Standard Time", "Tashkent, Uzbekistan"),
    ("Qyzylorda Standard Time", "Astana, Kazakhstan|Almaty, Kazakhstan"),
    ("India Standard Time", "Delhi, India|Mumbai, India|Bangalore, India|Chennai, India|Kolkata, India|Hyderabad, India"),
    ("Sri Lanka Standard Time", "Colombo, Sri Lanka"),
    ("Nepal Standard Time", "Kathmandu, Nepal"),
    ("Bangladesh Standard Time", "Dhaka, Bangladesh"),
    ("Myanmar Standard Time", "Yangon, Myanmar"),
    ("SE Asia Standard Time", "Bangkok, Thailand|Jakarta, Indonesia|Hanoi, Vietnam|Ho Chi Minh City, Vietnam|Phnom Penh, Cambodia"),
    ("China Standard Time", "Beijing, China|Shanghai, China|Shenzhen, China|Hong Kong|Macau"),
    ("Singapore Standard Time", "Singapore|Kuala Lumpur, Malaysia|Manila, Philippines|Bali, Indonesia"),
    ("Taipei Standard Time", "Taipei, Taiwan"),
    ("W. Australia Standard Time", "Perth, Australia"),
    ("Tokyo Standard Time", "Tokyo, Japan|Osaka, Japan|Kyoto, Japan"),
    ("Korea Standard Time", "Seoul, South Korea|Busan, South Korea"),
    ("Cen. Australia Standard Time", "Adelaide, Australia"),
    ("AUS Eastern Standard Time", "Sydney, Australia|Melbourne, Australia|Canberra, Australia"),
    ("New Zealand Standard Time", "Auckland, New Zealand|Wellington, New Zealand"),
];

/// How a clock elsewhere differs from the one here.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct There {
    pub hour: u16,
    pub minute: u16,
    /// -1 if it is still yesterday there, 1 if it is tomorrow already.
    pub day: i32,
    /// How many minutes it is ahead.
    pub ahead: i32,
}

impl There {
    /// Such as `Tomorrow`, and nothing if it is the same day.
    pub fn day_name(&self) -> &'static str {
        match self.day {
            ..=-1 => "Yesterday",
            0 => "",
            _ => "Tomorrow",
        }
    }
}

fn cities() -> impl Iterator<Item = (&'static str, &'static str)> {
    ZONES.iter().flat_map(|(zone, cities)| cities.split('|').map(|city| (city, *zone)))
}

/// Windows' name for the zone that a city is in.
pub fn zone_of(city: &str) -> Option<&'static str> {
    cities().find(|(own, _)| *own == city).map(|(_, zone)| zone)
}

/// Letters as they are typed without a mark over them.
fn plain(text: &str) -> String {
    text.to_lowercase().chars().map(|c| match c {
        '\u{E1}' | '\u{E3}' | '\u{103}' => 'a',
        '\u{E9}' => 'e',
        '\u{ED}' => 'i',
        '\u{F3}' => 'o',
        '\u{FA}' => 'u',
        '\u{219}' => 's',
        _ => c,
    }).collect()
}

/// Cities with this in their name, those that start with it first. Without a word, all of them by name.
pub fn find(words: &str) -> Vec<&'static str> {
    let words = plain(words.trim());
    let rank = |city: &str| {
        let city = plain(city);
        if city.starts_with(&words) { Some(0) } else if city.contains(&format!(" {words}")) { Some(1) } else { city.contains(&words).then_some(2) }
    };
    let mut all: Vec<_> = cities().filter_map(|(city, _)| Some((rank(city)?, city))).collect();
    all.sort_by_key(|(rank, city)| (*rank, plain(city)));
    all.into_iter().map(|(_, city)| city).collect()
}

fn minutes(time: &SYSTEMTIME) -> i64 {
    let mut since = Default::default();
    let _ = unsafe { SystemTimeToFileTime(time, &mut since) };
    ((since.dwHighDateTime as i64) << 32 | since.dwLowDateTime as i64) / 600_000_000
}

/// Every zone that Windows knows, by its name. Reading them goes through a hundred keys of the registry.
fn zones() -> &'static HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION> {
    static ZONES: OnceLock<HashMap<String, DYNAMIC_TIME_ZONE_INFORMATION>> = OnceLock::new();
    ZONES.get_or_init(|| {
        let all = (0..).map_while(|i| {
            let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
            (unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) } == 0).then_some(zone)
        });
        all.map(|zone| (String::from_utf16_lossy(zone.TimeZoneKeyName.split(|unit| *unit == 0).next().unwrap_or_default()), zone)).collect()
    })
}

/// What clocks show now in one of Windows' zones.
pub fn in_zone(name: &str) -> Option<There> {
    let zone = zones().get(name)?;
    let (there, here) = unsafe {
        let mut there = SYSTEMTIME::default();
        SystemTimeToTzSpecificLocalTimeEx(Some(zone), &GetSystemTime(), &mut there).ok()?;
        (minutes(&there), minutes(&GetLocalTime()))
    };
    const DAY: i64 = 24 * 60;
    let of_day = there.rem_euclid(DAY) as u16;
    // Zones differ by quarters of an hour, but the clock may move on between the two readings.
    let ahead = ((there - here) as f32 / 5.0).round() as i32 * 5;
    Some(There { hour: of_day / 60, minute: of_day % 60, day: (there.div_euclid(DAY) - here.div_euclid(DAY)) as i32, ahead })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_knows_every_zone() {
        for (zone, _) in ZONES {
            assert!(in_zone(zone).is_some(), "{zone}");
        }
        assert!(in_zone("Nowhere").is_none());
    }

    #[test]
    fn other_places_have_other_times() {
        let ahead = |zone| in_zone(zone).unwrap().ahead;
        assert_eq!(ahead("India Standard Time") - ahead("UTC"), 330);
        assert_eq!(ahead("Tokyo Standard Time") - ahead("India Standard Time"), 210);
    }

    #[test]
    fn cities_are_found_by_any_word() {
        assert_eq!(find("new y"), ["New York, USA"]);
        assert_eq!(find("sao")[0], "S\u{E3}o Paulo, Brazil");
        assert_eq!(find("york")[0], "New York, USA");
        assert!(find("japan").len() == 3 && find("").len() > 180 && find("xyz").is_empty());
        assert_eq!(zone_of("Tokyo, Japan"), Some("Tokyo Standard Time"));
        let mut names = find("");
        names.dedup();
        assert_eq!(names.len(), find("").len());
    }
}
