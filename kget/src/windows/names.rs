//! Shortens names the way the catalogue does, so that "Python 3.13.2 (64-bit)" on this PC is found there as "python".

/// Forms of companies, which some write and others leave out.
const FORMS: [&str; 41] = [
    "AB", "AD", "AG", "APS", "AS", "ASA", "BV", "CO", "CV", "DOO", "EV", "GES", "GESMBH", "GMBH", "INC", "KG", "KS", "PS", "LLC", "LP", "LTD", "LTDA", "MBH", "NV", "PLC", "SL", "PTY", "PVT", "SA", "SARL",
    "SC", "SCA", "SP", "SPA", "SRL", "SRO", "COMPANY", "CORP", "CORPORATION", "HOLDING", "HOLDINGS",
];
const MORE_FORMS: [&str; 3] = ["INCORPORATED", "LIMITED", "SUBSIDIARY"];
/// What a program is made for, as names say it, and what the catalogue writes behind the short name.
const PROCESSORS: [(&str, &str); 15] = [
    ("32/64 BIT", ""), ("32/64-BIT", ""), ("X86-64", "(X64)"), ("X86_64", "(X64)"), ("AMD64", "(X64)"), ("X64", "(X64)"), ("64-BIT", "(X64)"), ("64 BIT", "(X64)"), ("64BIT", "(X64)"), ("X32", "(X86)"),
    ("X86", "(X86)"), ("32-BIT", "(X86)"), ("32 BIT", "(X86)"), ("32BIT", "(X86)"), ("ARM64", "(Arm64)"),
];
/// Words that announce a version.
const ANNOUNCES: [&str; 11] = ["VERSION", "VER.", "VER", "V.", "V", "RC", "R", "SP", "P", "BUILD", "RELEASE"];

/// The short name, and the same with what it is made for behind it, if the name says so.
pub fn of_program(name: &str) -> (String, Option<String>) {
    let mut text = unwrapped(name).replace("https://", "").replace("http://", "");
    let made_for = without_processor(&mut text);
    without_language(&mut text);
    loop {
        let before = text.clone();
        text = without_brackets(&text);
        text = without_versions(&text);
        text = text.trim_matches(|c: char| !c.is_alphanumeric() && c != '+' && c != ')' && c != ']').trim().to_string();
        if text.len() > 3 && text.to_uppercase().ends_with(" EN") {
            text.truncate(text.len() - 3);
        }
        if text == before {
            break;
        }
    }
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '+' && c != '&').filter(|word| !word.is_empty()).collect();
    let kept = words.iter().enumerate().filter(|(i, word)| *i == 0 || !is_form(word)).map(|(_, word)| *word).collect::<String>();
    let short = plain(&kept);
    let full = (!made_for.is_empty()).then(|| format!("{short}{made_for}"));
    (short, full)
}

pub fn of_maker(name: &str) -> String {
    let text = without_versions(&without_brackets(&unwrapped(name)));
    // "S.A." is one word, but "Acme, Inc" are two.
    let text = text.replace("/", "").replace('.', if text.split('.').all(|part| part.trim().chars().count() < 3) { "" } else { " " });
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    plain(&words.enumerate().take_while(|(i, word)| *i == 0 || !is_form(word)).map(|(_, word)| word).collect::<String>())
}

fn plain(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn is_form(word: &str) -> bool {
    FORMS.iter().chain(&MORE_FORMS).any(|form| form.eq_ignore_ascii_case(word))
}

fn unwrapped(name: &str) -> String {
    let mut text = name.trim();
    while let Some(inside) = [('"', '"'), ('(', ')')].iter().find_map(|(open, close)| text.strip_prefix(*open)?.strip_suffix(*close)) {
        text = inside.trim();
    }
    text.to_string()
}

/// Whether nothing touches this place that would make it part of a longer word.
fn stands_alone(text: &str, from: usize, to: usize) -> bool {
    let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    !is_word(text[..from].chars().next_back()) && !is_word(text[to..].chars().next())
}

fn without_processor(text: &mut String) -> &'static str {
    let mut found = "";
    for (words, short) in PROCESSORS {
        // Only these letters change their size without changing their length.
        while let Some(at) = text.to_ascii_uppercase().find(words).filter(|at| stands_alone(text, *at, at + words.len())) {
            let end = at + words.len();
            let more = if text[end..].to_ascii_uppercase().starts_with(" EDITION") { 8 } else { 0 };
            text.replace_range(at..end + more, "");
            found = short;
        }
    }
    found
}

/// Takes away "en-US" and its like.
fn without_language(text: &mut String) {
    let letters: Vec<(usize, char)> = text.char_indices().collect();
    let found = letters.windows(5).find(|five| {
        let is_letter = |i: usize| five[i].1.is_ascii_alphabetic();
        is_letter(0) && is_letter(1) && five[2].1 == '-' && is_letter(3) && is_letter(4) && stands_alone(text, five[0].0, five[4].0 + 1) && is_language(&text[five[0].0..five[4].0 + 1])
    });
    if let Some(at) = found.map(|five| five[0].0) {
        text.replace_range(at..at + 5, "");
    }
}

fn is_language(name: &str) -> bool {
    unsafe { windows::Win32::Globalization::IsValidLocaleName(&windows::core::HSTRING::from(name)) }.as_bool()
}

