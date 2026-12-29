//! A call: Discord's line for it, the packets that carry sound, the microphone and the speakers.

use crate::lock::{Circle, Outer, Reply, HEAD, SILENCE};
use crate::model::{now, Id};
use crate::net::{pause, Heard, Line};
use crate::post::{Post, Told};
use crate::voice::{soften, Gate, Pack, Voice, PART};
use kit::sound::{self, Frame, Listener, Speaker};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// Where a call is, and what opens the door to it.
#[derive(Clone, Default, Debug)]
pub struct Place {
    /// Tells this call from those before it.
    pub number: u32,
    /// The server, or the conversation if there is none.
    pub server: Id,
    pub channel: Id,
    pub me: Id,
    pub session: String,
    pub token: String,
    pub address: String,
    /// How much sound may be sent there, in bits per second.
    pub bits: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub enum News {
    Calling,
    There,
    /// It ended without anybody here wanting that.
    Over(String),
    Speaks(Id, bool),
    /// Nobody but the people in the call can hear it. The digits are the same for all of them.
    Closed(Option<String>),
    /// How long a word to Discord and back takes, in milliseconds.
    Far(u32),
}

/// How this account speaks and hears. It outlives a call.
#[derive(Default)]
pub struct Taste {
    pub is_muted: AtomicBool,
    pub is_deaf: AtomicBool,
    /// Always sends, without waiting for a voice. For music.
    pub is_open: AtomicBool,
    /// How much louder the microphone is made, in hundredths.
    pub gain: AtomicU32,
    /// How loud the others are altogether, in hundredths.
    pub volume: AtomicU32,
    /// Which devices are used; empty follows Windows.
    pub devices: Mutex<(String, String)>,
    pub volumes: Mutex<HashMap<Id, f32>>,
}

impl Taste {
    fn is_silent(&self) -> bool {
        self.is_muted.load(Relaxed) || self.is_deaf.load(Relaxed)
    }

    fn volume_of(&self, who: Id) -> f32 {
        self.volumes.lock().unwrap().get(&who).copied().unwrap_or(1.0) * self.volume.load(Relaxed) as f32 / 100.0
    }
}

/// The way packets take.
struct Way {
    socket: UdpSocket,
    lock: Outer,
    /// The number of the own voice.
    voice: u32,
    count: AtomicU32,
}

impl Way {
    fn send(&self, number: u16, time: u32, circle: &Mutex<Circle>, sound: &[u8]) {
        let mut packet = Vec::with_capacity(HEAD + sound.len() + 80);
        packet.extend([0x80, 0x78]);
        packet.extend(number.to_be_bytes());
        packet.extend(time.to_be_bytes());
        packet.extend(self.voice.to_be_bytes());
        if circle.lock().unwrap().close(sound, &mut packet) && self.lock.close(&mut packet, self.count.fetch_add(1, Relaxed)).is_some() {
            let _ = self.socket.send(&packet);
        }
    }
}

struct Inside {
    place: Place,
    post: Post,
    taste: Arc<Taste>,
    is_over: AtomicBool,
    line: Mutex<Option<Arc<Line>>>,
    way: Mutex<Option<Arc<Way>>>,
    circle: Mutex<Circle>,
    /// Whose voice has which number.
    owners: Mutex<HashMap<u32, Id>>,
    voices: Mutex<HashMap<Id, Voice>>,
    /// Wakes the microphone and the speakers when there is something for them again.
    wake: (Mutex<()>, Condvar),
    /// Whether this account is being heard right now.
    speaks: AtomicBool,
    /// The newest message that was heard, which Discord wants to know.
    heard: AtomicI64,
    beaten: AtomicU64,
}

pub struct Call(Arc<Inside>);

/// Why Discord ends a call for good. Anything else is worth another try.
fn last_words(code: u16) -> Option<&'static str> {
    Some(match code {
        4004 | 4006 | 4009 => "Discord ended this call. Join it again.",
        4011 | 4014 => "You are not in this call any more.",
        4017 => "Discord only takes encrypted calls, and this one wasn't.",
        4021 | 4022 => "The call has ended.",
        4012 | 4016 | 4020 => "Discord speaks about calls in a way this program doesn't know.",
        _ => return None,
    })
}

