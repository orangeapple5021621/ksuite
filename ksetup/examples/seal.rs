//! `seal new KEY PUBLIC` makes a key, and `seal KEY INSTALLER VERSION OUT` writes what installed suites look for:
//! the version, size and sum of an installer, signed with that key.
#[path = "../src/seal.rs"]
#[allow(dead_code)]
mod seal;

use seal::{bytes, hex, sum, version, Release, Sum};
use std::fs::{read_to_string, write, File};
use std::io::{Error, Result};
use windows::core::Owned;
use windows::Win32::Security::Cryptography::*;

const PRIVATE: u32 = 0x3253_4345;
/// Point and secret, 32 bytes for each number.
const LONG: usize = 96;

fn main() -> Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["new", key, public] if !std::path::Path::new(key).exists() => {
            let made = unsafe { make()? };
            write(key, hex(&made))?;
            write(public, hex(&made[..64]))
        }
        ["new", key, _] => Err(Error::other(format!("{key} exists already"))),
        [key, installer, number, out] => {
            let key = bytes(read_to_string(key)?.trim()).filter(|key| key.len() == LONG).ok_or(Error::other("this is no key"))?;
            let mut file = File::open(installer)?;
            let version = version(number).ok_or(Error::other("a version looks like 1.2.3"))?;
            let what = Release { version, size: file.metadata()?.len(), sum: sum(&mut file)? }.text();
            write(out, format!("{what}\n{}\n", hex(&unsafe { sign(&key, &what)? })))?;
            println!("{what}");
            Ok(())
        }
        _ => Err(Error::other("seal new KEY PUBLIC, or seal KEY INSTALLER VERSION OUT")),
    }
}

unsafe fn make() -> Result<Vec<u8>> {
    let mut key = BCRYPT_KEY_HANDLE::default();
    BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0).ok()?;
    let key = Owned::new(key);
    BCryptFinalizeKeyPair(*key, 0).ok()?;
    let (mut blob, mut size) = ([0; 8 + LONG], 0);
    BCryptExportKey(*key, None, BCRYPT_ECCPRIVATE_BLOB, Some(&mut blob), &mut size, 0).ok()?;
    Ok(blob[8..].to_vec())
}

unsafe fn sign(key: &[u8], what: &str) -> Result<[u8; 64]> {
    let blob = [&PRIVATE.to_le_bytes()[..], &32u32.to_le_bytes(), key].concat();
    let (mut held, mut sum, mut signature, mut size) = (BCRYPT_KEY_HANDLE::default(), Sum::default(), [0; 64], 0);
    BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, what.as_bytes(), &mut sum).ok()?;
    BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, None, BCRYPT_ECCPRIVATE_BLOB, &mut held, &blob, 0).ok()?;
    let held = Owned::new(held);
    BCryptSignHash(*held, None, &sum, Some(&mut signature), &mut size, BCRYPT_FLAGS(0)).ok()?;
    Ok(signature)
}
