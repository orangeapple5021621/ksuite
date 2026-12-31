//! How Spotify's page reaches the suite: it may ask this PC for an address, and nothing else. The bar listens there
//! and opens the window for the looks. Only pages that can read Kify's own files know the address.

use std::hash::{BuildHasher, RandomState};
use std::net::{Ipv4Addr, TcpListener};
use std::path::PathBuf;

/// Below those that Windows gives to programs by itself.
const PORTS: std::ops::Range<u16> = 20_000..45_000;

#[derive(Clone, PartialEq, Debug)]
pub struct Door {
    pub port: u16,
    pub key: String,
}

fn note() -> PathBuf {
    crate::settings::folder().join("music").join("door.txt")
}

fn random() -> u64 {
    RandomState::new().hash_one(std::process::id())
}

impl Door {
    fn read(text: &str) -> Option<Self> {
        let (port, key) = text.trim().split_once(' ')?;
        let is_whole = key.len() == 32 && key.bytes().all(|letter| letter.is_ascii_hexdigit());
        Some(Self { port: port.parse().ok()?, key: key.into() }).filter(|_| is_whole)
    }

    /// The one that was made for this PC.
    pub fn known() -> Option<Self> {
        Self::read(&std::fs::read_to_string(note()).ok()?)
    }

    /// The one for this PC, made now if there is none.
    pub fn made() -> Option<Self> {
        Self::known().or_else(|| {
            // Windows keeps some numbers for itself, and other programs may have taken theirs.
            let is_free = |port: &u16| TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).is_ok();
            let port = (0..20).map(|_| PORTS.start + (random() % PORTS.len() as u64) as u16).find(is_free)?;
            let door = Self { port, key: format!("{:016x}{:016x}", random(), random()) };
            std::fs::create_dir_all(note().parent()?).ok()?;
            std::fs::write(note(), format!("{} {}", door.port, door.key)).ok()?;
            Some(door)
        })
    }

    pub fn address(&self) -> String {
        format!("http://{}:{}/{}", Ipv4Addr::LOCALHOST, self.port, self.key)
    }

    /// Whether `request` is what our page sends, and not somebody trying doors.
    pub fn opens_for(&self, request: &[u8]) -> bool {
        request.starts_with(format!("POST /{} HTTP/", self.key).as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_opens_it() {
        let door = Door::read("20123 0123456789abcdef0123456789abcdef\r\n").unwrap();
        assert_eq!(door.address(), "http://127.0.0.1:20123/0123456789abcdef0123456789abcdef");
        assert!(door.opens_for(b"POST /0123456789abcdef0123456789abcdef HTTP/1.1\r\nHost: x"));
        for request in ["GET /0123456789abcdef0123456789abcdef HTTP/1.1", "POST /0123456789abcdef HTTP/1.1", "POST / HTTP/1.1", ""] {
            assert!(!door.opens_for(request.as_bytes()), "{request}");
        }
        assert!(["", "20123", "20123 short", "x 0123456789abcdef0123456789abcdef"].iter().all(|text| Door::read(text).is_none()));
    }
}
