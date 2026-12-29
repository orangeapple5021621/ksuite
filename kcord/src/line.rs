//! The open line to Discord, on which it tells everything that happens.

use crate::key::Key;
use crate::model::{Id, News, Presence};
use crate::net::{pause, Heard, Line};
use crate::post::{Post, Told};
use crate::wire::{self, Session};
use miniz_oxide::inflate::stream::{inflate, InflateState};
use miniz_oxide::{DataFormat, MZFlush, MZStatus};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What this program understands: notes on demand, lists with a version, and people named only once.
const ABLE: u32 = 1 | 1 << 2 | 1 << 3 | 1 << 4;
/// Said by Discord when it ends the line.
const KEY_REFUSED: u16 = 4004;
const SESSION_LOST: [u16; 3] = [1000, 4007, 4009];

#[derive(Deserialize)]
struct Packet<'a> {
    op: u8,
    #[serde(borrow, default)]
    t: Option<&'a str>,
    #[serde(default)]
    s: Option<u64>,
    #[serde(borrow, default)]
    d: Option<&'a RawValue>,
}

fn presence() -> serde_json::Value {
    let status = match crate::native::presence() {
        Presence::Online => "online",
        Presence::Idle => "idle",
        Presence::Busy => "dnd",
        Presence::Offline => "invisible",
    };
    let words = crate::native::words();
    let doing: Vec<_> = (!words.is_empty()).then(|| serde_json::json!({ "name": "Custom Status", "type": 4, "state": words })).into_iter().collect();
    serde_json::json!({ "status": status, "since": 0, "activities": doing, "afk": false })
}

/// Unpacks messages that were packed as one long stream.
struct Unpack {
    state: Box<InflateState>,
    out: Vec<u8>,
}

impl Unpack {
    const KEPT: usize = 1 << 18;

    fn new() -> Self {
        Self { state: InflateState::new_boxed(DataFormat::Zlib), out: Vec::new() }
    }

    fn open(&mut self, mut packed: &[u8]) -> Option<&str> {
        self.out.clear();
        self.out.shrink_to(Self::KEPT);
        let mut part = [0; 16 << 10];
        loop {
            let step = inflate(&mut self.state, packed, &mut part, MZFlush::Sync);
            packed = &packed[step.bytes_consumed..];
            self.out.extend_from_slice(&part[..step.bytes_written]);
            let is_done = packed.is_empty() && step.bytes_written < part.len();
            match step.status {
                Ok(MZStatus::Ok) | Err(miniz_oxide::MZError::Buf) if is_done => return std::str::from_utf8(&self.out).ok(),
                Ok(MZStatus::Ok) if step.bytes_consumed + step.bytes_written > 0 => {}
                _ => return None,
            }
        }
    }
}

pub struct Live {
    key: Key,
    post: Post,
    line: Mutex<Option<Arc<Line>>>,
    is_over: AtomicBool,
    heard: AtomicU64,
    /// The server whose small news, like who is typing, are wanted.
    server: AtomicU64,
    /// The channel whose people are listed, and which part of the list is seen.
    people: Mutex<(Id, usize)>,
}

impl Live {
    pub fn start(key: Key, post: Post) -> Arc<Self> {
        let live = Arc::new(Self { key, post, line: Mutex::new(None), is_over: AtomicBool::new(false), heard: AtomicU64::new(0), server: AtomicU64::new(0), people: Mutex::default() });
        let own = live.clone();
        std::thread::spawn(move || own.stay());
        live
    }

    pub fn end(&self) {
        self.is_over.store(true, Relaxed);
        if let Some(line) = self.line.lock().unwrap().take() {
            line.end(true);
        }
    }

    /// Asks for the small news of a server, and for the people who can see `channel` if there is one.
    pub fn follow(&self, server: Id, channel: Id, part: usize) {
        let is_other = std::mem::replace(&mut *self.people.lock().unwrap(), (channel, part)) != (channel, part);
        if server != Id::NONE && (self.server.swap(server.0, Relaxed) != server.0 || is_other) {
            self.subscribe();
        }
    }

    /// Goes into a call, changes how this account is in it, or leaves it.
    pub fn call(&self, server: Id, channel: Id, is_muted: bool, is_deaf: bool) {
        let or_none = |id: Id| (id != Id::NONE).then(|| id.to_string());
        self.say(&serde_json::json!({ "op": 4, "d": { "guild_id": or_none(server), "channel_id": or_none(channel), "self_mute": is_muted, "self_deaf": is_deaf, "self_video": false } }));
    }

