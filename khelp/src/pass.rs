//! What the helper gets: the invitation, which can be sent, and the code, which is said.

use kit::base64;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use windows::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};

/// Nothing that could be taken for something else when it is read out.
const LETTERS: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const LETTERS_OF_A_CODE: usize = 8;
const FRONT: &str = "khelp:";
const END: char = '.';
/// Where Windows breaks the lines of a certificate, and how it writes that down.
const LINE: usize = 64;
const BREAK: &str = "&#xA;";
/// An invitation of a PC with many networks has about a quarter of it.
const MOST: usize = 12_000;

/// A new code that nobody can guess, or nothing if Windows has no chance to give.
pub fn code() -> Option<String> {
    let mut code = String::new();
    while code.len() < LETTERS_OF_A_CODE {
        let mut chance = [0u8; 32];
        unsafe { BCryptGenRandom(None, &mut chance, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }.ok().ok()?;
        // Beyond the last whole round some letters would come more often than others.
        let even = chance.iter().filter(|byte| (**byte as usize) < 256 / LETTERS.len() * LETTERS.len());
        code.extend(even.map(|byte| LETTERS[*byte as usize % LETTERS.len()] as char).take(LETTERS_OF_A_CODE - code.len()));
    }
    Some(code)
}

/// The way a code is shown: in two halves.
pub fn shown(code: &str) -> String {
    let (front, back) = code.split_at(code.len().min(LETTERS_OF_A_CODE / 2));
    if back.is_empty() { front.into() } else { format!("{front} {back}") }
}

/// What somebody typed, as far as it can be a code.
pub fn typed(text: &str) -> String {
    text.to_uppercase().chars().filter(|c| LETTERS.contains(&(*c as u8)) && c.is_ascii()).take(LETTERS_OF_A_CODE).collect()
}

/// Windows' invitation as one word that can be sent with anything. The certificate in it is most of its
/// length and goes along as it is, which keeps the word short enough for a message in a chat.
pub fn wrap(invitation: &str) -> String {
    let invitation = without_near_ends(invitation);
    let short = shorter(&invitation).filter(|short| longer(short).as_deref() == Some(&*invitation));
    format!("{FRONT}{}{END}", base64::write(&short.unwrap_or(invitation.into_bytes()), true))
}

/// Finds an invitation in whatever was copied along with it.
pub fn unwrap(text: &str) -> Option<String> {
    let word = text.split_once(FRONT)?.1.split_once(END)?.0;
    if word.len() > MOST {
        return None;
    }
    let bytes = base64::read(&word.split_whitespace().collect::<String>())?;
    let invitation = longer(&bytes).or_else(|| String::from_utf8(bytes).ok())?;
    (invitation.starts_with("<E>") && invitation.trim_end().ends_with("</E>") && !invitation.contains(|c: char| c.is_control() && !matches!(c, '\r' | '\n'))).then_some(invitation)
}

/// The addresses that an invitation leads to, those of the network at home first.
pub fn places(invitation: &str) -> Vec<String> {
    let mut places: Vec<String> = invitation.split(" N=\"").skip(1).filter_map(|rest| Some(rest.split_once('"')?.0.to_string())).filter(|place| place.parse::<IpAddr>().is_ok()).collect();
    places.sort_by_key(|place| place.contains(':'));
    places
}

/// Addresses that start with fe80 only mean something on this very cable.
fn without_near_ends(invitation: &str) -> String {
    without(invitation, |place| place.starts_with("fe80:"))
}

fn without(invitation: &str, goes: impl Fn(&str) -> bool) -> String {
    let mut parts = invitation.split("<L ");
    let mut kept = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let (place, rest) = part.split_once("/>").unwrap_or((part, ""));
        if place.split_once("N=\"").and_then(|(_, name)| name.split_once('"')).is_some_and(|(name, _)| goes(name)) {
            kept.push_str(rest);
        } else {
            kept.push_str(&format!("<L {part}"));
        }
    }
    kept
}

/// The door that this PC opened in the network at home: its address there, and the number of the door.
/// Of several networks it is the one with the address `own`, as made-up ones have no router.
pub fn door(invitation: &str, own: Option<Ipv4Addr>) -> Option<(Ipv4Addr, u16)> {
    let doors = invitation.split("<L ").skip(1).filter_map(|part| {
        let read = |name: &str| part.split_once(&format!("{name}=\"")).and_then(|(_, rest)| rest.split_once('"')).map(|(value, _)| value);
        let address: Ipv4Addr = read("N")?.parse().ok()?;
        Some((address, read("P")?.parse().ok()?)).filter(|(address, _)| address.is_private())
    });
    doors.min_by_key(|(address, _)| Some(*address) != own)
}

/// The address of this PC in the network that leads to the internet. Nothing is sent to find out.
pub fn own_address() -> Option<Ipv4Addr> {
    const ANYWHERE: (Ipv4Addr, u16) = (Ipv4Addr::new(192, 0, 2, 1), 9);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(ANYWHERE).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(own) => Some(own),
        IpAddr::V6(_) => None,
    }
}

