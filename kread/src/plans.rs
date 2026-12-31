//! Dates out of calendars (`.ics`): what, when, where and with whom.

use crate::book::{field, head, plain, quiet};
use crate::mime::{self, Entry};
use crate::when::{self, date, days, weekday, DAY};
use kwrite::model::Block;

const WEEK: [(&str, &str); 7] = [("MO", "Monday"), ("TU", "Tuesday"), ("WE", "Wednesday"), ("TH", "Thursday"), ("FR", "Friday"), ("SA", "Saturday"), ("SU", "Sunday")];

/// A moment as a calendar writes it: a whole day, or a time on the clocks of somewhere.
#[derive(Clone, Debug, PartialEq)]
struct Moment {
    /// What the clocks there show, counted in seconds since 1970.
    shows: i64,
    is_day: bool,
    zone: Zone,
}

#[derive(Clone, Debug, PartialEq)]
enum Zone {
    World,
    /// Wherever one is.
    Here,
    Named(String),
}

/// How the clocks of a zone go: since when, by which rule every year, and how far ahead of the world.
#[derive(Debug)]
struct Clock {
    since: i64,
    /// The month, which of its weekdays, and that weekday.
    rule: Option<(i64, i64, i64)>,
    ahead: i64,
}

fn read_moment(entry: &Entry) -> Option<Moment> {
    let text = entry.value.trim();
    let (day, clock) = text.split_once('T').map_or((text, None), |(day, clock)| (day, Some(clock)));
    let number = |text: &str, from: usize, to: usize| text.get(from..to).and_then(|part| part.parse::<i64>().ok());
    let (month, of_month) = (number(day, 4, 6)?, number(day, 6, 8)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&of_month) {
        return None;
    }
    let shows = days(number(day, 0, 4)?, month, of_month) * DAY;
    let Some(clock) = clock else { return Some(Moment { shows, is_day: true, zone: Zone::Here }) };
    let shows = shows + number(clock, 0, 2)? * 3600 + number(clock, 2, 4)? * 60;
    let zone = if clock.ends_with('Z') { Zone::World } else { entry.told("TZID").next().map_or(Zone::Here, |zone| Zone::Named(zone.trim_matches('/').into())) };
    Some(Moment { shows, is_day: false, zone })
}

/// `P1DT2H30M` in seconds.
fn read_length(text: &str) -> Option<i64> {
    let text = text.trim().trim_start_matches(['+', '-']).strip_prefix('P')?;
    let (mut seconds, mut number) = (0, 0i64);
    for letter in text.chars() {
        let each = match letter {
            '0'..='9' => {
                number = number.checked_mul(10)?.checked_add(letter as i64 - '0' as i64)?;
                continue;
            }
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => 0,
        };
        seconds += number.min(1_000_000) * each;
        number = 0;
    }
    Some(seconds)
}

/// The second Sunday of March, or the last with -1.
fn nth(year: i64, month: i64, which: i64, day: i64) -> i64 {
    if which > 0 {
        let first = days(year, month, 1);
        return first + (day - weekday(first)).rem_euclid(7) + (which - 1) * 7;
    }
    let last = if month == 12 { days(year + 1, 1, 1) } else { days(year, month + 1, 1) } - 1;
    last - (weekday(last) - day).rem_euclid(7) + (which + 1) * 7
}

fn part<'a>(rule: &'a str, name: &str) -> Option<&'a str> {
    rule.split(';').filter_map(|part| part.split_once('=')).find(|(own, _)| own.eq_ignore_ascii_case(name)).map(|(_, value)| value)
}

/// `-1SU` as which one, and the weekday.
fn weekday_of(text: &str) -> Option<(i64, i64)> {
    let at = text.len().checked_sub(2)?;
    let day = WEEK.iter().position(|(name, _)| text.get(at..).is_some_and(|own| own.eq_ignore_ascii_case(name)))? as i64;
    Some((text[..at].parse().unwrap_or(0), day))
}

