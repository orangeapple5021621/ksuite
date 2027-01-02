//! What the cards have to do with a Linux desktop.

use crate::{apps, leave};

/// Turns the PC off, or whatever this row of `POWER` stands for.
pub fn leave(row: usize) {
    leave::carry_out(apps::POWER[row].1.trim_start_matches("power:"));
}

/// 0 is Sunday. The language that dates are written in says which country this is.
pub fn first_day_of_week() -> u32 {
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    first_day(&set("LC_ALL").or_else(|| set("LC_TIME")).or_else(|| set("LANG")).unwrap_or_default())
}

/// https://github.com/unicode-org/cldr/blob/main/common/supplemental/supplementalData.xml
fn first_day(language: &str) -> u32 {
    const SUNDAY: &str = "AG AS BD BR BS BT BW BZ CA CO DM DO ET GT GU HK HN ID IL IN JM JP KE KH KR LA MH MM MO MT MX MZ NI NP PA PE PH PK PR PT PY SA SG SV TH TT TW UM US VE VI WS YE ZA ZW";
    const SATURDAY: &str = "AE AF BH DJ DZ EG IQ IR JO KW LY OM QA SD SY";
    let country = language.split(['.', '@']).next().and_then(|name| name.split('_').nth(1)).unwrap_or_default();
    let is_in = |all: &str| !country.is_empty() && all.split(' ').any(|one| one == country);
    if is_in(SUNDAY) { 0 } else if is_in(SATURDAY) { 6 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks_begin_where_the_country_begins_them() {
        assert_eq!(["en_US.UTF-8", "de_DE@euro", "ar_EG", "C.UTF-8", ""].map(first_day), [0, 1, 6, 1, 1]);
    }
}
