//! The two locks around everything said in a call. Discord's server opens the outer one, to know where a packet
//! belongs. The inner one only opens for the people in the call.

use aes_gcm::aead::{AeadInPlace, KeyInit};
use aes_gcm::Aes256Gcm;
use chacha20poly1305::XChaCha20Poly1305;
use davey::{Codec, DaveSession, MediaType, ProposalsOperationType, DAVE_PROTOCOL_VERSION};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::num::NonZeroU16;

/// The front of every packet: what it is, its number, its time and whose voice it carries.
pub const HEAD: usize = 12;
const TAG: usize = 16;
/// The count at the end, which makes sure that no two packets are locked the same way.
const COUNT: usize = 4;
/// Sound, among everything that comes over the same line.
const SOUND: u8 = 120;
/// Sent a few times when somebody stops speaking. It has nothing to hide.
pub const SILENCE: [u8; 3] = [0xF8, 0xFF, 0xFE];

pub enum Outer {
    Aes(Box<Aes256Gcm>),
    ChaCha(XChaCha20Poly1305),
}

/// A packet that was opened.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Opened<'a> {
    pub voice: u32,
    pub number: u16,
    pub sound: &'a [u8],
}

impl Outer {
    /// What this program can do, the best first.
    pub const WAYS: [&'static str; 2] = ["aead_aes256_gcm_rtpsize", "aead_xchacha20_poly1305_rtpsize"];

    pub fn new(way: &str, key: &[u8]) -> Option<Self> {
        match Self::WAYS.iter().position(|known| *known == way)? {
            0 => Aes256Gcm::new_from_slice(key).ok().map(|key| Self::Aes(key.into())),
            _ => XChaCha20Poly1305::new_from_slice(key).ok().map(Self::ChaCha),
        }
    }

    /// Locks everything behind the head of `packet`.
    pub fn close(&self, packet: &mut Vec<u8>, count: u32) -> Option<()> {
        let mut once = [0; 24];
        once[..COUNT].copy_from_slice(&count.to_be_bytes());
        let (head, sound) = packet.split_at_mut_checked(HEAD)?;
        let tag: [u8; TAG] = match self {
            Self::Aes(key) => key.encrypt_in_place_detached(once[..12].into(), head, sound).ok()?.into(),
            Self::ChaCha(key) => key.encrypt_in_place_detached(once[..].into(), head, sound).ok()?.into(),
        };
        packet.extend_from_slice(&tag);
        packet.extend_from_slice(&once[..COUNT]);
        Some(())
    }

    /// Opens `packet` where it lies. Nothing for what carries no voice.
    pub fn open<'a>(&self, packet: &'a mut [u8]) -> Option<Opened<'a>> {
        let (first, second) = (*packet.first()?, *packet.get(1)?);
        if first >> 6 != 2 || second & 0x7F != SOUND {
            return None;
        }
        // Everybody may read the head, how many voices were mixed into it, and how long the rest of the head is.
        let is_longer = first & 0x10 != 0;
        let open = HEAD + (first & 0x0F) as usize * 4 + if is_longer { 4 } else { 0 };
        let end = packet.len().checked_sub(COUNT + TAG).filter(|end| *end >= open)?;
        let mut once = [0; 24];
        once[..COUNT].copy_from_slice(&packet[end + TAG..]);
        let (head, rest) = packet.split_at_mut(open);
        let (sound, tag) = rest[..end - open + TAG].split_at_mut(end - open);
        match self {
            Self::Aes(key) => key.decrypt_in_place_detached(once[..12].into(), head, sound, (&*tag).into()).ok()?,
            Self::ChaCha(key) => key.decrypt_in_place_detached(once[..].into(), head, sound, (&*tag).into()).ok()?,
        }
        let more = if is_longer { u16::from_be_bytes([head[open - 2], head[open - 1]]) as usize * 4 } else { 0 };
        let filling = if first & 0x20 != 0 { *sound.last()? as usize } else { 0 };
        let sound = &*sound;
        Some(Opened {
            voice: u32::from_be_bytes([head[8], head[9], head[10], head[11]]),
            number: u16::from_be_bytes([head[2], head[3]]),
            sound: sound.get(more..sound.len().checked_sub(filling)?)?,
        })
    }
}

/// What goes back to Discord.
#[derive(PartialEq, Debug)]
pub enum Reply {
    Text(Value),
    Bytes(Vec<u8>),
}

/// The words of the inner lock, by the numbers Discord gave them.
mod word {
    pub const PREPARED: u8 = 21;
    pub const NOW: u8 = 22;
    pub const READY: u8 = 23;
    pub const EPOCH: u8 = 24;
    pub const WITNESS: u8 = 25;
    pub const OWN_KEY: u8 = 26;
    pub const PROPOSALS: u8 = 27;
    pub const COMMIT: u8 = 28;
    pub const COMMITTED: u8 = 29;
    pub const WELCOME: u8 = 30;
    pub const REFUSED: u8 = 31;
}