/// The zones that a calendar describes.
fn read_zones(entries: &[Entry]) -> Vec<(String, Vec<Clock>)> {
    let mut zones: Vec<(String, Vec<Clock>)> = Vec::new();
    let mut clock: Option<Clock> = None;
    for entry in entries {
        let value = entry.value.trim();
        let kind = value.to_uppercase();
        match (entry.name.as_str(), &mut clock) {
            ("BEGIN", _) if kind == "VTIMEZONE" => zones.push((String::new(), Vec::new())),
            ("TZID", None) => {
                if let Some((name, _)) = zones.last_mut().filter(|(name, _)| name.is_empty()) {
                    *name = value.trim_matches('/').into();
                }
            }
            ("BEGIN", _) if kind == "STANDARD" || kind == "DAYLIGHT" => clock = Some(Clock { since: i64::MIN, rule: None, ahead: 0 }),
            ("END", _) if kind == "STANDARD" || kind == "DAYLIGHT" => {
                if let (Some((_, clocks)), Some(clock)) = (zones.last_mut(), clock.take()) {
                    clocks.push(clock);
                }
            }
            ("DTSTART", Some(clock)) => clock.since = read_moment(entry).map_or(i64::MIN, |moment| moment.shows),
            ("TZOFFSETTO", Some(clock)) => {
                let number: i64 = value.get(..5).unwrap_or(value).parse().unwrap_or(0);
                clock.ahead = (number.abs() / 100 * 3600 + number.abs() % 100 * 60) * number.signum();
            }
            ("RRULE", Some(clock)) => {
                clock.rule = part(value, "BYMONTH").and_then(|month| month.parse().ok()).zip(part(value, "BYDAY").and_then(weekday_of)).map(|(month, (which, day))| (month, which, day)).filter(|(month, which, _)| (1..=12).contains(month) && *which != 0);
            }
            _ => {}
        }
    }
    zones
}

/// How far ahead of the world the clocks of a zone are when they show `shows`.
fn ahead(clocks: &[Clock], shows: i64) -> Option<i64> {
    let (year, ..) = date(shows.div_euclid(DAY));
    let begins = |clock: &Clock| {
        let Some((month, which, day)) = clock.rule else { return Some(clock.since).filter(|since| *since <= shows) };
        let of_day = clock.since.rem_euclid(DAY);
        [year, year - 1].into_iter().map(|year| nth(year, month, which, day) * DAY + of_day).find(|begins| *begins <= shows)
    };
    let latest = clocks.iter().filter_map(|clock| Some((begins(clock)?, clock.ahead))).max_by_key(|(begins, _)| *begins);
    latest.or_else(|| clocks.first().map(|clock| (0, clock.ahead))).map(|(_, ahead)| ahead)
}

/// What the clocks here show then, and the zone if that is not known.
fn turned(moment: &Moment, zones: &[(String, Vec<Clock>)]) -> (i64, Option<String>) {
    match &moment.zone {
        Zone::World => (when::here(moment.shows), None),
        Zone::Here => (moment.shows, None),
        Zone::Named(name) => match zones.iter().find(|(own, _)| own == name).and_then(|(_, clocks)| ahead(clocks, moment.shows)) {
            Some(ahead) => (when::here(moment.shows - ahead), None),
            None => (moment.shows, Some(name.clone())),
        },
    }
}

fn span(from: &Moment, to: Option<&Moment>, zones: &[(String, Vec<Clock>)]) -> String {
    let (start, zone) = turned(from, zones);
    let place = zone.map(|zone| format!(" ({zone})")).unwrap_or_default();
    let end = to.map(|to| turned(to, zones).0);
    if from.is_day {
        // The day on which it ends is no longer part of it.
        let last = end.map_or(start, |end| (end - DAY).max(start));
        return if last == start { format!("{}, all day", when::day_words(start)) } else { format!("{} to {}", when::day_words(start), when::day_words(last)) };
    }
    match end.filter(|end| *end > start) {
        None => format!("{}{place}", when::words(start)),
        Some(end) if end.div_euclid(DAY) == start.div_euclid(DAY) => format!("{} to {}{place}", when::words(start), when::time_words(end)),
        Some(end) => format!("{} to {}{place}", when::words(start), when::words(end)),
    }
}

fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

/// How often it comes again, in words.
fn again(rule: &str, start: i64) -> Option<String> {
    let every: i64 = part(rule, "INTERVAL").and_then(|every| every.parse().ok()).unwrap_or(1);
    let unit = match part(rule, "FREQ")?.to_uppercase().as_str() {
        "DAILY" => "day",
        "WEEKLY" => "week",
        "MONTHLY" => "month",
        "YEARLY" => "year",
        "HOURLY" => "hour",
        _ => return None,
    };
    let mut words = if every > 1 { format!("Every {every} {unit}s") } else { format!("Every {unit}") };
    let which = |at: i64| match at {
        -1 => "last ".to_string(),
        1 => "first ".into(),
        2 => "second ".into(),
        3 => "third ".into(),
        4 => "fourth ".into(),
        5 => "fifth ".into(),
        _ => String::new(),
    };
    let days: Vec<String> = part(rule, "BYDAY").map(|days| days.split(',').filter_map(weekday_of).map(|(at, day)| format!("{}{}", which(at), WEEK[day as usize].1)).collect()).unwrap_or_default();
    if !days.is_empty() {
        words += &format!(" on {}{}", if unit == "month" { "the " } else { "" }, listed(&days));
    } else if let Some(day) = part(rule, "BYMONTHDAY") {
        words += &format!(" on day {}", day.replace(',', ", "));
    } else if unit == "week" {
        words += &format!(" on {}", WEEK[weekday(start.div_euclid(DAY)) as usize].1);
    }
    if let Some(count) = part(rule, "COUNT") {
        words += &format!(", {count} times");
    } else if let Some(end) = part(rule, "UNTIL").and_then(|until| read_moment(&Entry { value: until.into(), ..Entry::default() })) {
        words += &format!(", until {}", when::day_words(end.shows));
    }
    Some(words)
}

