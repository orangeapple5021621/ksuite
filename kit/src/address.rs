//! Addresses that are for a program, such as `mailto:a@b.c`, and what can be done with them where there is none.

use crate::settings::{self, Settings};

/// What addresses are called that begin like this.
const NAMES: [(&str, &str); 7] = [
    ("mailto", "email addresses"),
    ("tel", "phone numbers"),
    ("callto", "phone numbers"),
    ("sms", "text messages"),
    ("webcal", "calendars"),
    ("webcals", "calendars"),
    ("search-ms", "searches"),
];

/// Something that works without a program for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    Gmail,
    Outlook,
    Browser,
    Copy,
}

use Way::*;

impl Way {
    pub fn all(kind: &str) -> &'static [Self] {
        match kind {
            "mailto" => &[Gmail, Outlook, Copy],
            "webcal" | "webcals" => &[Browser, Copy],
            _ => &[Copy],
        }
    }

    fn word(self) -> &'static str {
        match self {
            Gmail => "gmail",
            Outlook => "outlook",
            Browser => "browser",
            Copy => "copy",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Gmail => "Gmail",
            Outlook => "Outlook on the web",
            Browser => "The browser",
            Copy => "Only copy it",
        }
    }
}

/// What somebody wants for all addresses of a kind.
#[derive(Clone, PartialEq, Debug)]
pub enum Choice {
    Way(Way),
    /// The class of a program, as Windows keeps it.
    Class(String),
    File(String),
}

const CLASS: &str = "class ";
const FILE: &str = "file ";

impl Choice {
    pub fn of(kind: &str) -> Option<Self> {
        Self::read(Settings::load().text(&setting(kind)))
    }

    fn read(text: &str) -> Option<Self> {
        let known = || [Gmail, Outlook, Browser, Copy].into_iter().find(|way| way.word() == text).map(Self::Way);
        let class = text.strip_prefix(CLASS).map(|class| Self::Class(class.into()));
        class.or_else(|| text.strip_prefix(FILE).map(|file| Self::File(file.into()))).or_else(known)
    }

    fn write(&self) -> String {
        match self {
            Self::Way(way) => way.word().into(),
            Self::Class(class) => format!("{CLASS}{class}"),
            Self::File(file) => format!("{FILE}{file}"),
        }
    }

    pub fn keep(&self, kind: &str) {
        settings::change(&setting(kind), &self.write());
    }

    /// From now on somebody is asked again.
    pub fn forget(kind: &str) {
        settings::change(&setting(kind), "");
    }
}

fn setting(kind: &str) -> String {
    format!("link {kind}")
}

/// What addresses of this kind are called.
pub fn named(kind: &str) -> String {
    NAMES.iter().find(|(known, _)| *known == kind).map_or_else(|| format!("{kind}: links"), |(_, name)| name.to_string())
}

#[derive(Clone, PartialEq, Debug)]
pub struct Address {
    pub whole: String,
    /// How it begins, such as `mailto`.
    pub kind: String,
}

impl Address {
    /// It comes from a website or another program, so nothing in it may pass for a second word on a command line.
    pub fn read(text: &str) -> Option<Self> {
        let (kind, rest) = text.trim().split_once(':')?;
        let is_kind = kind.len() > 1 && kind.starts_with(|c: char| c.is_ascii_alphabetic()) && kind.bytes().all(|c| c.is_ascii_alphanumeric() || b"+-.".contains(&c));
        let clean: String = rest.chars().filter(|c| !c.is_control()).collect();
        is_kind.then(|| Self { whole: format!("{kind}:{}", clean.replace('"', "%22")), kind: kind.to_ascii_lowercase() })
    }

    /// What stands behind the kind, without what else it asks for.
    pub fn target(&self) -> String {
        let rest = &self.whole[self.kind.len() + 1..];
        let end = if self.is_far() { rest.len() } else { rest.find('?').unwrap_or(rest.len()) };
        decoded(rest[..end].trim_start_matches('/'))
    }

    /// Whether it names a place on the internet.
    fn is_far(&self) -> bool {
        self.kind.starts_with("webcal")
    }

