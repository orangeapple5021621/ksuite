//! Newer versions of the suite. GitHub has a list of the packages for Linux, each with a signature that only the holder
//! of the key can write, so whoever takes over that place can still not make anybody install something else.

use crate::fetch;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

pub const PLACE: &str = "https://github.com/orangeapple5021621/ksuite/releases";
const LIST: &str = "update-linux.txt";
/// Lies next to a package that was fetched, and says that it is genuine.
const PROOF: &str = "signed.txt";
/// The public half of the key that signs the packages for Windows, too.
#[cfg(not(feature = "rehearse"))]
const KEY: &str = include_str!("../../../ksetup/src/key.txt");
/// Belongs to a key that is no secret.
#[cfg(feature = "rehearse")]
const KEY: &str = include_str!("../../../ksetup/examples/key for tests.txt");

type Version = (u32, u32, u32);

#[derive(Clone, PartialEq, Debug)]
pub struct Package {
    pub version: String,
    name: String,
    pub size: u64,
    sum: Vec<u8>,
    /// What was signed, and the signature.
    proof: String,
}

fn numbers(version: &str) -> Option<Version> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    let is_whole = hex.len() % 2 == 0 && hex.is_ascii();
    is_whole.then(|| (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(&hex[at..at + 2], 16).ok()).collect())?
}

impl Package {
    /// `K Suite VERSION SIZE SUM NAME`, and the signature of that.
    fn read(what: &str, signature: &str, key: &str) -> Option<Self> {
        let key = VerifyingKey::from_sec1_bytes(&[&[4], &bytes(key.trim())?[..]].concat()).ok()?;
        key.verify(what.as_bytes(), &Signature::from_slice(&bytes(signature.trim())?).ok()?).ok()?;
        let words: Vec<&str> = what.strip_prefix("K Suite ")?.split(' ').collect();
        let [version, size, sum, name] = words[..] else { return None };
        numbers(version)?;
        let is_plain = !name.starts_with('.') && name.bytes().all(|letter| letter.is_ascii_alphanumeric() || b"._-".contains(&letter));
        let proof = format!("{what}\n{signature}\n");
        Some(Self { proof, version: version.into(), name: name.into(), size: size.parse().ok()?, sum: bytes(sum)?.try_into().ok().map(|sum: [u8; 32]| sum.to_vec())? }).filter(|_| is_plain)
    }

    /// Whether the system has a list of packages in which this one takes the place of the one before.
    pub fn is_for_a_list(&self) -> bool {
        ending() != UNPACKED
    }

    /// Whether this file is the package, down to the last byte.
    fn is(&self, file: &Path) -> bool {
        let sum = || {
            let (mut file, mut sum, mut part) = (File::open(file)?, Sha256::new(), vec![0; 1 << 20]);
            loop {
                match file.read(&mut part)? {
                    0 => return Ok::<_, io::Error>(sum.finalize()),
                    read => sum.update(&part[..read]),
                }
            }
        };
        file.metadata().is_ok_and(|about| about.len() == self.size) && sum().is_ok_and(|sum| sum[..] == self.sum[..])
    }

    /// Fetches it, says how much of it is there, and returns where it lies.
    pub fn load(&self, tell: impl Fn(u64)) -> Result<PathBuf, String> {
        let (folder, file) = (folder(), folder().join(&self.name));
        if self.is(&file) {
            return Ok(file);
        }
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).and_then(|_| fs::write(folder.join(PROOF), &self.proof)).map_err(|error| error.to_string())?;
        fetch::file(&format!("{PLACE}/download/v{}/{}", self.version, self.name), &file, self.size, tell)?;
        if self.is(&file) {
            return Ok(file);
        }
        let _ = fs::remove_file(file);
        Err("The package is not the one that was announced, so it was deleted".into())
    }
}

const UNPACKED: &str = "-linux-x86_64.tar.gz";

/// What the package is called that the suite came in here.
fn ending() -> &'static str {
    let is_listed = |folder: &str, begin: &str| fs::read_dir(folder).is_ok_and(|all| all.flatten().any(|one| one.file_name().to_string_lossy().starts_with(begin)));
    match () {
        _ if is_listed("/var/lib/dpkg/info", "ksuite.list") => "_amd64.deb",
        _ if is_listed("/var/lib/pacman/local", "ksuite-") => "-x86_64.pkg.tar.gz",
        _ => UNPACKED,
    }
}