/// Takes away what stands in brackets, from the inside out, but for the numbers Microsoft gives its updates.
fn without_brackets(text: &str) -> String {
    let mut text = text.to_string();
    while let Some((open, close)) = innermost(&text) {
        let inside = text[open + 1..close].to_string();
        let is_update = inside.strip_prefix("KB").is_some_and(|number| !number.is_empty() && number.bytes().all(|c| c.is_ascii_digit()));
        text.replace_range(open..=close, if is_update { &inside } else { " " });
    }
    text
}

fn innermost(text: &str) -> Option<(usize, usize)> {
    let mut open = None;
    for (at, c) in text.char_indices() {
        match (c, open) {
            ('(' | '[', _) => open = Some(at),
            (')' | ']', Some(from)) => return Some((from, at)),
            _ => {}
        }
    }
    None
}

/// Takes away numbers with points in them and numbers that are announced as versions. "Office 2021" keeps its own.
fn without_versions(text: &str) -> String {
    let letters: Vec<char> = text.chars().collect();
    let (mut kept, mut at) = (String::new(), 0);
    while at < letters.len() {
        let before = at.checked_sub(1).map(|before| letters[before]);
        match version_at(&letters, at, before) {
            Some(end) => {
                kept.push(' ');
                at = end;
            }
            None => {
                kept.push(letters[at]);
                at += 1;
            }
        }
    }
    kept
}

/// Where the version ends that begins here.
fn version_at(letters: &[char], from: usize, before: Option<char>) -> Option<usize> {
    let is_digit = |at: usize| letters.get(at).is_some_and(char::is_ascii_digit);
    let announced = ANNOUNCES.iter().filter(|_| !before.is_some_and(char::is_alphabetic)).find_map(|word| {
        let mut end = from + word.len();
        let fits = letters.get(from..end)?.iter().zip(word.chars()).all(|(a, b)| a.eq_ignore_ascii_case(&b));
        while fits && letters.get(end) == Some(&' ') && word.len() > 2 {
            end += 1;
        }
        (fits && is_digit(end)).then_some(end)
    });
    let first = announced.unwrap_or(from);
    if !is_digit(first) || announced.is_none() && before.is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let (mut at, mut points) = (first, 0);
    loop {
        match letters.get(at) {
            Some('0'..='9') => {}
            Some('.' | '-' | '_') if is_digit(at + 1) => points += 1,
            Some('-' | '_' | '+') if points > 0 && letters.get(at + 1).is_some_and(|c| c.is_alphanumeric()) => {}
            Some(c) if c.is_alphanumeric() && points > 0 => {}
            _ => break,
        }
        at += 1;
    }
    if announced.is_some() && points == 0 && letters.get(at).is_some_and(|c| c.eq_ignore_ascii_case(&'R')) {
        at += 1;
    }
    (points > 0 || announced.is_some()).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_shortened() {
        let short = |name: &str| of_program(name).0;
        assert_eq!(short("Python 3.13.2 (64-bit)"), "python");
        assert_eq!(of_program("7-Zip 26.07 (x64)").1.as_deref(), Some("7zip(X64)"));
        assert_eq!(short("Mozilla Firefox (x64 en-US)"), "mozillafirefox");
        assert_eq!((short("Notepad++"), short("Unity 2021"), short("Git")), ("notepad".into(), "unity2021".into(), "git".into()));
        assert_eq!(short("League of Legends (Korea server)"), "leagueoflegends");
        assert_eq!((short("\u{B9AC}\u{ADF8} 1.2"), short("")), ("\u{B9AC}\u{ADF8}".into(), String::new()));
    }

    #[test]
    fn makers_are_shortened() {
        assert_eq!(of_maker("Microsoft Corporation"), "microsoft");
        assert_eq!(of_maker("Oracle and/or its affiliates"), "oracleandoritsaffiliates");
        assert_eq!((of_maker("Igor Pavlov"), of_maker("Valve Corp."), of_maker("Notepad++ Team")), ("igorpavlov".into(), "valve".into(), "notepadteam".into()));
    }

    #[test]
    #[ignore = "wants the catalogue in KGET_INDEX"]
    fn the_catalogue_does_the_same() {
        let index = kit::sqlite::Database::open(&std::env::var("KGET_INDEX").unwrap()).unwrap();
        let mut short: std::collections::HashMap<i64, Vec<String>> = Default::default();
        index.ask("SELECT package, norm_name FROM norm_names2", |row| (row.number(0), row.text(1))).unwrap().into_iter().for_each(|(id, name)| short.entry(id).or_default().push(name));
        let names = index.ask("SELECT rowid, name FROM packages", |row| (row.number(0), row.text(1))).unwrap();
        let wrong: Vec<_> = names.iter().filter(|(id, name)| !short.get(id).is_some_and(|all| all.contains(&of_program(name).0))).collect();
        println!("{} of {} differ", wrong.len(), names.len());
        for (id, name) in wrong.iter().step_by((wrong.len() / 60).max(1)) {
            println!("{name:?}: {:?} but {:?}", of_program(name).0, short.get(id));
        }
        assert!(wrong.len() * 50 < names.len());
    }
}
