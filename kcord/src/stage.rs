//! A made-up call server for the tests. It lets people in as Discord's does, and passes on what they say.

use crate::door::base64;
use crate::lock::{Outer, SILENCE};
use openmls::group::*;
use openmls::prelude::{tls_codec::{DeserializeBytes, Serialize, VLBytes}, *};
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::{Arc, Mutex, MutexGuard};
use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA1_ALG_HANDLE};

const KEY: [u8; 32] = [9; 32];
const KINDS: Ciphersuite = Ciphersuite::MLS_128_DHKEMP256_AES128GCM_SHA256_P256;

struct Guest {
    who: u64,
    voice: u32,
    line: TcpStream,
    address: Option<SocketAddr>,
    key: Vec<u8>,
    is_in: bool,
}

struct Inside {
    signer: SignatureKeyPair,
    witness: ExternalSender,
    socket: UdpSocket,
    port: u16,
    guests: Vec<Guest>,
    /// The order in which people have their places in the shared key.
    seats: Vec<Option<u64>>,
    epoch: u64,
    /// The change that is being made, whom it is about, and who said that they are ready for it.
    change: (u16, Option<u64>, Vec<u64>),
    count: u16,
    packets: usize,
    readable: usize,
    resumed: usize,
}

pub struct Stage(Arc<Mutex<Inside>>);

impl Stage {
    pub const CHANNEL: u64 = 77;

    pub fn open() -> Self {
        let signer = SignatureKeyPair::new(KINDS.signature_algorithm()).unwrap();
        let witness = ExternalSender::new(signer.public().into(), BasicCredential::new(vec![0, 1, 1, 0]).into());
        let (lines, socket) = (TcpListener::bind("127.0.0.1:0").unwrap(), UdpSocket::bind("127.0.0.1:0").unwrap());
        let port = lines.local_addr().unwrap().port();
        let inside = Inside { signer, witness, socket: socket.try_clone().unwrap(), port, guests: Vec::new(), seats: Vec::new(), epoch: 0, change: Default::default(), count: 0, packets: 0, readable: 0, resumed: 0 };
        let stage = Arc::new(Mutex::new(inside));
        let own = stage.clone();
        std::thread::spawn(move || lines.incoming().flatten().for_each(|line| {
            let stage = own.clone();
            std::thread::spawn(move || welcome(&stage, line));
        }));
        let own = stage.clone();
        std::thread::spawn(move || pass_on(&own, &socket));
        Self(stage)
    }

    fn inside(&self) -> MutexGuard<'_, Inside> {
        self.0.lock().unwrap()
    }

    pub fn address(&self) -> String {
        format!("ws://127.0.0.1:{}/?v=8", self.inside().port)
    }

    pub fn packets(&self) -> usize {
        self.inside().packets
    }

    pub fn readable(&self) -> usize {
        self.inside().readable
    }

    pub fn resumed(&self) -> usize {
        self.inside().resumed
    }

    pub fn cut(&self) {
        self.inside().guests.iter().for_each(|guest| _ = guest.line.shutdown(std::net::Shutdown::Both));
    }

    pub fn send_away(&self, code: u16) {
        self.inside().guests.iter_mut().for_each(|guest| write(&mut guest.line, 8, &code.to_be_bytes()));
    }
}

fn write(line: &mut TcpStream, kind: u8, data: &[u8]) {
    let mut frame = vec![0x80 | kind];
    match data.len() {
        long @ ..126 => frame.push(long as u8),
        long => frame.extend([&[126][..], &(long as u16).to_be_bytes()].concat()),
    }
    frame.extend(data);
    let _ = line.write_all(&frame);
}

fn read(line: &mut TcpStream) -> Option<(u8, Vec<u8>)> {
    let mut take = |count: usize| {
        let mut bytes = vec![0; count];
        line.read_exact(&mut bytes).ok().map(|()| bytes)
    };
    let head = take(2)?;
    let long = match head[1] & 0x7F {
        126 => u16::from_be_bytes(take(2)?.try_into().unwrap()) as usize,
        long => long as usize,
    };
    let (mask, mut data) = (take(4)?, take(long)?);
    data.iter_mut().enumerate().for_each(|(i, byte)| *byte ^= mask[i % 4]);
    Some((head[0] & 0x0F, data))
}

fn shake(line: &mut TcpStream) -> Option<()> {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        line.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).ok()?;
    let key = head.lines().find_map(|line| line.split_once(": ").filter(|(name, _)| name.eq_ignore_ascii_case("sec-websocket-key")))?.1;
    let mut sum = [0; 20];
    unsafe { BCryptHash(BCRYPT_SHA1_ALG_HANDLE, None, format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(), &mut sum).ok().ok()? };
    write!(line, "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n", base64(&sum, false)).ok()
}