/// Tries before a call is given up.
const TRIES: u32 = 6;

impl Call {
    pub fn start(place: Place, taste: Arc<Taste>, post: Post) -> Self {
        Self::with(place, taste, post, &[Inside::stay, Inside::speak, Inside::play])
    }

    fn with(place: Place, taste: Arc<Taste>, post: Post, works: &[fn(Arc<Inside>)]) -> Self {
        let inside = Arc::new(Inside {
            circle: Mutex::new(Circle::new(place.me.0, place.channel.0)),
            place,
            post,
            taste,
            is_over: AtomicBool::new(false),
            line: Mutex::new(None),
            way: Mutex::new(None),
            owners: Default::default(),
            voices: Default::default(),
            wake: Default::default(),
            speaks: AtomicBool::new(false),
            heard: AtomicI64::new(-1),
            beaten: AtomicU64::new(0),
        });
        for work in works.iter().copied() {
            let inside = inside.clone();
            let _ = std::thread::Builder::new().stack_size(1 << 20).spawn(move || work(inside));
        }
        Self(inside)
    }

    /// The microphone or the speakers are wanted differently from now on.
    pub fn changed(&self) {
        if self.0.taste.is_deaf.load(Relaxed) {
            self.0.voices.lock().unwrap().clear();
        }
        for (who, voice) in self.0.voices.lock().unwrap().iter_mut() {
            voice.volume = self.0.taste.volume_of(*who);
        }
        self.0.wake.1.notify_all();
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.0.end();
    }
}

#[derive(Deserialize)]
struct Packet {
    op: u8,
    #[serde(default)]
    d: Value,
    #[serde(default)]
    seq: Option<i64>,
}

/// What the line has said so far.
#[derive(Default)]
struct Begun {
    voice: u32,
    way: String,
    socket: Option<UdpSocket>,
}

fn number(data: &Value) -> u64 {
    data.as_u64().or_else(|| data.as_str()?.parse().ok()).unwrap_or(0)
}

impl Inside {
    fn end(&self) {
        self.is_over.store(true, Relaxed);
        self.wake.1.notify_all();
        if let Some(line) = self.line.lock().unwrap().take() {
            line.end(true);
        }
        self.way.lock().unwrap().take();
    }

    fn tell(&self, news: News) {
        if !self.is_over.load(Relaxed) {
            self.post.tell(Told::Call(self.place.number, news));
        }
    }

    fn stay(self: Arc<Self>) {
        let (mut tries, mut was_there) = (0, false);
        self.tell(News::Calling);
        while !self.is_over.load(Relaxed) {
            let end = self.talk(&mut was_there, &mut tries);
            self.line.lock().unwrap().take();
            let why = end.and_then(last_words).or((tries >= TRIES).then_some("Discord can't be reached for this call."));
            if let Some(why) = why {
                self.tell(News::Over(why.into()));
                return self.end();
            }
            if !self.is_over.load(Relaxed) {
                self.tell(News::Calling);
                std::thread::sleep(pause(tries) / 2);
            }
            tries += 1;
        }
    }

