//! Signing in with Discord's app on the phone: it reads a code from the screen and confirms. No password passes through here.

use crate::key::Key;
use crate::net::{self, Heard, Line, Piece};
use serde::Deserialize;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{Owned, Result};
use windows::Win32::Security::Cryptography::*;

const LINE: &str = "wss://remote-auth-gateway.discord.gg/?v=2";
const EXCHANGE: &str = "https://discord.com/api/v9/users/@me/remote-auth/login";
/// How the public part of a key of 2048 bits starts and ends when it is written down.
const FRONT: [u8; 33] = [
    0x30, 0x82, 0x01, 0x22, 0x30, 0x0D, 0x06, 0x09, 0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01, 0x05, 0x00, 0x03, 0x82, 0x01, 0x0F, 0x00, 0x30, 0x82, 0x01, 0x0A, 0x02, 0x82, 0x01, 0x01, 0x00,
];
const BACK: [u8; 5] = [0x02, 0x03, 0x01, 0x00, 0x01];

pub enum Step {
    /// What the code on the screen has to say.
    Code(String),
    /// Somebody read it with their phone and is asked there.
    Seen(String),
    In(Key),
    /// Discord wants to see first that somebody is human, which only its own page can ask.
    Human,
    /// Discord's own page is there.
    Shown,
    /// The code is too old or was refused: a new one is needed.
    Again,
    Failed(&'static str),
}

#[derive(Deserialize)]
struct Word {
    op: String,
    heartbeat_interval: Option<u64>,
    encrypted_nonce: Option<String>,
    fingerprint: Option<String>,
    encrypted_user_payload: Option<String>,
    ticket: Option<String>,
}

/// One try. `told` hears every step, until `is_over` is set.
pub fn knock(is_over: &Arc<AtomicBool>, told: &dyn Fn(Step)) {
    match try_once(is_over, told) {
        Ok(step) => told(step),
        Err(_) => told(Step::Failed("Discord can't be reached. Is the internet on?")),
    }
}

fn try_once(is_over: &Arc<AtomicBool>, told: &dyn Fn(Step)) -> Result<Step> {
    let lock = Lock::new()?;
    let line = Line::open(LINE, "Origin: https://discord.com")?;
    let mut text = Vec::new();
    loop {
        if is_over.load(Relaxed) {
            line.end(true);
            return Ok(Step::Again);
        }
        if let Heard::End(_) = line.hear(&mut text)? {
            return Ok(Step::Again);
        }
        let Ok(word) = serde_json::from_slice::<Word>(&text) else { continue };
        match word.op.as_str() {
            "hello" => {
                beat(&line, is_over, word.heartbeat_interval.unwrap_or(30_000));
                line.say(&format!(r#"{{"op":"init","encoded_public_key":"{}"}}"#, base64(&lock.public()?, false)))?;
            }
            "nonce_proof" => {
                let proof = word.encrypted_nonce.and_then(|nonce| lock.open(&nonce)).unwrap_or_default();
                line.say(&format!(r#"{{"op":"nonce_proof","nonce":"{}"}}"#, base64(&proof, true)))?;
            }
            "pending_remote_init" => told(Step::Code(format!("https://discord.com/ra/{}", word.fingerprint.unwrap_or_default()))),
            "pending_ticket" => {
                let who = word.encrypted_user_payload.and_then(|who| lock.open(&who)).unwrap_or_default();
                told(Step::Seen(String::from_utf8_lossy(&who).splitn(4, ':').nth(3).unwrap_or_default().into()));
            }
            "pending_login" => {
                line.end(true);
                return Ok(exchange(&lock, &word.ticket.unwrap_or_default()));
            }
            "cancel" => return Ok(Step::Again),
            _ => {}
        }
    }
}

fn beat(line: &Arc<Line>, is_over: &Arc<AtomicBool>, every: u64) {
    let (line, is_over) = (Arc::downgrade(line), is_over.clone());
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(every));
        let Some(line) = line.upgrade() else { return };
        if is_over.load(Relaxed) {
            return line.end(true);
        }
        if line.say(r#"{"op":"heartbeat"}"#).is_err() {
            return;
        }
    });
}

fn exchange(lock: &Lock, ticket: &str) -> Step {
    #[derive(Deserialize)]
    struct Given {
        encrypted_token: String,
    }
    let body = serde_json::json!({ "ticket": ticket }).to_string().into_bytes();
    let answer = net::ask("POST", EXCHANGE, "Content-Type: application/json", vec![Piece::Bytes(body)], 1 << 16, &|_| ());
    let Ok(answer) = answer else { return Step::Failed("Discord can't be reached. Is the internet on?") };
    let given = serde_json::from_slice::<Given>(&answer.body).ok().and_then(|given| lock.open(&given.encrypted_token));
    match given.and_then(|key| String::from_utf8(key).ok()) {
        Some(key) => Step::In(Key::new(key)),
        None if String::from_utf8_lossy(&answer.body).contains("captcha") => Step::Human,
        None => {
            crate::native::note(&format!("door: {}", answer.status), std::str::from_utf8(&answer.body).ok());
            Step::Failed("Discord didn't let this program in. Try it with email and password.")
        }
    }
}

/// A key of two halves, made for one try: what is locked with the public half only opens here.
struct Lock(Owned<BCRYPT_KEY_HANDLE>);

impl Lock {
    fn new() -> Result<Self> {
        unsafe {
            let mut key = BCRYPT_KEY_HANDLE::default();
            BCryptGenerateKeyPair(BCRYPT_RSA_ALG_HANDLE, &mut key, 2048, 0).ok()?;
            let key = Owned::new(key);
            BCryptFinalizeKeyPair(*key, 0).ok()?;
            Ok(Self(key))
        }
    }

    fn public(&self) -> Result<Vec<u8>> {
        let (mut blob, mut used) = ([0u8; 1024], 0);
        unsafe { BCryptExportKey(*self.0, None, BCRYPT_RSAPUBLIC_BLOB, Some(&mut blob), &mut used, 0).ok()? };
        // The size of the head, then the exponent of three bytes, then the number itself.
        let number = &blob[size_of::<BCRYPT_RSAKEY_BLOB>() + 3..used as usize];
        Ok([&FRONT[..], number, &BACK].concat())
    }

    fn open(&self, locked: &str) -> Option<Vec<u8>> {
        let locked = from_base64(locked)?;
        let padding = BCRYPT_OAEP_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM, ..Default::default() };
        let (mut open, mut used) = (vec![0u8; 512], 0);
        unsafe { BCryptDecrypt(*self.0, Some(&locked), Some((&raw const padding).cast()), None, Some(&mut open), &mut used, BCRYPT_PAD_OAEP).ok().ok()? };
        open.truncate(used as usize);
        Some(open)
    }
}

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `for_addresses` leaves out what has a meaning in an address, and the filling at the end.
pub fn base64(bytes: &[u8], for_addresses: bool) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let whole = part.iter().fold(0u32, |whole, b| whole << 8 | *b as u32) << (8 * (3 - part.len()));
        (0..=part.len()).for_each(|i| text.push(LETTERS[(whole >> (18 - 6 * i) & 63) as usize] as char));
        (part.len()..3).filter(|_| !for_addresses).for_each(|_| text.push('='));
    }
    if for_addresses { text.replace('+', "-").replace('/', "_") } else { text }
}

