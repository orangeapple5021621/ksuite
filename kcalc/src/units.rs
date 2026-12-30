//! What is measured in more than one way, and today's rates between currencies.

use std::sync::Mutex;

pub struct Kind {
    pub name: &'static str,
    pub glyph: &'static str,
    /// Name, sign, how much of the first one it is, and where its zero lies.
    pub units: &'static [(&'static str, &'static str, f64, f64)],
    /// What is chosen at first.
    pub usual: (usize, usize),
}

const fn kind(name: &'static str, glyph: &'static str, usual: (usize, usize), units: &'static [(&'static str, &'static str, f64, f64)]) -> Kind {
    Kind { name, glyph, units, usual }
}

pub const KINDS: [Kind; 12] = [
    kind("Length", "\u{ED5E}", (2, 6), &[
        ("Millimetres", "mm", 0.001, 0.0), ("Centimetres", "cm", 0.01, 0.0), ("Metres", "m", 1.0, 0.0), ("Kilometres", "km", 1000.0, 0.0), ("Micrometres", "\u{B5}m", 1e-6, 0.0),
        ("Inches", "in", 0.0254, 0.0), ("Feet", "ft", 0.3048, 0.0), ("Yards", "yd", 0.9144, 0.0), ("Miles", "mi", 1609.344, 0.0), ("Nautical miles", "nmi", 1852.0, 0.0),
    ]),
    kind("Weight", "\u{E7B8}", (2, 5), &[
        ("Milligrams", "mg", 1e-6, 0.0), ("Grams", "g", 0.001, 0.0), ("Kilograms", "kg", 1.0, 0.0), ("Tonnes", "t", 1000.0, 0.0),
        ("Ounces", "oz", 0.028349523125, 0.0), ("Pounds", "lb", 0.45359237, 0.0), ("Stone", "st", 6.35029318, 0.0), ("Short tons", "tn", 907.18474, 0.0),
    ]),
    kind("Temperature", "\u{E9CA}", (0, 1), &[("Celsius", "\u{B0}C", 1.0, 0.0), ("Fahrenheit", "\u{B0}F", 5.0 / 9.0, -160.0 / 9.0), ("Kelvin", "K", 1.0, -273.15)]),
    kind("Volume", "\u{EC32}", (1, 6), &[
        ("Millilitres", "ml", 0.001, 0.0), ("Litres", "l", 1.0, 0.0), ("Cubic metres", "m\u{B3}", 1000.0, 0.0), ("Teaspoons", "tsp", 0.00492892159375, 0.0), ("Tablespoons", "tbsp", 0.01478676478125, 0.0),
        ("Cups", "cup", 0.2365882365, 0.0), ("Fluid ounces", "fl oz", 0.0295735295625, 0.0), ("Pints", "pt", 0.473176473, 0.0), ("Gallons", "gal", 3.785411784, 0.0), ("Gallons (UK)", "gal", 4.54609, 0.0),
    ]),
    kind("Area", "\u{E7A8}", (1, 5), &[
        ("Square centimetres", "cm\u{B2}", 0.0001, 0.0), ("Square metres", "m\u{B2}", 1.0, 0.0), ("Hectares", "ha", 10000.0, 0.0), ("Square kilometres", "km\u{B2}", 1e6, 0.0),
        ("Square inches", "in\u{B2}", 0.00064516, 0.0), ("Square feet", "ft\u{B2}", 0.09290304, 0.0), ("Acres", "ac", 4046.8564224, 0.0), ("Square miles", "mi\u{B2}", 2589988.110336, 0.0),
    ]),
    kind("Speed", "\u{EC49}", (1, 2), &[
        ("Metres per second", "m/s", 1.0, 0.0), ("Kilometres per hour", "km/h", 1.0 / 3.6, 0.0), ("Miles per hour", "mph", 0.44704, 0.0), ("Knots", "kn", 1852.0 / 3600.0, 0.0), ("Feet per second", "ft/s", 0.3048, 0.0),
    ]),
    kind("Time", "\u{E823}", (2, 1), &[
        ("Seconds", "s", 1.0, 0.0), ("Minutes", "min", 60.0, 0.0), ("Hours", "h", 3600.0, 0.0), ("Days", "d", 86400.0, 0.0), ("Weeks", "wk", 604800.0, 0.0),
        ("Years", "yr", 31557600.0, 0.0), ("Milliseconds", "ms", 0.001, 0.0), ("Microseconds", "\u{B5}s", 1e-6, 0.0),
    ]),
    kind("Data", "\u{EDA2}", (4, 8), &[
        ("Bits", "bit", 0.125, 0.0), ("Bytes", "B", 1.0, 0.0), ("Kilobytes", "KB", 1e3, 0.0), ("Megabytes", "MB", 1e6, 0.0), ("Gigabytes", "GB", 1e9, 0.0), ("Terabytes", "TB", 1e12, 0.0),
        ("Kibibytes", "KiB", 1024.0, 0.0), ("Mebibytes", "MiB", 1048576.0, 0.0), ("Gibibytes", "GiB", 1073741824.0, 0.0), ("Tebibytes", "TiB", 1099511627776.0, 0.0), ("Megabits", "Mbit", 125000.0, 0.0), ("Gigabits", "Gbit", 1.25e8, 0.0),
    ]),
    kind("Energy", "\u{E945}", (1, 3), &[
        ("Joules", "J", 1.0, 0.0), ("Kilojoules", "kJ", 1000.0, 0.0), ("Calories", "cal", 4.184, 0.0), ("Kilocalories", "kcal", 4184.0, 0.0), ("Kilowatt hours", "kWh", 3.6e6, 0.0), ("British thermal units", "BTU", 1055.05585262, 0.0),
    ]),
    kind("Power", "\u{E83E}", (1, 2), &[("Watts", "W", 1.0, 0.0), ("Kilowatts", "kW", 1000.0, 0.0), ("Horsepower (US)", "hp", 745.69987158227, 0.0), ("Horsepower (metric)", "PS", 735.49875, 0.0), ("BTU per minute", "BTU/min", 17.5842642103333, 0.0)]),
    kind("Pressure", "\u{EC4A}", (1, 3), &[
        ("Pascals", "Pa", 1.0, 0.0), ("Bars", "bar", 1e5, 0.0), ("Atmospheres", "atm", 101325.0, 0.0), ("Pounds per square inch", "psi", 6894.75729316836, 0.0), ("Kilopascals", "kPa", 1000.0, 0.0), ("Millimetres of mercury", "mmHg", 133.322387415, 0.0),
    ]),
    kind("Angle", "\u{E7AD}", (0, 1), &[("Degrees", "\u{B0}", 1.0, 0.0), ("Radians", "rad", 57.29577951308232, 0.0), ("Gradians", "gon", 0.9, 0.0)]),
];

