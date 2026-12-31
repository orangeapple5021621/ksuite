//! What somebody wants from another PC: which one, as whom, and what both share meanwhile.

use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Wish {
    /// Its name or address, maybe with a port.
    pub pc: String,
    pub user: String,
    pub fills_screen: bool,
    /// Its sound comes out here.
    pub has_sound: bool,
    pub has_microphone: bool,
    pub shares_copies: bool,
    pub shares_drives: bool,
    pub shares_printers: bool,
    /// Keeps what Windows needs for itself on a server.
    pub is_admin: bool,
    /// A PC in between, for one that cannot be reached directly.
    pub gateway: String,
    /// What a server that hands visitors on wants to know.
    pub ticket: String,
    /// The file this is from.
    pub file: String,
    /// It asks for a single program instead of the desktop, which only Windows' own can show.
    pub is_program: bool,
}

/// The name in the record, and what is switched.
type Choice = (&'static str, fn(&mut Wish) -> &mut bool);
const CHOICES: [Choice; 6] = [
    ("fill the screen", |wish| &mut wish.fills_screen),
    ("sound", |wish| &mut wish.has_sound),
    ("microphone", |wish| &mut wish.has_microphone),
    ("copies", |wish| &mut wish.shares_copies),
    ("drives", |wish| &mut wish.shares_drives),
    ("printers", |wish| &mut wish.shares_printers),
];

fn record() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"ksuite\remote.txt")
}

impl Wish {
    /// The way it was the last time.
    pub fn usual() -> Self {
        Self::recalled(&std::fs::read_to_string(record()).unwrap_or_default())
    }

    fn recalled(text: &str) -> Self {
        let mut wish = Self { has_sound: true, shares_copies: true, ..Self::default() };
        for (name, answer) in text.lines().filter_map(|line| line.split_once(" = ")) {
            if let Some((_, part)) = CHOICES.iter().find(|(known, _)| *known == name) {
                *part(&mut wish) = answer == "yes";
            }
        }
        wish
    }

    fn told(&self) -> String {
        let mut wish = self.clone();
        CHOICES.iter().map(|(name, part)| format!("{name} = {}\n", if *part(&mut wish) { "yes" } else { "no" })).collect()
    }

    /// Keeps what is shared for the next time. A file's own choices are only for that file.
    pub fn keep(&self) {
        if self.file.is_empty() {
            let _ = std::fs::write(record(), self.told());
        }
    }

    pub fn from_file(file: &Path) -> Option<Self> {
        let bytes = std::fs::read(file).ok().filter(|bytes| bytes.len() < 1 << 20)?;
        let text = match &bytes[..] {
            [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>()),
            _ => String::from_utf8_lossy(&bytes).trim_start_matches('\u{FEFF}').to_string(),
        };
        Some(Self { file: file.file_name()?.to_string_lossy().into_owned(), ..Self::from_lines(&text) })
    }

    /// `full address:s:office.example` in each line.
    fn from_lines(text: &str) -> Self {
        let read = |name: &str| {
            let own = |line: &str| {
                let mut parts = line.splitn(3, ':');
                let is_it = parts.next()?.trim().eq_ignore_ascii_case(name);
                parts.next()?;
                parts.next().filter(|_| is_it).map(|value| value.trim().to_string())
            };
            text.lines().find_map(own).filter(|value| !value.is_empty())
        };
        let number = |name| read(name).and_then(|value| value.parse::<i64>().ok());
        let mut pc = read("full address").or_else(|| read("alternate full address")).filter(|pc| kit::far::is_address(pc)).unwrap_or_default();
        if let Some(port) = number("server port").filter(|port| *port != 3389 && !pc.is_empty() && !pc.contains(':')) {
            pc = format!("{pc}:{port}");
        }
        let user = read("username").unwrap_or_default();
        let user = read("domain").filter(|_| !user.is_empty() && !user.contains(['\\', '@'])).map_or(user.clone(), |domain| format!(r"{domain}\{user}"));
        Self {
            pc,
            user,
            fills_screen: number("screen mode id") != Some(1),
            has_sound: number("audiomode").unwrap_or(0) == 0,
            has_microphone: number("audiocapturemode") == Some(1),
            shares_copies: number("redirectclipboard") != Some(0),
            shares_drives: read("drivestoredirect").is_some(),
            shares_printers: number("redirectprinters") == Some(1),
            is_admin: number("administrative session") == Some(1),
            gateway: read("gatewayhostname").filter(|name| kit::far::is_address(name) && !matches!(number("gatewayusagemethod"), Some(0 | 4))).unwrap_or_default(),
            ticket: read("loadbalanceinfo").unwrap_or_default(),
            file: String::new(),
            is_program: number("remoteapplicationmode") == Some(1),
        }
    }

    /// The name or address alone, and the port.
    pub fn place(&self) -> (&str, u16) {
        let bare = |pc: &'_ str| pc.trim_start_matches('[').trim_end_matches(']').len();
        match self.pc.rsplit_once(':') {
            // An address with several colons and no brackets has no port.
            Some((name, port)) if bare(name) > 0 && (!name.contains(':') || name.ends_with(']')) => (name, port.parse().unwrap_or(3389)),
            _ => (&self.pc, 3389),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_says_what_it_wants() {
        let wish = Wish::from_lines("screen mode id:i:1\r\nfull address:s:office.example\r\nserver port:i:3390\r\nusername:s:kim\r\ndomain:s:OFFICE\r\naudiomode:i:2\r\ndrivestoredirect:s:*\r\nredirectclipboard:i:0\r\ngatewayhostname:s:way.example\r\ngatewayusagemethod:i:1\r\n");
        assert_eq!((wish.pc.as_str(), wish.user.as_str(), wish.gateway.as_str()), ("office.example:3390", r"OFFICE\kim", "way.example"));
        assert!(!wish.fills_screen && !wish.has_sound && !wish.shares_copies && wish.shares_drives && !wish.is_program);
        assert!(Wish::from_lines("full address:s:pc /shadow:1").pc.is_empty());
        assert!(Wish::from_lines("remoteapplicationmode:i:1").is_program);
    }

    #[test]
    fn a_port_is_told_from_an_address() {
        let place = |pc: &str| {
            let wish = Wish { pc: pc.into(), ..Wish::default() };
            let (name, port) = wish.place();
            (name.to_string(), port)
        };
        assert_eq!(place("office"), ("office".into(), 3389));
        assert_eq!(place("192.0.2.1:3390"), ("192.0.2.1".into(), 3390));
        assert_eq!(place("[2001:db8::1]:3390"), ("[2001:db8::1]".into(), 3390));
        assert_eq!(place("2001:db8::1"), ("2001:db8::1".into(), 3389));
    }

    #[test]
    fn choices_are_kept() {
        let wish = Wish { has_microphone: true, shares_copies: true, ..Wish::default() };
        assert_eq!(Wish::recalled(&wish.told()), wish);
        assert!(Wish::recalled("").has_sound && !Wish::recalled("").shares_drives);
    }
}