fn number(data: &Value) -> u64 {
    data.as_str().unwrap().parse().unwrap()
}

/// Stays with one guest until they go.
fn welcome(stage: &Mutex<Inside>, mut line: TcpStream) {
    if shake(&mut line).is_none() {
        return;
    }
    write(&mut line, 1, json!({ "op": 8, "d": { "heartbeat_interval": 300.0 } }).to_string().as_bytes());
    let (mut me, mut is_cut) = (0, true);
    while let Some((kind, data)) = read(&mut line) {
        let mut stage = stage.lock().unwrap();
        match kind {
            1 => {
                let message: Value = serde_json::from_slice(&data).unwrap();
                stage.read(&mut me, message["op"].as_u64().unwrap(), &message["d"], &line);
            }
            2 => stage.hear(me, data[0], &data[1..]),
            8 => {
                is_cut = false;
                break;
            }
            _ => {}
        }
    }
    if !is_cut {
        stage.lock().unwrap().go(me);
    }
}

/// Passes packets on, and looks whether their content can be read on the way.
fn pass_on(stage: &Mutex<Inside>, socket: &UdpSocket) {
    let mut packet = [0; 4096];
    let lock = Outer::new(Outer::WAYS[0], &KEY).unwrap();
    while let Ok((long, from)) = socket.recv_from(&mut packet) {
        let mut stage = stage.lock().unwrap();
        if packet[..2] == [0, 1] {
            let voice = u32::from_be_bytes(packet[4..8].try_into().unwrap());
            stage.guests.iter_mut().filter(|guest| guest.voice == voice).for_each(|guest| guest.address = Some(from));
            let mut answer = [0; 74];
            answer[..8].copy_from_slice(&[0, 2, 0, 70, packet[4], packet[5], packet[6], packet[7]]);
            answer[8..17].copy_from_slice(b"127.0.0.1");
            answer[72..].copy_from_slice(&from.port().to_be_bytes());
            let _ = socket.send_to(&answer, from);
            continue;
        }
        if let Some(opened) = lock.open(&mut packet[..long].to_vec()) {
            stage.packets += 1;
            stage.readable += (opened.sound != SILENCE && !opened.sound.ends_with(&[0xFA, 0xFA])) as usize;
            stage.guests.iter().filter_map(|guest| guest.address).filter(|address| *address != from).for_each(|address| _ = socket.send_to(&packet[..long], address));
        }
    }
}

impl Inside {
    fn say(&mut self, to: impl Fn(&Guest) -> bool, op: u8, data: Value) {
        self.count += 1;
        let text = json!({ "op": op, "d": data, "seq": self.count }).to_string();
        self.guests.iter_mut().filter(|guest| to(guest)).for_each(|guest| write(&mut guest.line, 1, text.as_bytes()));
    }

    fn say_bytes(&mut self, to: impl Fn(&Guest) -> bool, op: u8, data: &[u8]) {
        self.count += 1;
        let bytes = [&self.count.to_be_bytes()[..], &[op], data].concat();
        self.guests.iter_mut().filter(|guest| to(guest)).for_each(|guest| write(&mut guest.line, 2, &bytes));
    }