pub fn convert(kind: &Kind, value: f64, from: usize, to: usize) -> f64 {
    let ((_, _, factor, zero), (_, _, other, other_zero)) = (kind.units[from], kind.units[to]);
    if from == to { value } else { (value * factor + zero - other_zero) / other }
}

/// The European Central Bank writes down every working day what one euro is worth.
const RATES: &str = "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml";
const NAMES: [(&str, &str); 31] = [
    ("USD", "US dollar"), ("EUR", "Euro"), ("GBP", "British pound"), ("JPY", "Japanese yen"), ("CHF", "Swiss franc"), ("CAD", "Canadian dollar"), ("AUD", "Australian dollar"), ("CNY", "Chinese yuan"),
    ("BGN", "Bulgarian lev"), ("BRL", "Brazilian real"), ("CZK", "Czech koruna"), ("DKK", "Danish krone"), ("HKD", "Hong Kong dollar"), ("HUF", "Hungarian forint"), ("IDR", "Indonesian rupiah"), ("ILS", "Israeli shekel"),
    ("INR", "Indian rupee"), ("ISK", "Icelandic krona"), ("KRW", "South Korean won"), ("MXN", "Mexican peso"), ("MYR", "Malaysian ringgit"), ("NOK", "Norwegian krone"), ("NZD", "New Zealand dollar"), ("PHP", "Philippine peso"),
    ("PLN", "Polish zloty"), ("RON", "Romanian leu"), ("SEK", "Swedish krona"), ("SGD", "Singapore dollar"), ("THB", "Thai baht"), ("TRY", "Turkish lira"), ("ZAR", "South African rand"),
];

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Rates {
    pub day: String,
    /// Sign, name, and how many of it are one euro. The best known come first.
    pub all: Vec<(String, String, f64)>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Fetched {
    Not,
    Coming,
    Failed,
    There(Rates),
}

pub static FETCHED: Mutex<Fetched> = Mutex::new(Fetched::Not);

/// Asks for the rates once, and calls `done` when there is an answer.
pub fn fetch(done: impl Fn() + Send + 'static) {
    let mut fetched = FETCHED.lock().unwrap();
    if !matches!(*fetched, Fetched::Not | Fetched::Failed) {
        return;
    }
    *fetched = Fetched::Coming;
    std::thread::spawn(move || {
        let text = kit::fetch::whole(RATES, 1 << 16).ok().flatten().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        *FETCHED.lock().unwrap() = text.and_then(|text| read(&text)).map_or(Fetched::Failed, Fetched::There);
        done();
    });
}

fn read(text: &str) -> Option<Rates> {
    let value = |part: &str, name: &str| {
        let rest = &part[part.find(name)? + name.len()..];
        let quote = rest.chars().next().filter(|c| ['\'', '"'].contains(c))?;
        rest[1..].split(quote).next().map(String::from)
    };
    let day = value(text, "time=")?;
    let mut all: Vec<(String, String, f64)> = text.split("currency=").skip(1).filter_map(|part| {
        let sign = value(&format!("currency={part}"), "currency=").filter(|sign| sign.len() == 3)?;
        let rate = value(part, "rate=")?.parse().ok().filter(|rate: &f64| rate.is_finite() && *rate > 0.0)?;
        let name = NAMES.iter().find(|(known, _)| *known == sign).map_or(sign.clone(), |(_, name)| name.to_string());
        Some((sign, name, rate))
    }).collect();
    all.push(("EUR".into(), "Euro".into(), 1.0));
    all.sort_by_key(|(sign, ..)| NAMES.iter().position(|(known, _)| known == sign).unwrap_or(NAMES.len()));
    (all.len() > 5).then_some(Rates { day, all })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measures_fit_together() {
        let go = |name: &str, value, from: &str, to: &str| {
            let kind = KINDS.iter().find(|kind| kind.name == name).unwrap();
            let at = |wanted: &str| kind.units.iter().position(|(unit, ..)| *unit == wanted).unwrap();
            (convert(kind, value, at(from), at(to)) * 1e6).round() / 1e6
        };
        assert_eq!(go("Length", 1.0, "Miles", "Kilometres"), 1.609344);
        assert_eq!(go("Temperature", 100.0, "Celsius", "Fahrenheit"), 212.0);
        assert_eq!(go("Temperature", -40.0, "Fahrenheit", "Celsius"), -40.0);
        assert_eq!(go("Temperature", 0.0, "Kelvin", "Celsius"), -273.15);
        assert_eq!(go("Weight", 1.0, "Stone", "Pounds"), 14.0);
        assert_eq!(go("Volume", 1.0, "Gallons", "Cups"), 16.0);
        assert_eq!(go("Data", 1.0, "Gibibytes", "Mebibytes"), 1024.0);
        assert_eq!(go("Speed", 36.0, "Kilometres per hour", "Metres per second"), 10.0);
        for kind in &KINDS {
            assert!(kind.usual.0 < kind.units.len() && kind.usual.1 < kind.units.len() && kind.usual.0 != kind.usual.1, "{}", kind.name);
        }
    }

    #[test]
    fn rates_are_read() {
        let list: String = ["USD", "JPY", "CHF", "GBP", "XYZ"].iter().map(|sign| format!("<Cube currency='{sign}' rate='1.5'/>")).collect();
        let rates = read(&format!("<Cube><Cube time='2026-12-29'>{list}</Cube></Cube>")).unwrap();
        assert_eq!((rates.day.as_str(), rates.all.len()), ("2026-12-29", 6));
        assert_eq!(rates.all.iter().map(|(sign, ..)| sign.as_str()).collect::<Vec<_>>(), ["USD", "EUR", "GBP", "JPY", "CHF", "XYZ"]);
        assert!(read("<html>nothing</html>").is_none() && read("time='x' currency='USD' rate='-1'").is_none());
    }
}