/// A name, or the address where there is none, and what they answered.
fn person(entry: &Entry) -> String {
    let address = entry.value.trim();
    let address = if address.to_lowercase().starts_with("mailto:") { &address[7..] } else { address };
    let name = entry.told("CN").next().map_or(address.to_string(), |name| if name.contains('@') || address.is_empty() { name.into() } else { format!("{name} <{address}>") });
    let answer = match entry.told("PARTSTAT").next().map(str::to_uppercase).as_deref() {
        Some("ACCEPTED") => " (comes)",
        Some("DECLINED") => " (does not come)",
        Some("TENTATIVE") => " (maybe)",
        _ => "",
    };
    name + answer
}

struct Plan {
    begins: Option<i64>,
    name: String,
    blocks: Vec<Block>,
}

fn plan(entries: &[Entry], zones: &[(String, Vec<Clock>)]) -> Plan {
    let find = |name: &str| entries.iter().find(|entry| entry.name == name);
    let text = |name: &str| find(name).map(Entry::text).unwrap_or_default();
    let (start, due) = (find("DTSTART").and_then(read_moment), find("DUE").and_then(read_moment));
    let end = find("DTEND").and_then(read_moment).or_else(|| {
        let start = start.as_ref()?;
        Some(Moment { shows: start.shows + read_length(&find("DURATION")?.value)?, ..start.clone() })
    });
    let begins = start.as_ref().or(due.as_ref()).map(|moment| turned(moment, zones).0);
    let name = text("SUMMARY");
    let mut blocks = vec![Block::Line(head(&name))];
    match text("STATUS").to_uppercase().as_str() {
        "CANCELLED" => blocks.push(quiet("This was called off.")),
        "TENTATIVE" => blocks.push(quiet("This is not certain yet.")),
        _ => {}
    }
    let repeats = find("RRULE").and_then(|rule| again(&rule.value, begins.unwrap_or(0))).unwrap_or_default();
    let people: Vec<String> = entries.iter().filter(|entry| entry.name == "ATTENDEE").map(person).collect();
    let address = text("URL");
    let fields = [
        field("When", &start.map(|start| span(&start, end.as_ref(), zones)).unwrap_or_default(), None),
        field("Due", &due.map(|due| span(&due, None, zones)).unwrap_or_default(), None),
        field("Repeats", &repeats, None),
        field("Where", &text("LOCATION"), None),
        field("From", &find("ORGANIZER").map(person).unwrap_or_default(), None),
        field("With", &people.join("\n"), None),
        field("Web page", &address, Some(address.clone()).filter(|address| address.starts_with("http"))),
    ];
    blocks.extend(fields.into_iter().flatten());
    let words = text("DESCRIPTION");
    if !words.trim().is_empty() {
        blocks.push(Block::Line(Default::default()));
        blocks.extend(plain(words.trim()));
    }
    Plan { begins, name: if name.trim().is_empty() { "Untitled".into() } else { name.trim().into() }, blocks }
}

