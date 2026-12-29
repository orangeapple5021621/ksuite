//! What a new version is and that it is genuine: a few lines that only the holder of the key can write.
//! Whoever takes over the place the versions lie in can still not make anybody install something else.

use std::fs::File;
use std::io::{Read, Result, Seek};
use windows::core::Owned;
use windows::Win32::Security::Cryptography::*;

/// The public half of the key that `examples/seal.rs` signs with.
#[cfg(not(any(test, feature = "rehearse")))]
const KEY: &str = include_str!("key.txt");
/// Belongs to a key that is no secret.
#[cfg(any(test, feature = "rehearse"))]
const KEY: &str = include_str!("../examples/key for tests.txt");

pub type Version = (u32, u32, u32);
pub type Sum = [u8; 32];

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    pub sum: Sum,
}

/// The version of this program.
pub fn own() -> Version {
    version(env!("CARGO_PKG_VERSION")).unwrap_or_default()
}

pub fn version(text: &str) -> Option<Version> {
    let mut numbers = text.split('.').map(|number| number.parse().ok());
    let version = (numbers.next()??, numbers.next()??, numbers.next()??);
    numbers.next().is_none().then_some(version)
}

pub fn named((big, middle, small): Version) -> String {
    format!("{big}.{middle}.{small}")
}

impl Release {
    /// `VERSION SIZE SUM` on the first line and its signature on the second.
    pub fn read(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let (what, signature) = (lines.next()?, bytes(lines.next()?)?);
        is_signed(what, &signature)?;
        let mut words = what.strip_prefix("K Suite ")?.split(' ');
        let release = Self { version: version(words.next()?)?, size: words.next()?.parse().ok()?, sum: bytes(words.next()?)?.try_into().ok()? };
        words.next().is_none().then_some(release)
    }

    /// The first of the two lines.
    #[allow(dead_code)]
    pub fn text(&self) -> String {
        format!("K Suite {} {} {}", named(self.version), self.size, hex(&self.sum))
    }

    /// Whether `file` is this release, down to the last byte.
    pub fn is_it(&self, file: &mut File) -> bool {
        file.metadata().is_ok_and(|about| about.len() == self.size) && sum(file).is_ok_and(|sum| sum == self.sum)
    }
}

fn is_signed(what: &str, signature: &[u8]) -> Option<()> {
    const PUBLIC: u32 = 0x3153_4345;
    let point = bytes(KEY.trim()).filter(|point| point.len() == 64)?;
    let blob = [&PUBLIC.to_le_bytes()[..], &32u32.to_le_bytes(), &point].concat();
    let mut sum = Sum::default();
    unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, what.as_bytes(), &mut sum).ok().ok()?;
        let mut key = BCRYPT_KEY_HANDLE::default();
        BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPUBLIC_BLOB, &mut key, &blob, 0).ok().ok()?;
        let key = Owned::new(key);
        BCryptVerifySignature(*key, None, &sum, signature, BCRYPT_FLAGS(0)).ok().ok()
    }
}

pub fn sum(file: &mut File) -> Result<Sum> {
    let mut sum = Sum::default();
    file.rewind()?;
    unsafe {
        let mut hash = BCRYPT_HASH_HANDLE::default();
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut hash, None, None, 0).ok()?;
        let hash = Owned::new(hash);
        let mut part = vec![0; 1 << 20];
        loop {
            match file.read(&mut part)? {
                0 => break,
                read => BCryptHashData(*hash, &part[..read], 0).ok()?,
            }
        }
        BCryptFinishHash(*hash, &mut sum, 0).ok()?;
    }
    Ok(sum)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn bytes(hex: &str) -> Option<Vec<u8>> {
    let is_whole = hex.len() % 2 == 0 && hex.is_ascii();
    is_whole.then(|| (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok()).collect())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by `examples/seal.rs` with the key for tests.
    const GENUINE: &str = include_str!("../examples/release for tests.txt");

    #[test]
    fn only_genuine_releases_count() {
        let release = Release::read(GENUINE).expect("the signature fits");
        assert_eq!((release.version, release.size, release.sum[0]), ((9, 8, 7), 11, 0xb9));
        assert_eq!(GENUINE.lines().next().unwrap(), release.text());
        for (from, to) in [("9.8.7", "9.8.8"), (" 11 ", " 12 "), ("b9", "b8"), ("K Suite ", "")] {
            assert_eq!(Release::read(&GENUINE.replacen(from, to, 1)), None, "{to}");
        }
        assert_eq!([Release::read(""), Release::read("K Suite 9.9.9 1 00\nzz"), Release::read("<html>\n<body>")], [None; 3]);
    }

    #[test]
    fn a_file_is_known_by_its_sum() {
        let path = std::env::temp_dir().join(format!("ksetup sum {}", std::process::id()));
        std::fs::write(&path, "hello world").unwrap();
        let release = Release::read(GENUINE).unwrap();
        assert!(release.is_it(&mut File::open(&path).unwrap()));
        std::fs::write(&path, "hello w0rld").unwrap();
        assert!(!release.is_it(&mut File::open(&path).unwrap()));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(version("1.10.0") > version("1.9.9") && version("2.0.0") > version("1.99.99"));
        assert_eq!([version("1.0"), version("1.0.0.1"), version("1.0.x"), version("")], [None; 4]);
        assert!(own() >= (1, 1, 0));
    }
}