/// The same invitation for somebody elsewhere, who comes in through the router at `address`.
pub fn for_elsewhere(invitation: &str, address: Ipv4Addr, port: u16) -> String {
    let is_near = |place: &str| match place.split('%').next().unwrap_or_default().parse::<IpAddr>() {
        Ok(IpAddr::V4(_)) | Err(_) => true,
        Ok(IpAddr::V6(place)) => place.segments()[0] & 0xE000 != 0x2000,
    };
    without(invitation, is_near).replacen("</T>", &format!("<L P=\"{port}\" N=\"{address}\"/></T>"), 1)
}

/// The certificate as bytes, behind everything else.
fn shorter(invitation: &str) -> Option<Vec<u8>> {
    let (front, rest) = invitation.split_once("CE=\"")?;
    let (certificate, back) = rest.split_once('"')?;
    let bytes = base64::read(&certificate.replace(BREAK, ""))?;
    Some([format!("{front}CE=\"\"{back}\0").as_bytes(), &bytes].concat())
}

fn longer(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|byte| *byte == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    let certificate = base64::write(&bytes[end + 1..], false);
    let lines: Vec<&str> = certificate.as_bytes().chunks(LINE).filter_map(|line| std::str::from_utf8(line).ok()).collect();
    let (front, back) = text.split_once("CE=\"\"")?;
    Some(format!("{front}CE=\"{}\"{back}", lines.join(BREAK)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invitation() -> String {
        let certificate = base64::write(&(0..734).map(|i| (i * 7 % 251) as u8).collect::<Vec<_>>(), false);
        let lines: Vec<&str> = certificate.as_bytes().chunks(LINE).map(|line| std::str::from_utf8(line).unwrap()).collect();
        format!(r#"<E><A KH="LIG+4N=" KH2="sha256:3HTB=" CE="{}" ID="ksuite"/><C><T ID="1" SID="0"><L P="49759" N="fd17:625c::237c"/><L P="49761" N="fe80::2f0a:3210:5828:a848%8"/><L P="49762" N="10.0.2.15"/></T></C></E>{}"#, lines.join(BREAK), "\r\n")
    }

    #[test]
    fn an_invitation_arrives_with_whatever_is_around_it() {
        let word = wrap(&invitation());
        assert!(word.len() < 1500, "{}", word.len());
        let kept = without_near_ends(&invitation());
        assert!(!kept.contains("fe80") && kept.contains("10.0.2.15"));
        assert_eq!(unwrap(&format!("Please help me.\r\n{word} Thanks.")).unwrap(), kept);
        let (front, back) = word.split_at(700);
        assert_eq!(unwrap(&format!("{front}\r\n{back}")).unwrap(), kept);
        assert_eq!(places(&kept), ["10.0.2.15", "fd17:625c::237c"]);
    }

    #[test]
    fn somebody_elsewhere_gets_another_way() {
        let invitation = invitation().replace("fd17:625c::237c", "2001:db8::5");
        let home = (Ipv4Addr::new(10, 0, 2, 15), 49762);
        assert_eq!(door(&invitation, None), Some(home));
        let among_others = invitation.replace("<L P=\"49762\"", "<L P=\"49760\" N=\"192.168.56.1\"/><L P=\"49762\"");
        assert_eq!(door(&among_others, Some(home.0)), Some(home));
        assert_eq!(door(&among_others, Some(Ipv4Addr::new(10, 8, 0, 2))).unwrap().1, 49760);
        let far = for_elsewhere(&invitation, Ipv4Addr::new(81, 2, 69, 142), 49762);
        assert_eq!(places(&far), ["81.2.69.142", "2001:db8::5"]);
        assert_eq!(unwrap(&wrap(&far)).unwrap(), far);
        assert_eq!(places(&for_elsewhere(&self::invitation(), Ipv4Addr::new(81, 2, 69, 142), 1)), ["81.2.69.142"]);
    }

    #[test]
    fn anything_else_is_none() {
        for text in ["", "khelp:", "khelp:AAAA.", "khelp:PEU-.", "hello", "khelp:!!!."] {
            assert!(unwrap(text).is_none(), "{text}");
        }
        assert!(unwrap(&format!("{FRONT}{}.", base64::write(b"<E>\x07</E>", true))).is_none());
        assert_eq!(unwrap(&format!("{FRONT}{}.", base64::write(b"<E>x</E>", true))).unwrap(), "<E>x</E>");
    }

    #[test]
    fn codes_are_long_and_never_the_same() {
        let codes: Vec<String> = (0..200).map(|_| code().unwrap()).collect();
        assert!(codes.iter().all(|code| code.len() == LETTERS_OF_A_CODE && typed(code) == *code));
        assert_eq!(codes.iter().collect::<std::collections::HashSet<_>>().len(), codes.len());
        assert_eq!(shown("ABCD2345"), "ABCD 2345");
        assert_eq!(typed(" abcd-2345 x"), "ABCD2345");
        assert_eq!(typed("o0il1\u{e9}"), "");
        assert_eq!(shown(""), "");
    }
}