    /// One line, until it is cut. Returns why, if Discord said so.
    fn talk(self: &Arc<Self>, was_there: &mut bool, tries: &mut u32) -> Option<u16> {
        let line = Line::open(&self.place.address, "").ok()?;
        *self.line.lock().unwrap() = Some(line.clone());
        if self.is_over.load(Relaxed) {
            line.end(true);
            return None;
        }
        let Place { server, me, session, token, .. } = &self.place;
        let hello = match was_there {
            true => json!({ "op": 7, "d": { "server_id": server.to_string(), "session_id": session, "token": token, "seq_ack": self.heard.load(Relaxed) } }),
            false => json!({ "op": 0, "d": { "server_id": server.to_string(), "user_id": me.to_string(), "session_id": session, "token": token, "video": false, "max_dave_protocol_version": Circle::NEWEST } }),
        };
        line.say(&hello.to_string()).ok()?;
        let (mut message, mut begun) = (Vec::new(), Begun::default());
        loop {
            match line.hear(&mut message) {
                Ok(Heard::Message) => {}
                Ok(Heard::Bytes) => {
                    if let Some(number) = message.first_chunk() {
                        self.heard.store(u16::from_be_bytes(*number) as i64, Relaxed);
                    }
                    let replies = self.circle.lock().unwrap().hear(&message);
                    self.answer(&line, replies)?;
                    continue;
                }
                Ok(Heard::End(code)) => return Some(code),
                Err(_) => return None,
            }
            let Ok(packet) = serde_json::from_slice::<Packet>(&message) else { continue };
            if let Some(number) = packet.seq {
                self.heard.store(number, Relaxed);
            }
            let data = &packet.d;
            match packet.op {
                2 => {
                    begun = self.find_way(data)?;
                    let own = begun.socket.as_ref()?;
                    let (address, port) = discover(own, begun.voice)?;
                    let select = json!({ "op": 1, "d": { "protocol": "udp", "data": { "address": address, "port": port, "mode": begun.way } } });
                    line.say(&select.to_string()).ok()?;
                }
                4 => {
                    let key: Vec<u8> = data["secret_key"].as_array()?.iter().map(|byte| number(byte) as u8).collect();
                    let lock = Outer::new(data["mode"].as_str()?, &key)?;
                    // Counting starts anywhere, so that no two calls look alike.
                    let way = Arc::new(Way { socket: begun.socket.take()?, lock, voice: begun.voice, count: AtomicU32::new(now() as u32) });
                    *self.way.lock().unwrap() = Some(way.clone());
                    let inside = self.clone();
                    let _ = std::thread::Builder::new().stack_size(1 << 20).spawn(move || inside.listen(way));
                    let replies = self.circle.lock().unwrap().begin(number(&data["dave_protocol_version"]) as u16);
                    self.answer(&line, replies)?;
                    (*was_there, *tries) = (true, 0);
                    self.tell(News::There);
                    self.wake.1.notify_all();
                }
                // Somebody begins to speak, or was here before this account came.
                5 | 12 => {
                    let (who, voice) = (Id(number(&data["user_id"])), number(&data[if packet.op == 5 { "ssrc" } else { "audio_ssrc" }]) as u32);
                    self.owners.lock().unwrap().insert(voice, who);
                    self.circle.lock().unwrap().come(who.0);
                }
                6 => {
                    let took = now().saturating_sub(self.beaten.load(Relaxed));
                    self.tell(News::Far(took as u32));
                }
                8 => self.keep_beating(&line, data["heartbeat_interval"].as_f64().unwrap_or(13_750.0) as u64),
                9 => {
                    *tries = 0;
                    self.tell(News::There);
                }
                11 => {
                    let mut circle = self.circle.lock().unwrap();
                    data["user_ids"].as_array()?.iter().for_each(|who| circle.come(number(who)));
                    drop(circle);
                    // Who comes in the middle of a sentence has to know whose voice it is.
                    if self.speaks.load(Relaxed) {
                        self.say_speaking();
                    }
                }
                13 => {
                    let who = Id(number(&data["user_id"]));
                    self.circle.lock().unwrap().go(who.0);
                    self.owners.lock().unwrap().retain(|_, owner| *owner != who);
                    if self.voices.lock().unwrap().remove(&who).is_some() {
                        self.tell(News::Speaks(who, false));
                    }
                }
                op @ 21..=31 => {
                    let replies = self.circle.lock().unwrap().read(op, data);
                    self.answer(&line, replies)?;
                }
                _ => {}
            }
        }
    }

    /// Sends the replies of the inner lock, and tells how it stands now.
    fn answer(&self, line: &Line, replies: Vec<Reply>) -> Option<()> {
        for reply in replies {
            match reply {
                Reply::Text(text) => line.say(&text.to_string()),
                Reply::Bytes(bytes) => line.say_bytes(&bytes),
            }
            .ok()?;
        }
        let digits = {
            let circle = self.circle.lock().unwrap();
            circle.is_closed().then(|| circle.digits().unwrap_or_default().to_string())
        };
        self.tell(News::Closed(digits));
        Some(())
    }