fn folder() -> PathBuf {
    crate::settings::folder().join("update")
}

/// Whether this file is a package of the suite as it was made.
pub fn is_genuine(file: &Path) -> bool {
    let (Some(name), Ok(proof)) = (file.file_name(), fs::read_to_string(file.with_file_name(PROOF))) else { return false };
    in_list(&proof, &name.to_string_lossy(), KEY).is_ok_and(|package| package.is_some_and(|package| package.is(file)))
}

/// The package for this PC, if there is a newer one than `own`.
pub fn look(own: &str) -> Result<Option<Package>, String> {
    let list = fetch::text(&format!("{PLACE}/latest/download/{LIST}"))?.unwrap_or_default();
    let found = in_list(&list, ending(), KEY)?.filter(|package| numbers(&package.version) > numbers(own));
    if found.is_none() {
        let _ = fs::remove_dir_all(folder());
    }
    Ok(found)
}

fn in_list(list: &str, ending: &str, key: &str) -> Result<Option<Package>, String> {
    let lines: Vec<&str> = list.lines().collect();
    let Some(pair) = lines.chunks_exact(2).find(|pair| pair[0].ends_with(ending)) else { return Ok(None) };
    Package::read(pair[0], pair[1], key).map(Some).ok_or("The new version is not signed, so it stays where it is".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn signed(lines: &[String]) -> (String, String) {
        let key = SigningKey::from_slice(&[7; 32]).unwrap();
        let sign = |line: &String| { let signature: Signature = key.sign(line.as_bytes()); format!("{line}\n{}\n", hex(&signature.to_bytes())) };
        (lines.iter().map(sign).collect(), hex(&key.verifying_key().to_sec1_point(false).as_bytes()[1..]))
    }

    #[test]
    fn only_genuine_packages_count() {
        let sum = hex(&Sha256::digest(b"hello"));
        let (list, key) = signed(&[format!("K Suite 9.8.7 5 {sum} ksuite_9.8.7_amd64.deb"), format!("K Suite 9.8.7 6 {sum} ksuite-9.8.7-1-x86_64.pkg.tar.gz")]);
        let found = in_list(&list, "_amd64.deb", &key).unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.size, found.name.as_str()), ("9.8.7", 5, "ksuite_9.8.7_amd64.deb"));
        assert_eq!(in_list(&list, ".pkg.tar.gz", &key).unwrap().unwrap().size, 6);
        assert_eq!(in_list(&list, ".rpm", &key), Ok(None));
        for (from, to) in [("9.8.7 5", "9.8.8 5"), (" 5 ", " 7 "), ("K Suite", "K Suit"), ("ksuite_", "other_")] {
            assert!(in_list(&list.replacen(from, to, 1), "_amd64.deb", &key).is_err(), "{to}");
        }
        assert!(in_list(&list, "_amd64.deb", KEY).is_err());
        let file = std::env::temp_dir().join(format!("kit newer {}", std::process::id()));
        fs::write(&file, "hello").unwrap();
        assert!(found.is(&file));
        fs::write(&file, "hellO").unwrap();
        assert!(!found.is(&file));
        fs::remove_file(file).unwrap();
    }

    /// Written by `ksetup/examples/seal.rs` with the key for tests.
    #[test]
    fn what_windows_has_signed_is_read_here() {
        let (list, key) = (include_str!("../../../ksetup/examples/packages for tests.txt"), include_str!("../../../ksetup/examples/key for tests.txt"));
        let found = in_list(list, "-x86_64.pkg.tar.gz", key).unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.size, found.name.as_str()), ("9.8.7", 10, "ksuite-9.8.7-1-x86_64.pkg.tar.gz"));
    }

    #[test]
    fn names_lead_nowhere_else() {
        for name in ["../x_amd64.deb", ".x_amd64.deb", "a/b_amd64.deb"] {
            let (list, key) = signed(&[format!("K Suite 1.2.3 5 {} {name}", "00".repeat(32))]);
            assert!(in_list(&list, "_amd64.deb", &key).is_err(), "{name}");
        }
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(numbers("1.10.0") > numbers("1.9.9"));
        assert_eq!([numbers("1.0"), numbers("1.0.0.1"), numbers("1.x.0")], [None; 3]);
    }
}