    fn read(&mut self, me: &mut u64, op: u64, data: &Value, line: &TcpStream) {
        let own = *me;
        match op {
            0 => {
                *me = number(&data["user_id"]);
                assert_eq!((data["max_dave_protocol_version"].as_u64(), &data["server_id"]), (Some(1), &json!("7")));
                let (who, voice) = (*me, 1000 + *me as u32);
                self.guests.push(Guest { who, voice, line: line.try_clone().unwrap(), address: None, key: Vec::new(), is_in: false });
                let port = self.socket.local_addr().unwrap().port();
                self.say(|guest| guest.who == who, 2, json!({ "ssrc": voice, "ip": "127.0.0.1", "port": port, "modes": ["aead_xchacha20_poly1305_rtpsize", "aead_aes256_gcm_rtpsize"] }));
                let all: Vec<String> = self.guests.iter().map(|guest| guest.who.to_string()).collect();
                self.say(|_| true, 11, json!({ "user_ids": all }));
            }
            1 => {
                assert_eq!((data["protocol"].as_str(), data["data"]["address"].as_str(), data["data"]["mode"].as_str()), (Some("udp"), Some("127.0.0.1"), Some("aead_aes256_gcm_rtpsize")));
                self.say(|guest| guest.who == own, 4, json!({ "mode": "aead_aes256_gcm_rtpsize", "secret_key": KEY, "dave_protocol_version": 1 }));
                let witness = self.witness.tls_serialize_detached().unwrap();
                self.say_bytes(|guest| guest.who == own, 25, &witness);
            }
            3 => self.say(|guest| guest.who == own, 6, json!({ "t": data["t"] })),
            5 => self.say(|guest| guest.who != own, 5, json!({ "user_id": own.to_string(), "ssrc": data["ssrc"], "speaking": data["speaking"] })),
            7 => {
                self.resumed += 1;
                *me = number(&data["session_id"]);
                let guest = self.guests.iter_mut().find(|guest| guest.who == *me).unwrap();
                guest.line = line.try_clone().unwrap();
                assert!(data["seq_ack"].as_i64().unwrap() > 0);
                let who = *me;
                self.say(|guest| guest.who == who, 9, Value::Null);
            }
            23 if data["transition_id"] == self.change.0 => {
                self.change.2.push(own);
                if self.guests.iter().filter(|guest| guest.is_in).all(|guest| self.change.2.contains(&guest.who)) {
                    let change = self.change.0;
                    self.say(|guest| guest.is_in, 22, json!({ "transition_id": change }));
                }
            }
            31 => panic!("{own} refused a change of the key"),
            _ => {}
        }
    }

    fn hear(&mut self, me: u64, op: u8, data: &[u8]) {
        match op {
            26 => {
                self.guests.iter_mut().filter(|guest| guest.who == me).for_each(|guest| guest.key = data.into());
                // Alone, somebody waits for the next to come.
                if self.seats.is_empty() {
                    self.guests.iter_mut().filter(|guest| guest.who == me).for_each(|guest| guest.is_in = true);
                    self.seats = vec![Some(me)];
                    return;
                }
                let provider = OpenMlsRustCrypto::default();
                let key = KeyPackageIn::tls_deserialize_exact_bytes(data).unwrap().validate(provider.crypto(), ProtocolVersion::Mls10).unwrap();
                let add = ExternalProposal::new_add::<OpenMlsRustCrypto>(key, self.group(), self.epoch.into(), &self.signer, SenderExtensionIndex::new(0)).unwrap();
                self.propose(add, Some(me));
            }
            28 if self.change.0 != 0 || self.epoch == 0 => {
                // The first one who makes the change wins.
                let Some(new) = self.change.1.take() else { return };
                let (commit, welcome) = split(data);
                self.epoch += 1;
                let change = self.change.0.to_be_bytes();
                self.say_bytes(|guest| guest.is_in, 29, &[&change, commit].concat());
                if !welcome.is_empty() {
                    self.say_bytes(|guest| guest.who == new, 30, &[&change, welcome].concat());
                    self.guests.iter_mut().filter(|guest| guest.who == new).for_each(|guest| guest.is_in = true);
                    self.seats.push(Some(new));
                }
            }
            _ => {}
        }
    }

    fn group(&self) -> GroupId {
        GroupId::from_slice(&Stage::CHANNEL.to_be_bytes())
    }

    fn propose(&mut self, change: MlsMessageOut, about: Option<u64>) {
        // The first key two people share holds at once; every later one after all have it.
        self.change = (if self.epoch == 0 { 0 } else { 100 + self.epoch as u16 }, about, Vec::new());
        let words = VLBytes::new(change.tls_serialize_detached().unwrap()).tls_serialize_detached().unwrap();
        self.say_bytes(|guest| guest.is_in, 27, &[&[0], &words[..]].concat());
    }

    fn go(&mut self, who: u64) {
        self.guests.retain(|guest| guest.who != who);
        self.say(|_| true, 13, json!({ "user_id": who.to_string() }));
        if let Some(seat) = self.seats.iter().position(|seat| *seat == Some(who)).filter(|_| self.guests.len() > 1) {
            self.seats[seat] = None;
            let remove = ExternalProposal::new_remove::<OpenMlsRustCrypto>(LeafNodeIndex::new(seat as u32), self.group(), self.epoch.into(), &self.signer, SenderExtensionIndex::new(0)).unwrap();
            self.propose(remove, Some(who));
        }
    }
}

/// The change itself, and what lets the new one in, come in one piece.
fn split(data: &[u8]) -> (&[u8], &[u8]) {
    let (_, rest) = MlsMessageIn::tls_deserialize_bytes(data).unwrap();
    data.split_at(data.len() - rest.len())
}