    fn find_way(&self, ready: &Value) -> Option<Begun> {
        let modes: Vec<&str> = ready["modes"].as_array()?.iter().filter_map(Value::as_str).collect();
        let way = Outer::WAYS.into_iter().find(|way| modes.contains(way))?.into();
        let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
        socket.connect((ready["ip"].as_str()?, number(&ready["port"]) as u16)).ok()?;
        socket.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
        Some(Begun { voice: number(&ready["ssrc"]) as u32, way, socket: Some(socket) })
    }

    fn keep_beating(self: &Arc<Self>, line: &Arc<Line>, every: u64) {
        let (inside, line) = (self.clone(), Arc::downgrade(line));
        let beat = move || {
            while !inside.is_over.load(Relaxed) {
                let Some(line) = line.upgrade() else { return };
                inside.beaten.store(now(), Relaxed);
                if line.say(&json!({ "op": 3, "d": { "t": now(), "seq_ack": inside.heard.load(Relaxed) } }).to_string()).is_err() {
                    return;
                }
                drop(line);
                inside.rest(Duration::from_millis(every));
            }
        };
        let _ = std::thread::Builder::new().stack_size(128 << 10).spawn(beat);
    }

    /// Waits, but no longer than the call lasts.
    fn rest(&self, long: Duration) {
        let until = Instant::now() + long;
        while !self.is_over.load(Relaxed) {
            let Some(left) = until.checked_duration_since(Instant::now()) else { return };
            let turn = self.wake.0.lock().unwrap();
            let _ = self.wake.1.wait_timeout(turn, left);
        }
    }

    /// Waits until somebody wakes the microphone and the speakers, or a moment has passed.
    fn doze(&self) {
        let turn = self.wake.0.lock().unwrap();
        let _ = self.wake.1.wait_timeout(turn, Duration::from_millis(500));
    }

    /// Hears the others, as long as this is the way to them.
    fn listen(&self, way: Arc<Way>) {
        let (mut packet, mut kept) = ([0; 4096], Instant::now());
        while !self.is_over.load(Relaxed) && self.way.lock().unwrap().as_ref().is_some_and(|now| Arc::ptr_eq(now, &way)) {
            // Routers forget a way that nobody walks.
            if kept.elapsed() > Duration::from_secs(5) {
                kept = Instant::now();
                let _ = way.socket.send(&[0x13, 0x37]);
            }
            let Ok(long) = way.socket.recv(&mut packet) else { continue };
            let Some(opened) = way.lock.open(&mut packet[..long]).filter(|_| !self.taste.is_deaf.load(Relaxed)) else { continue };
            let Some(who) = self.owners.lock().unwrap().get(&opened.voice).copied() else { continue };
            let Some(sound) = self.circle.lock().unwrap().open(who.0, opened.sound) else { continue };
            let mut voices = self.voices.lock().unwrap();
            if !voices.contains_key(&who) {
                let Some(voice) = Voice::new(self.taste.volume_of(who)) else { continue };
                voices.insert(who, voice);
            }
            voices.get_mut(&who).unwrap().take(opened.number, sound);
            drop(voices);
            self.wake.1.notify_all();
        }
    }