/// The people of a call and the key they share. It changes whenever somebody comes or goes, so nobody
/// can listen to what was said before or after they were there.
pub struct Circle {
    me: u64,
    channel: u64,
    session: Option<DaveSession>,
    people: HashSet<u64>,
    /// Discord said that this call has no inner lock, as on a stage with an audience.
    is_open: bool,
}

impl Circle {
    /// The newest kind of inner lock that this program has.
    pub const NEWEST: u16 = DAVE_PROTOCOL_VERSION;

    pub fn new(me: u64, channel: u64) -> Self {
        Self { me, channel, session: None, people: HashSet::from([me]), is_open: false }
    }

    pub fn come(&mut self, who: u64) {
        self.people.insert(who);
    }

    pub fn go(&mut self, who: u64) {
        if who != self.me {
            self.people.remove(&who);
        }
    }

    /// Whether what is said right now can only be heard by the people in the call.
    pub fn is_closed(&self) -> bool {
        !self.is_open && self.session.as_ref().is_some_and(DaveSession::can_encrypt)
    }

    /// Everybody in the call sees the same digits, unless somebody listens in between.
    pub fn digits(&self) -> Option<&str> {
        self.session.as_ref().filter(|_| self.is_closed())?.voice_privacy_code()
    }

    /// Starts over with nobody else in it, and tells Discord how others can let this account in.
    pub fn begin(&mut self, version: u16) -> Vec<Reply> {
        let Some(version) = NonZeroU16::new(version) else {
            (self.is_open, self.session) = (true, None);
            return Vec::new();
        };
        self.is_open = false;
        let is_ready = match &mut self.session {
            Some(session) => session.reinit(version, self.me, self.channel, None).is_ok(),
            None => {
                self.session = DaveSession::new(version, self.me, self.channel, None).ok();
                self.session.is_some()
            }
        };
        let key = self.session.as_mut().filter(|_| is_ready).and_then(|session| session.create_key_package().ok());
        key.map(|key| Reply::Bytes([&[word::OWN_KEY], &key[..]].concat())).into_iter().collect()
    }

    /// Something was refused: Discord has to let this account in once more.
    fn refuse(&mut self, change: u16) -> Vec<Reply> {
        let version = self.session.as_ref().map_or(Self::NEWEST, |session| session.protocol_version().get());
        let no = Reply::Text(json!({ "op": word::REFUSED, "d": { "transition_id": change } }));
        std::iter::once(no).chain(self.begin(version)).collect()
    }

    /// New keys lie ready. They are used once everybody has them.
    fn prepare(&mut self, change: u16, version: u16) -> Vec<Reply> {
        let Some(session) = &mut self.session else { return Vec::new() };
        if session.prepare_transition(change, version).is_err() {
            return self.refuse(change);
        }
        if version == 0 {
            session.set_passthrough_mode(true, None);
        }
        match change {
            0 => {
                self.is_open = version == 0;
                Vec::new()
            }
            _ => vec![Reply::Text(json!({ "op": word::READY, "d": { "transition_id": change } }))],
        }
    }

    /// Hears a word of the inner lock that came as text.
    pub fn read(&mut self, op: u8, data: &Value) -> Vec<Reply> {
        let number = |name: &str| data[name].as_u64().unwrap_or(0) as u16;
        match op {
            word::PREPARED => self.prepare(number("transition_id"), number("protocol_version")),
            word::NOW => {
                if let Some(session) = &mut self.session {
                    let _ = session.execute_transition(number("transition_id"));
                    self.is_open = !session.can_encrypt() && session.group().is_none();
                    session.set_passthrough_mode(self.is_open, None);
                }
                Vec::new()
            }
            // The first of its kind: a new circle.
            word::EPOCH if number("epoch") == 1 => self.begin(number("protocol_version")),
            _ => Vec::new(),
        }
    }

    /// Hears a word of the inner lock that came as bytes, behind the number of the message.
    pub fn hear(&mut self, message: &[u8]) -> Vec<Reply> {
        let Some((op, data)) = message.get(2..).and_then(<[u8]>::split_first) else { return Vec::new() };
        let people: Vec<u64> = self.people.iter().copied().collect();
        let Some(session) = &mut self.session else { return Vec::new() };
        match *op {
            word::WITNESS => {
                let _ = session.set_external_sender(data);
                Vec::new()
            }
            word::PROPOSALS => {
                let Some((kind, proposals)) = data.split_first() else { return Vec::new() };
                let kind = if *kind == 0 { ProposalsOperationType::APPEND } else { ProposalsOperationType::REVOKE };
                match session.process_proposals(kind, proposals, Some(&people)) {
                    Ok(Some(answer)) => vec![Reply::Bytes([&[word::COMMIT], &answer.commit[..], &answer.welcome.unwrap_or_default()].concat())],
                    _ => Vec::new(),
                }
            }
            word::COMMITTED | word::WELCOME => {
                let Some((change, data)) = data.split_first_chunk() else { return Vec::new() };
                let change = u16::from_be_bytes(*change);
                let version = session.protocol_version().get();
                let is_taken = if *op == word::WELCOME { session.process_welcome(data, Some(&people)).map(|()| true).map_err(drop) } else { session.process_commit(data).map_err(drop) };
                match is_taken {
                    Ok(true) => self.prepare(change, version),
                    // Meant for those who are in already.
                    Ok(false) => Vec::new(),
                    Err(()) => self.refuse(change),
                }
            }
            _ => Vec::new(),
        }
    }