    /// The page on which a way goes on.
    pub fn page(&self, way: Way) -> Option<String> {
        let is_empty = self.target().is_empty() && !self.whole.contains('?');
        Some(match way {
            Gmail if is_empty => "https://mail.google.com/".into(),
            Gmail => format!("https://mail.google.com/mail/?extsrc=mailto&url={}", encoded(&self.whole)),
            Outlook if is_empty => "https://outlook.live.com/mail/".into(),
            Outlook => {
                let more = self.whole.split_once('?').map_or("", |(_, more)| more);
                let fields = more.split('&').filter_map(|field| field.split_once('=')).filter(|(name, _)| ["to", "cc", "bcc", "subject", "body"].contains(&name.to_ascii_lowercase().as_str()));
                let more: String = fields.map(|(name, text)| format!("&{}={}", name.to_ascii_lowercase(), encoded(&decoded(text)))).collect();
                format!("https://outlook.live.com/mail/deeplink/compose?to={}{more}", encoded(&self.target()))
            }
            Browser => format!("https://{}", self.whole[self.kind.len() + 1..].trim_start_matches('/')),
            Copy => return None,
        })
    }

    /// What is worth copying.
    pub fn essence(&self) -> String {
        if NAMES.iter().any(|(known, _)| *known == self.kind) && !self.is_far() { self.target() } else { self.whole.clone() }
    }
}

pub fn encoded(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") }).collect()
}

pub fn decoded(text: &str) -> String {
    let (bytes, mut plain, mut at) = (text.as_bytes(), Vec::new(), 0);
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten().and_then(|code| u8::from_str_radix(code, 16).ok());
        plain.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&plain).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Address {
        Address::read(text).unwrap()
    }

    #[test]
    fn addresses_are_taken_apart() {
        let mail = read("MailTo:jo%40x.y?subject=A%20%26%20b");
        assert_eq!((mail.kind.as_str(), mail.target().as_str(), mail.essence().as_str()), ("mailto", "jo@x.y", "jo@x.y"));
        assert_eq!((read("tel:+12 34").target(), read("tel://12").target()), ("+12 34".into(), "12".into()));
        assert_eq!(read("webcal://a.b/c.ics?x=1").essence(), "webcal://a.b/c.ics?x=1");
        assert_eq!(read("steam://run/1").essence(), "steam://run/1");
        assert!([r"C:\a.txt", "plain", ":x", "a b:c", "1a:b"].iter().all(|text| Address::read(text).is_none()));
    }

    #[test]
    fn nothing_passes_for_a_second_word() {
        assert_eq!(read("mailto:a\" --pick \"b\r\n").whole, "mailto:a%22 --pick %22b");
    }

    #[test]
    fn ways_lead_to_pages() {
        let mail = read("mailto:a@b.c,d@e.f?Subject=A%20%26%20b&body=x%0Ay&evil=1");
        assert_eq!(mail.page(Gmail).unwrap(), "https://mail.google.com/mail/?extsrc=mailto&url=mailto%3Aa%40b.c%2Cd%40e.f%3FSubject%3DA%2520%2526%2520b%26body%3Dx%250Ay%26evil%3D1");
        assert_eq!(mail.page(Outlook).unwrap(), "https://outlook.live.com/mail/deeplink/compose?to=a%40b.c%2Cd%40e.f&subject=A%20%26%20b&body=x%0Ay");
        assert_eq!((read("mailto:").page(Gmail).unwrap().as_str(), mail.page(Copy)), ("https://mail.google.com/", None));
        assert_eq!(read("webcal://a.b/c.ics").page(Browser).unwrap(), "https://a.b/c.ics");
    }

    #[test]
    fn choices_are_kept_as_text() {
        for choice in [Choice::Way(Outlook), Choice::Class("Mail.Url.mailto".into()), Choice::File(r"C:\a b.exe".into())] {
            assert_eq!(Choice::read(&choice.write()), Some(choice));
        }
        assert_eq!((Choice::read(""), Choice::read("x")), (None, None));
    }

    #[test]
    fn letters_survive_the_way_into_an_address() {
        assert_eq!(decoded(&encoded("Grüße & 100% 🙂")), "Grüße & 100% 🙂");
        assert_eq!((decoded("100%"), decoded("%zz%4"), decoded("%é")), ("100%".into(), "%zz%4".into(), "%é".into()));
    }
}