    /// Plays the others. The speakers are only open while there is something to hear.
    fn play(self: Arc<Self>) {
        const STAYS: Duration = Duration::from_secs(4);
        const SPEAKS: f32 = 0.01;
        sound::join_audio();
        let mut speaking: Vec<Id> = Vec::new();
        while !self.is_over.load(Relaxed) {
            if !self.voices.lock().unwrap().values().any(Voice::is_awake) {
                self.doze();
                continue;
            }
            let chosen = self.taste.devices.lock().unwrap().1.clone();
            let open = |id: Option<String>| Speaker::open(&id?).ok();
            let Some(speaker) = open(Some(chosen.clone()).filter(|id| !id.is_empty())).or_else(|| open(sound::default_id(false))) else {
                self.doze();
                continue;
            };
            let mut heard = Instant::now();
            while !self.is_over.load(Relaxed) && heard.elapsed() < STAYS && self.taste.devices.lock().unwrap().1 == chosen {
                let played = speaker.play(|mix| {
                    mix.fill([0.0; 2]);
                    self.voices.lock().unwrap().values_mut().for_each(|voice| voice.play(mix));
                    soften(mix);
                });
                if played.is_err() {
                    break;
                }
                let now: Vec<Id> = self.voices.lock().unwrap().iter().filter(|(_, voice)| voice.level > SPEAKS).map(|(who, _)| *who).collect();
                if !now.is_empty() {
                    heard = Instant::now();
                }
                now.iter().filter(|who| !speaking.contains(who)).for_each(|who| self.tell(News::Speaks(*who, true)));
                speaking.iter().filter(|who| !now.contains(who)).for_each(|who| self.tell(News::Speaks(*who, false)));
                speaking = now;
            }
        }
    }

    /// Sends the own voice. The microphone is only open while this account may be heard.
    fn speak(self: Arc<Self>) {
        sound::join_audio();
        let mut words = Words::default();
        while !self.is_over.load(Relaxed) {
            let way = self.way.lock().unwrap().clone();
            let Some(way) = way.filter(|_| !self.taste.is_silent()) else {
                self.doze();
                continue;
            };
            let chosen = self.taste.devices.lock().unwrap().0.clone();
            let open = |id: Option<String>| Listener::microphone(&id?).ok();
            let Some(microphone) = open(Some(chosen.clone()).filter(|id| !id.is_empty())).or_else(|| open(sound::default_id(true))) else {
                self.doze();
                continue;
            };
            let Some(mut pack) = Pack::new(self.place.bits) else { return };
            let is_wanted = || !self.is_over.load(Relaxed) && !self.taste.is_silent() && self.taste.devices.lock().unwrap().0 == chosen && self.way.lock().unwrap().as_ref().is_some_and(|now| Arc::ptr_eq(now, &way));
            while is_wanted() && microphone.hear(|sound| self.say(sound, &way, &mut pack, &mut words)).is_ok() {}
            self.stop(&way, &mut words);
        }
    }

    fn say(&self, sound: &[Frame], way: &Way, pack: &mut Pack, words: &mut Words) {
        let gain = self.taste.gain.load(Relaxed) as f32 / 100.0;
        words.waiting.extend(sound.iter().map(|[left, right]| [left * gain, right * gain]));
        while let Some((part, _)) = words.waiting.split_first_chunk::<PART>() {
            let mut part = *part;
            words.waiting.drain(..PART);
            soften(&mut part);
            words.time = words.time.wrapping_add(PART as u32);
            let is_loud = self.taste.is_open.load(Relaxed) || words.gate.hear(&part);
            let mut room = [0; 1500];
            // Packed even if nobody gets it, so that a word begins as it was said.
            let Some(packed) = pack.pack(&part, &mut room) else { continue };
            if is_loud {
                if !std::mem::replace(&mut words.is_open, true) {
                    self.speaks(true);
                    if let Some(before) = words.before.take() {
                        words.send(way, &self.circle, &before, PART as u32);
                    }
                }
                words.ending = 0;
                words.send(way, &self.circle, packed, 0);
            } else {
                words.before = Some(packed.to_vec());
                if words.is_open && words.ending < 5 {
                    words.ending += 1;
                    words.send(way, &self.circle, &SILENCE, 0);
                } else if words.is_open {
                    self.stop(way, words);
                }
            }
        }
    }

    fn stop(&self, way: &Way, words: &mut Words) {
        words.waiting.clear();
        words.before = None;
        if std::mem::take(&mut words.is_open) {
            (words.ending..5).for_each(|_| words.send(way, &self.circle, &SILENCE, 0));
            words.ending = 0;
            self.speaks(false);
        }
    }

    fn speaks(&self, on: bool) {
        self.speaks.store(on, Relaxed);
        self.say_speaking();
        self.tell(News::Speaks(self.place.me, on));
    }