/// Every date in the file as they follow each other, with its name.
pub fn read(bytes: &[u8]) -> Option<Vec<(String, Vec<Block>)>> {
    let entries = mime::entries(bytes);
    let zones = read_zones(&entries);
    let mut plans = Vec::new();
    let mut from = None;
    let mut inner = 0;
    let mut own: Vec<usize> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        let kind = entry.value.trim().to_uppercase();
        let is_plan = ["VEVENT", "VTODO", "VJOURNAL"].contains(&kind.as_str());
        match entry.name.as_str() {
            "BEGIN" if is_plan => (from, own) = (Some(at), Vec::new()),
            "END" if is_plan && from.take().is_some() => {
                let lines: Vec<Entry> = own.iter().map(|at| Entry { name: entries[*at].name.clone(), told: entries[*at].told.clone(), value: entries[*at].value.clone() }).collect();
                plans.push(plan(&lines, &zones));
            }
            // What rings a bell has a description of its own.
            "BEGIN" => inner += 1,
            "END" => inner -= 1,
            _ if from.is_some() && inner <= 1 => own.push(at),
            _ => {}
        }
    }
    plans.sort_by_key(|plan| plan.begins.unwrap_or(i64::MAX));
    (!plans.is_empty()).then(|| plans.into_iter().map(|plan| (plan.name, plan.blocks)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use kwrite::model::Piece;

    fn words(blocks: &[Block]) -> String {
        let lines = blocks.iter().filter_map(|block| if let Block::Line(line) = block { Some(line) } else { None });
        lines.map(|line| line.pieces.iter().map(|piece| if let Piece::Text(text, _) = piece { text.as_str() } else { "" }).collect::<String>()).collect::<Vec<_>>().join("|")
    }

    const ZONE: &str = "BEGIN:VTIMEZONE\nTZID:Europe/Berlin\nBEGIN:DAYLIGHT\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nDTSTART:19700329T020000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nEND:DAYLIGHT\nBEGIN:STANDARD\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nDTSTART:19701025T030000\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\nEND:STANDARD\nEND:VTIMEZONE\n";

    #[test]
    fn clocks_of_other_places_are_turned_into_ours() {
        let zones = read_zones(&mime::entries(ZONE.as_bytes()));
        let at = |year, month, day, hour: i64| ahead(&zones[0].1, days(year, month, day) * DAY + hour * 3600).unwrap() / 3600;
        assert_eq!([at(2026, 1, 5, 12), at(2026, 3, 29, 1), at(2026, 3, 29, 2), at(2026, 7, 1, 0), at(2026, 10, 25, 2), at(2026, 10, 25, 3), at(2026, 12, 31, 23)], [1, 1, 2, 2, 2, 1, 1]);
        let moment = |zone: &str| Moment { shows: days(2026, 7, 1) * DAY + 12 * 3600, is_day: false, zone: Zone::Named(zone.into()) };
        assert_eq!(turned(&moment("Europe/Berlin"), &zones), (when::here(days(2026, 7, 1) * DAY + 10 * 3600), None));
        assert_eq!(turned(&moment("Mars"), &zones).1.as_deref(), Some("Mars"));
    }

    #[test]
    fn dates_are_read() {
        let calendar = format!("BEGIN:VCALENDAR\n{ZONE}BEGIN:VEVENT\nSUMMARY:Later\nDTSTART;VALUE=DATE:20260810\nDTEND;VALUE=DATE:20260812\nEND:VEVENT\nBEGIN:VEVENT\nSUMMARY:Tea\\, cake\nDTSTART;TZID=Europe/Berlin:20260701T120000\nDURATION:PT1H30M\nLOCATION:Garden\nORGANIZER;CN=Ann:mailto:a@b.c\nATTENDEE;CN=Bo;PARTSTAT=ACCEPTED:mailto:b@b.c\nRRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5\nDESCRIPTION:Bring\\ncups\nBEGIN:VALARM\nDESCRIPTION:Bell\nEND:VALARM\nEND:VEVENT\nEND:VCALENDAR");
        let plans = read(calendar.as_bytes()).unwrap();
        assert_eq!(plans.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["Tea, cake", "Later"]);
        let text = words(&plans[0].1);
        for part in ["Repeats\tEvery 2 weeks on Monday and Wednesday, 5 times|", "Where\tGarden|", "From\tAnn <a@b.c>|", "With\tBo <b@b.c> (comes)|", "|Bring|cups"] {
            assert!(text.contains(part), "{part} in {text}");
        }
        assert!(!text.contains("Bell"));
        let start = when::here(days(2026, 7, 1) * DAY + 10 * 3600);
        assert!(text.contains(&format!("When\t{} to {}|", when::words(start), when::time_words(start + 5400))), "{text}");
        assert!(words(&plans[1].1).contains(&format!("{} to {}", when::day_words(days(2026, 8, 10) * DAY), when::day_words(days(2026, 8, 11) * DAY))));
        assert!(read(b"BEGIN:VCALENDAR\nEND:VCALENDAR").is_none());
    }

    #[test]
    fn how_often_it_comes_again_is_said_in_words() {
        let start = days(2026, 7, 1) * DAY;
        assert_eq!(again("FREQ=WEEKLY", start).unwrap(), "Every week on Wednesday");
        assert_eq!(again("FREQ=MONTHLY;BYDAY=-1FR", start).unwrap(), "Every month on the last Friday");
        assert_eq!(again("FREQ=YEARLY;INTERVAL=1", start).unwrap(), "Every year");
        assert!(again("FREQ=DAILY;UNTIL=20261231T000000Z", start).unwrap().contains("until"));
        assert_eq!(again("nonsense", start), None);
        assert_eq!([read_length("P1DT2H30M"), read_length("PT45M"), read_length("P2W"), read_length("x")], [Some(DAY + 9000), Some(2700), Some(14 * DAY), None]);
    }
}