    /// Asks who some people of a server are.
    pub fn names(&self, server: Id, who: &[Id]) {
        let who: Vec<String> = who.iter().take(100).map(Id::to_string).collect();
        self.say(&serde_json::json!({ "op": 8, "d": { "guild_id": [server.to_string()], "user_ids": who, "presences": false } }));
    }

    fn say(&self, words: &serde_json::Value) {
        let line = self.line.lock().unwrap().clone();
        line.iter().for_each(|line| _ = line.say(&words.to_string()));
    }

    fn subscribe(&self) {
        let (server, line) = (self.server.load(Relaxed), self.line.lock().unwrap().clone());
        if let (Some(line), true) = (line, server != 0) {
            let (channel, part) = *self.people.lock().unwrap();
            let mut channels = serde_json::Map::new();
            if channel != Id::NONE {
                channels.insert(channel.to_string(), serde_json::json!(crate::crowd::ranges(part)));
            }
            let wanted = serde_json::json!({ server.to_string(): { "typing": true, "threads": true, "activities": channel != Id::NONE, "members": [], "channels": channels } });
            let _ = line.say(&serde_json::json!({ "op": 37, "d": { "subscriptions": wanted } }).to_string());
        }
    }

    fn stay(self: Arc<Self>) {
        let (mut session, mut tries, mut me, start) = (None, 0, Id::NONE, Instant::now());
        while !self.is_over.load(Relaxed) {
            let end = self.talk(&mut session, &mut tries, &mut me);
            self.line.lock().unwrap().take();
            if self.is_over.load(Relaxed) {
                return;
            }
            if end == Some(KEY_REFUSED) {
                let still = self.is_key_good();
                let was_in = me != Id::NONE;
                crate::native::note(&format!("signed out: line ended with {KEY_REFUSED} after {} s, was in: {was_in}, key still good: {still:?}", start.elapsed().as_secs()), None);
                return self.post.tell(Told::Out { is_key_good: still == Some(true) });
            }
            if end.is_some_and(|code| SESSION_LOST.contains(&code)) {
                session = None;
            }
            if tries > 0 {
                self.post.tell(Told::Online(false));
            }
            std::thread::sleep(pause(tries));
            tries += 1;
        }
    }

    /// Asks without the line whether Discord still knows the key.
    fn is_key_good(&self) -> Option<bool> {
        let headers = format!("Authorization: {}", self.key.show());
        let answer = crate::net::ask("GET", &crate::home::ask("/users/@me"), &headers, Vec::new(), 100_000, &|_| ()).ok()?;
        match answer.status {
            200..=299 => Some(true),
            401 => Some(false),
            _ => None,
        }
    }

    /// One call, until it ends. Returns why it did, if Discord said so.
    fn talk(self: &Arc<Self>, session: &mut Option<Session>, tries: &mut u32, me: &mut Id) -> Option<u16> {
        let home = crate::home::line();
        let address = session.as_ref().map(|session| session.address.as_str()).filter(|address| !address.is_empty()).unwrap_or(&home);
        let line = Line::open(&format!("{}/?v=9&encoding=json&compress=zlib-stream", address.trim_end_matches('/')), "").ok()?;
        *self.line.lock().unwrap() = Some(line.clone());
        let (mut packed, mut unpack) = (Vec::new(), Unpack::new());
        loop {
            match line.hear(&mut packed) {
                Ok(Heard::Message | Heard::Bytes) => {}
                Ok(Heard::End(code)) => return Some(code),
                Err(_) => return None,
            }
            let text = unpack.open(&packed)?;
            let Ok(packet) = serde_json::from_str::<Packet>(text) else { continue };
            if let Some(count) = packet.s {
                self.heard.store(count, Relaxed);
            }
            match packet.op {
                0 => {
                    let (name, data) = (packet.t.unwrap_or_default(), packet.d.map_or("null", RawValue::get));
                    self.dispatch(name, data, session, me);
                    if matches!(name, "READY" | "RESUMED") {
                        *tries = 0;
                        self.post.tell(Told::Online(true));
                        self.subscribe();
                    }
                }
                1 => self.beat(&line).ok()?,
                7 => {
                    line.end(false);
                    return None;
                }
                9 => {
                    if packet.d.is_none_or(|d| d.get() != "true") {
                        *session = None;
                    }
                    std::thread::sleep(pause(1));
                    self.greet(&line, session.as_ref()).ok()?;
                }
                10 => {
                    #[derive(Deserialize)]
                    struct Hello {
                        heartbeat_interval: u64,
                    }
                    let every = packet.d.and_then(|d| serde_json::from_str::<Hello>(d.get()).ok()).map_or(41_250, |hello| hello.heartbeat_interval);
                    self.keep_beating(&line, every);
                    self.greet(&line, session.as_ref()).ok()?;
                }
                _ => {}
            }
        }
    }