fn from_base64(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut whole, mut bits) = (0u32, 0);
    for letter in text.bytes().filter(|letter| *letter != b'=') {
        whole = whole << 6 | LETTERS.iter().position(|known| *known == letter)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((whole >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_come_back() {
        for text in ["", "a", "ab", "abc", "any carnal pleas\u{fc}re"] {
            assert_eq!(from_base64(&base64(text.as_bytes(), false)).unwrap(), text.as_bytes());
        }
        assert_eq!(base64(b"any carnal pleas", false), "YW55IGNhcm5hbCBwbGVhcw==");
        assert_eq!(base64(&[0xFB, 0xFF], true), "-_8");
    }

    #[test]
    fn what_is_locked_opens() {
        let lock = Lock::new().unwrap();
        assert_eq!(lock.public().unwrap().len(), 294);
        let padding = BCRYPT_OAEP_PADDING_INFO { pszAlgId: BCRYPT_SHA256_ALGORITHM, ..Default::default() };
        let (mut locked, mut used) = ([0u8; 256], 0);
        unsafe { BCryptEncrypt(*lock.0, Some(b"hello"), Some((&raw const padding).cast()), None, Some(&mut locked), &mut used, BCRYPT_PAD_OAEP).ok().unwrap() };
        assert_eq!(lock.open(&base64(&locked, false)).unwrap(), b"hello");
    }

    /// Asks Discord for a code. Nobody reads it, so nothing comes of it.
    #[test]
    #[ignore = "needs the internet"]
    fn discord_gives_a_code() {
        let (is_over, code) = (Arc::new(AtomicBool::new(false)), std::cell::RefCell::new(String::new()));
        let line = is_over.clone();
        let told = |step| {
            if let Step::Code(text) = step {
                code.replace(text);
                line.store(true, Relaxed);
            }
        };
        let end = try_once(&is_over, &told);
        assert!(end.is_ok(), "{:?}", end.err());
        assert!(code.borrow().starts_with("https://discord.com/ra/"), "{}", code.borrow());
    }
}