    /// Locks `sound` into `packet`. False while there is nobody who could open it.
    pub fn close(&mut self, sound: &[u8], packet: &mut Vec<u8>) -> bool {
        let sealed = match &mut self.session {
            _ if self.is_open || sound == SILENCE => sound.into(),
            Some(session) => match session.encrypt(MediaType::AUDIO, Codec::OPUS, sound) {
                Ok(sealed) => sealed,
                Err(_) => return false,
            },
            None => return false,
        };
        packet.extend_from_slice(&sealed);
        true
    }

    /// Opens what `who` said.
    pub fn open(&mut self, who: u64, sealed: &[u8]) -> Option<Vec<u8>> {
        const SEALED: [u8; 2] = [0xFA, 0xFA];
        match &mut self.session {
            _ if sealed == SILENCE => Some(sealed.to_vec()),
            Some(session) => session.decrypt(who, MediaType::AUDIO, sealed).ok(),
            None => (self.is_open && !sealed.ends_with(&SEALED)).then(|| sealed.to_vec()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(first: u8, more: &[u8]) -> Vec<u8> {
        [&[first, SOUND, 0x12, 0x34, 0, 0, 0, 9, 0, 0, 1, 7], more].concat()
    }

    #[test]
    fn the_outer_lock_opens_what_it_closed() {
        for way in Outer::WAYS {
            let lock = Outer::new(way, &[7; 32]).unwrap();
            let mut sent = packet(0x80, b"hello");
            lock.close(&mut sent, 41).unwrap();
            assert_eq!(sent.len(), HEAD + 5 + TAG + COUNT);
            assert!(!sent.windows(5).any(|part| part == b"hello"));
            let mut broken = sent.clone();
            assert_eq!(lock.open(&mut sent), Some(Opened { voice: 0x107, number: 0x1234, sound: b"hello" }), "{way}");
            broken[3] ^= 1;
            assert_eq!(lock.open(&mut broken), None, "somebody changed the head");
        }
        assert!(Outer::new("xsalsa20_poly1305", &[7; 32]).is_none());
        assert!(Outer::new(Outer::WAYS[0], &[7; 31]).is_none());
    }

    #[test]
    fn a_longer_head_and_a_filling_are_left_out() {
        let lock = Aes256Gcm::new_from_slice(&[7; 32]).unwrap();
        // One more voice, then a longer head of two words whose content is locked.
        let head = packet(0x80 | 0x20 | 0x10 | 1, &[0, 0, 0, 5, 0xBE, 0xDE, 0, 2]);
        let mut sound = b"12345678voice\0\0\x03".to_vec();
        let once = [0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0];
        let tag = lock.encrypt_in_place_detached((&once).into(), &head, &mut sound).unwrap();
        let mut whole = [&head[..], &sound, &tag, &once[..COUNT]].concat();
        assert_eq!(Outer::Aes(lock.into()).open(&mut whole).unwrap().sound, b"voice");
    }

    #[test]
    fn odd_packets_are_no_problem() {
        let lock = Outer::new(Outer::WAYS[0], &[7; 32]).unwrap();
        for long in 0..60 {
            for first in [0x80, 0x90, 0xBF, 0x00] {
                assert_eq!(lock.open(&mut packet(first, &vec![0xFF; long])), None);
                assert_eq!(lock.open(&mut packet(first, &[])[..long.min(HEAD)]), None);
            }
        }
        let mut circle = Circle::new(1, 2);
        for message in [&[][..], &[0, 1], &[0, 1, 27], &[0, 1, 29, 0], &[0, 1, 30, 0, 1, 9, 9], &[0, 1, 99, 1]] {
            circle.hear(message);
        }
        circle.begin(1);
        for message in [&[][..], &[0, 1], &[0, 1, 25, 3], &[0, 1, 27], &[0, 1, 27, 0, 9], &[0, 1, 29, 0], &[0, 1, 99, 1]] {
            assert_eq!(circle.hear(message), []);
        }
        assert!(!circle.is_closed());
        assert!(!circle.close(b"sound", &mut Vec::new()), "nothing leaves before the lock is closed");
    }

    #[test]
    fn a_call_without_an_inner_lock_says_so() {
        let mut circle = Circle::new(1, 2);
        assert_eq!(circle.begin(0), []);
        assert!(!circle.is_closed() && circle.digits().is_none());
        assert_eq!(circle.open(3, b"sound").as_deref(), Some(&b"sound"[..]));
        assert_eq!(circle.open(3, b"sound\xFA\xFA"), None, "that one was locked");
    }
}