    fn say_speaking(&self) {
        let voice = self.way.lock().unwrap().as_ref().map(|way| way.voice);
        if let (Some(line), Some(voice)) = (self.line.lock().unwrap().clone(), voice) {
            let _ = line.say(&json!({ "op": 5, "d": { "speaking": self.speaks.load(Relaxed) as u8, "delay": 0, "ssrc": voice } }).to_string());
        }
    }
}

/// What this account is saying.
struct Words {
    gate: Gate,
    waiting: Vec<Frame>,
    /// The part before the first loud one, since words begin softly.
    before: Option<Vec<u8>>,
    is_open: bool,
    /// Silent packets that were sent at the end.
    ending: u32,
    number: u16,
    time: u32,
}

impl Default for Words {
    fn default() -> Self {
        Self { gate: Gate::new(-36.0), waiting: Vec::new(), before: None, is_open: false, ending: 0, number: now() as u16, time: now() as u32 }
    }
}

impl Words {
    fn send(&mut self, way: &Way, circle: &Mutex<Circle>, packed: &[u8], ago: u32) {
        way.send(self.number, self.time.wrapping_sub(ago), circle, packed);
        self.number = self.number.wrapping_add(1);
    }
}

/// Asks how this PC looks from outside.
fn discover(socket: &UdpSocket, voice: u32) -> Option<(String, u16)> {
    let mut question = [0; 74];
    question[..4].copy_from_slice(&[0, 1, 0, 70]);
    question[4..8].copy_from_slice(&voice.to_be_bytes());
    let mut answer = [0; 512];
    for _ in 0..10 {
        socket.send(&question).ok()?;
        let Ok(long) = socket.recv(&mut answer) else { continue };
        if long >= 74 && answer[..2] == [0, 2] {
            let address = answer[8..72].split(|byte| *byte == 0).next()?;
            return Some((std::str::from_utf8(address).ok()?.into(), u16::from_be_bytes([answer[72], answer[73]])));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::Stage;
    use crate::voice::{loudness, tests::{share, tone}};
    use kit::Win;

    struct Guest {
        call: Call,
        post: Post,
        heard: Vec<News>,
        words: Words,
        pack: Pack,
    }

    impl Guest {
        fn join(stage: &Stage, who: u64) -> Self {
            let place = Place { number: 1, server: Id(7), channel: Id(Stage::CHANNEL), me: Id(who), session: who.to_string(), token: "two".into(), address: stage.address(), bits: 64_000 };
            let taste = Taste { gain: AtomicU32::new(100), volume: AtomicU32::new(100), ..Default::default() };
            let post = Post::new(Win { hwnd: Default::default() });
            // Neither the microphone nor the speakers of this PC take part.
            let call = Call::with(place, taste.into(), post.clone(), &[Inside::stay]);
            Self { call, post, heard: Vec::new(), words: Words::default(), pack: Pack::new(64_000).unwrap() }
        }

        fn look(&mut self) -> &[News] {
            self.heard.extend(self.post.empty().into_iter().filter_map(|told| if let Told::Call(1, news) = told { Some(news) } else { None }));
            &self.heard
        }

        fn digits(&mut self) -> Option<String> {
            self.look().iter().rev().find_map(|news| if let News::Closed(digits) = news { Some(digits.clone()) } else { None }).flatten()
        }

        fn say(&mut self, high: f32, at: usize) {
            let way = self.call.0.way.lock().unwrap().clone().unwrap();
            self.call.0.say(&tone(at * PART, high, 0.4), &way, &mut self.pack, &mut self.words);
        }

        fn hear(&self) -> [Frame; PART] {
            let mut mix = [[0.0; 2]; PART];
            self.call.0.voices.lock().unwrap().values_mut().for_each(|voice| voice.play(&mut mix));
            mix
        }
    }

    fn until(what: &str, mut is_so: impl FnMut() -> bool) {
        let begin = Instant::now();
        while !is_so() {
            assert!(begin.elapsed() < Duration::from_secs(10), "waited too long: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Everybody speaks at once, each in their own tone, for as long as `parts` take.
    fn chat(guests: &mut [Guest], parts: usize) -> Vec<Vec<Frame>> {
        let mut all = vec![Vec::new(); guests.len()];
        for at in 0..parts {
            guests.iter_mut().enumerate().for_each(|(i, guest)| guest.say(300.0 + 200.0 * i as f32, at));
            std::thread::sleep(Duration::from_millis(4));
            guests.iter().zip(&mut all).for_each(|(guest, all)| all.extend(guest.hear()));
        }
        all.into_iter().map(|sound| sound[parts * PART / 2..].to_vec()).collect()
    }

    #[test]
    fn people_talk_and_nobody_else_can_listen() {
        let stage = Stage::open();
        let mut guests = vec![Guest::join(&stage, 11)];
        until("the first is there", || guests[0].look().contains(&News::There));
        assert_eq!(guests[0].digits(), None, "nobody to share a key with");
        guests[0].say(300.0, 0);
        assert_eq!(stage.packets(), 0, "nothing leaves without the inner lock");

        guests.push(Guest::join(&stage, 22));
        until("two share a key", || guests.iter_mut().all(|guest| guest.digits().is_some()));
        let digits: Vec<_> = guests.iter_mut().map(Guest::digits).collect();
        assert_eq!(digits[0], digits[1]);
        assert_eq!(digits[0].as_ref().unwrap().len(), 30);
        let heard = chat(&mut guests, 60);
        for (me, other) in [(0, 500.0), (1, 300.0)] {
            assert!((0.33..0.47).contains(&share(&heard[me], other)), "{me} hears {}", share(&heard[me], other));
            assert!(share(&heard[me], 800.0 - other) < 0.02, "nobody hears themselves");
        }

        guests.push(Guest::join(&stage, 33));
        until("three share a new key", || {
            let all: Vec<_> = guests.iter_mut().map(Guest::digits).collect();
            all.iter().all(|one| one.is_some() && *one == all[0] && *one != digits[0])
        });
        let heard = chat(&mut guests, 60);
        for (me, others) in [(0, [500.0, 700.0]), (1, [300.0, 700.0]), (2, [300.0, 500.0])] {
            for other in others {
                assert!((0.33..0.47).contains(&share(&heard[me], other)), "{me} hears {} of {other}", share(&heard[me], other));
            }
        }
        assert!(stage.packets() > 200 && stage.readable() == 0, "{} of {} packets could be read on the way", stage.readable(), stage.packets());

        // One of them goes. The others get a key that the one who left doesn't have.
        let before = guests[0].digits();
        drop(guests.pop());
        until("two are left", || {
            let all: Vec<_> = guests.iter_mut().map(Guest::digits).collect();
            all[0].is_some() && all[0] == all[1] && all[0] != before
        });
        let heard = chat(&mut guests, 40);
        assert!(share(&heard[0], 500.0) > 0.33 && share(&heard[0], 700.0) < 0.02);
    }

    #[test]
    fn a_call_goes_on_after_the_line_was_cut() {
        let stage = Stage::open();
        let mut guests = vec![Guest::join(&stage, 11), Guest::join(&stage, 22)];
        until("two share a key", || guests.iter_mut().all(|guest| guest.digits().is_some()));
        stage.cut();
        until("both are back", || guests.iter_mut().all(|guest| guest.look().iter().filter(|news| **news == News::There).count() == 2));
        assert_eq!(stage.resumed(), 2);
        let heard = chat(&mut guests, 40);
        assert!(share(&heard[0], 500.0) > 0.33);
    }

    #[test]
    fn a_call_that_ends_says_why() {
        let stage = Stage::open();
        let mut guest = Guest::join(&stage, 11);
        until("the first is there", || guest.look().contains(&News::There));
        stage.send_away(4014);
        until("it is over", || guest.look().last() == Some(&News::Over("You are not in this call any more.".into())));
        assert!(guest.call.0.is_over.load(Relaxed) && loudness(&guest.hear()) < -90.0);
    }
}