    fn greet(&self, line: &Line, session: Option<&Session>) -> windows::core::Result<()> {
        let key = self.key.show();
        let hello = match session {
            Some(session) => serde_json::json!({ "op": 6, "d": { "token": key, "session_id": session.id, "seq": self.heard.load(Relaxed) } }),
            None => {
                self.heard.store(0, Relaxed);
                let about = serde_json::json!({ "os": "Windows", "browser": "Kcord", "device": "" });
                serde_json::json!({ "op": 2, "d": { "token": key, "capabilities": ABLE, "properties": about, "compress": false, "presence": presence(), "client_state": { "guild_versions": {} } } })
            }
        };
        line.say(&hello.to_string())
    }

    /// Tells Discord how others may see this account.
    pub fn appear(&self) {
        self.say(&serde_json::json!({ "op": 3, "d": presence() }));
    }

    fn beat(&self, line: &Line) -> windows::core::Result<()> {
        let heard = self.heard.load(Relaxed);
        line.say(&if heard == 0 { r#"{"op":1,"d":null}"#.into() } else { format!(r#"{{"op":1,"d":{heard}}}"#) })
    }

    fn keep_beating(self: &Arc<Self>, line: &Arc<Line>, every: u64) {
        let (live, line) = (self.clone(), Arc::downgrade(line));
        let beat = move || {
            // Not everybody's first beat should come at the same time.
            std::thread::sleep(Duration::from_millis(every * (crate::model::now() % 100) / 100));
            while line.upgrade().is_some_and(|line| live.beat(&line).is_ok()) {
                std::thread::sleep(Duration::from_millis(every));
            }
        };
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(beat);
    }

    fn dispatch(&self, name: &str, data: &str, session: &mut Option<Session>, me: &mut Id) {
        if name == "READY" {
            match wire::ready(data) {
                Ok((world, new)) => {
                    (*me, *session) = (world.me, Some(new));
                    self.post.tell(Told::News(News::World(Box::new(world))));
                }
                Err(problem) => {
                    crate::native::note(&format!("hello: {:?} at {}", problem.classify(), problem.column()), data.get(problem.column().saturating_sub(1)..));
                    self.post.tell(Told::Problem("Discord says hello in a way this program doesn't know.".into()));
                }
            }
            return;
        }
        let own = session.as_ref().map(|session| session.id.as_str()).unwrap_or_default();
        match name {
            "VOICE_SERVER_UPDATE" => wire::entrance(data).into_iter().for_each(|entrance| self.post.tell(Told::Entrance(entrance, own.into()))),
            "VOICE_STATE_UPDATE" => wire::own_place(data, own).into_iter().for_each(|channel| self.post.tell(Told::Moved(channel))),
            _ => {}
        }
        for news in wire::news(name, data, *me).into_iter().flatten() {
            self.post.tell(Told::News(news));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniz_oxide::deflate::core::{compress_to_output, create_comp_flags_from_zip_params, CompressorOxide, TDEFLFlush};

    #[test]
    fn a_stream_is_unpacked_message_by_message() {
        let mut packer = CompressorOxide::new(create_comp_flags_from_zip_params(6, 15, 0));
        let mut unpack = Unpack::new();
        for text in [r#"{"op":10}"#.to_string(), "long ".repeat(60_000), (0..40_000u32).map(|i| char::from(33 + (i * i % 90) as u8)).collect()] {
            let mut packed = Vec::new();
            compress_to_output(&mut packer, text.as_bytes(), TDEFLFlush::Sync, |part| {
                packed.extend_from_slice(part);
                true
            });
            assert!(unpack.open(&packed) == Some(&text), "{} bytes", text.len());
        }
        assert_eq!(unpack.open(&[1, 2, 3, 4, 5, 6, 7]), None);
    }
}
