//! The sound server of Linux. PipeWire and PulseAudio understand the same messages.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use windows::core::Result;

/// New enough for everything here, and old enough for short answers.
const VERSION: u32 = 13;
pub const NOBODY: u32 = u32::MAX;
const HEAD: usize = 20;
const PATIENCE: Duration = Duration::from_secs(3);

/// What the server can be asked for, by its numbers.
#[derive(Clone, Copy, PartialEq, Debug)]
#[repr(u32)]
pub enum Ask {
    Play = 3,
    Hear = 5,
    Enter = 8,
    Name = 9,
    About = 20,
    Speaker = 21,
    Speakers = 22,
    Microphone = 23,
    Microphones = 24,
    Programs = 30,
    Follow = 35,
    SetSpeaker = 36,
    SetProgram = 37,
    SetMicrophone = 38,
    MuteSpeaker = 39,
    MuteMicrophone = 40,
    Pause = 41,
    Forget = 42,
    UseSpeaker = 44,
    UseMicrophone = 45,
}

const ERROR: u32 = 0;
const REPLY: u32 = 2;
const REQUEST: u32 = 61;
const PLAYING_ENDED: u32 = 64;
const HEARING_ENDED: u32 = 65;
const CHANGED: u32 = 66;

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Text(Option<String>),
    Number(u32),
    Long(u64),
    Flag(bool),
    Bytes(Vec<u8>),
    /// Kind of numbers, channels, and how many a second.
    Format(u8, u8, u32),
    Map(Vec<u8>),
    Volume(Vec<u32>),
    About(Vec<(String, String)>),
}

pub enum Message {
    Answer(u32, Option<Vec<Value>>),
    /// So many more bytes are wanted.
    Wants(usize),
    Sound(Vec<u8>),
    Ended,
    /// Something that is followed is not as it was.
    Changed,
}

pub struct Pulse {
    stream: UnixStream,
    read: Vec<u8>,
    early: VecDeque<Message>,
    count: u32,
}

impl Value {
    pub fn text(text: &str) -> Self {
        Self::Text(Some(text.into()))
    }

    pub fn as_text(&self) -> &str {
        match self {
            Self::Text(Some(text)) => text,
            _ => "",
        }
    }

    pub fn as_number(&self) -> u32 {
        if let Self::Number(number) = self { *number } else { NOBODY }
    }

    fn write(&self, to: &mut Vec<u8>) {
        let text = |to: &mut Vec<u8>, text: &str| {
            to.push(b't');
            to.extend(text.bytes().filter(|byte| *byte != 0));
            to.push(0);
        };
        let long = |to: &mut Vec<u8>, kind: u8, number: u32| {
            to.push(kind);
            to.extend(number.to_be_bytes());
        };
        match self {
            Self::Text(None) => to.push(b'N'),
            Self::Text(Some(own)) => text(to, own),
            Self::Number(number) => long(to, b'L', *number),
            Self::Long(number) => {
                to.push(b'R');
                to.extend(number.to_be_bytes());
            }
            Self::Flag(on) => to.push(if *on { b'1' } else { b'0' }),
            Self::Bytes(bytes) => {
                long(to, b'x', bytes.len() as u32);
                to.extend(bytes);
            }
            Self::Format(kind, channels, rate) => {
                to.extend([b'a', *kind, *channels]);
                to.extend(rate.to_be_bytes());
            }
            Self::Map(places) => {
                to.extend([b'm', places.len() as u8]);
                to.extend(places);
            }
            Self::Volume(all) => {
                to.extend([b'v', all.len() as u8]);
                all.iter().for_each(|one| to.extend(one.to_be_bytes()));
            }
            Self::About(all) => {
                to.push(b'P');
                for (name, value) in all {
                    text(to, name);
                    let value = [value.as_bytes(), &[0]].concat();
                    long(to, b'L', value.len() as u32);
                    long(to, b'x', value.len() as u32);
                    to.extend(value);
                }
                to.push(b'N');
            }
        }
    }

    fn read(from: &mut &[u8]) -> Option<Self> {
        let kind = take(from, 1)?[0];
        Some(match kind {
            b'N' => Self::Text(None),
            b't' => {
                let end = from.iter().position(|byte| *byte == 0)?;
                let text = String::from_utf8_lossy(take(from, end)?).into_owned();
                take(from, 1)?;
                Self::Text(Some(text))
            }
            b'L' => Self::Number(number(from)?),
            b'B' => Self::Number(take(from, 1)?[0] as u32),
            b'R' | b'r' | b'U' | b'T' => Self::Long(u64::from_be_bytes(take(from, 8)?.try_into().ok()?)),
            b'1' => Self::Flag(true),
            b'0' => Self::Flag(false),
            b'V' => Self::Number(number(from)?),
            b'x' => {
                let long = number(from)? as usize;
                Self::Bytes(take(from, long)?.to_vec())
            }
            b'a' => {
                let about = take(from, 2)?;
                Self::Format(about[0], about[1], number(from)?)
            }
            b'm' => {
                let count = take(from, 1)?[0] as usize;
                Self::Map(take(from, count)?.to_vec())
            }
            b'v' => {
                let count = take(from, 1)?[0];
                Self::Volume((0..count).map(|_| number(from)).collect::<Option<_>>()?)
            }
            b'P' => {
                let mut all = Vec::new();
                while let Self::Text(Some(name)) = Self::read(from)? {
                    Self::read(from)?;
                    let Self::Bytes(value) = Self::read(from)? else { return None };
                    all.push((name, String::from_utf8_lossy(&value).trim_end_matches('\0').to_string()));
                }
                Self::About(all)
            }
            _ => return None,
        })
    }
}

fn take<'a>(from: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (part, rest) = from.split_at_checked(count)?;
    *from = rest;
    Some(part)
}

fn number(from: &mut &[u8]) -> Option<u32> {
    Some(u32::from_be_bytes(take(from, 4)?.try_into().ok()?))
}

/// Where the server listens.
fn door() -> Option<PathBuf> {
    let named = std::env::var("PULSE_SERVER").ok().map(|name| PathBuf::from(name.trim_start_matches("unix:")));
    let usual = std::env::var_os("PULSE_RUNTIME_PATH").map(|folder| PathBuf::from(folder).join("native"));
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(|folder| PathBuf::from(folder).join("pulse/native"));
    [named, usual, own].into_iter().flatten().find(|path| path.exists())
}

/// Lets in who is allowed to read it. PipeWire does not ask for it.
fn cookie() -> Vec<u8> {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let named = std::env::var_os("PULSE_COOKIE").map(PathBuf::from);
    let all = [named, Some(home.join(".config/pulse/cookie")), Some(home.join(".pulse-cookie"))];
    let mut cookie = all.into_iter().flatten().find_map(|path| std::fs::read(path).ok()).unwrap_or_default();
    cookie.resize(256, 0);
    cookie
}

impl Pulse {
    pub fn connect() -> Result<Self> {
        let door = door().ok_or("there is no sound server")?;
        let stream = UnixStream::connect(door).map_err(|_| "the sound server does not answer")?;
        let mut pulse = Self { stream, read: Vec::new(), early: VecDeque::new(), count: 0 };
        pulse.ask(Ask::Enter, &[Value::Number(VERSION), Value::Bytes(cookie())])?;
        let about = [("application.name".into(), "K Suite".into()), ("application.process.id".into(), std::process::id().to_string())];
        pulse.ask(Ask::Name, &[Value::About(about.into())])?;
        Ok(pulse)
    }

    /// Asks for something and waits for the answer.
    pub fn ask(&mut self, what: Ask, with: &[Value]) -> Result<Vec<Value>> {
        self.count += 1;
        let own = self.count;
        let mut body = Vec::new();
        [Value::Number(what as u32), Value::Number(own)].iter().chain(with).for_each(|value| value.write(&mut body));
        self.send(NOBODY, &body)?;
        let start = Instant::now();
        while start.elapsed() < PATIENCE {
            match self.receive(PATIENCE)? {
                Some(Message::Answer(number, answer)) if number == own => return answer.ok_or_else(|| "the sound server refuses that".into()),
                Some(other) => self.early.push_back(other),
                None => {}
            }
        }
        Err("the sound server does not answer".into())
    }

    /// Messages go to nobody, sound to a channel.
    pub fn send(&mut self, channel: u32, body: &[u8]) -> Result<()> {
        let head = [body.len() as u32, channel, 0, 0, 0].map(u32::to_be_bytes).concat();
        self.stream.write_all(&head).and_then(|_| self.stream.write_all(body)).map_err(|_| "the sound server is gone".into())
    }

    /// The next message, if one comes soon enough.
    pub fn next(&mut self, patience: Duration) -> Result<Option<Message>> {
        match self.early.pop_front() {
            Some(message) => Ok(Some(message)),
            None => self.receive(patience),
        }
    }

    fn receive(&mut self, patience: Duration) -> Result<Option<Message>> {
        const MOST: usize = 1 << 24;
        let end = Instant::now() + patience;
        loop {
            while self.read.len() >= HEAD {
                let part = |at: usize| u32::from_be_bytes([0, 1, 2, 3].map(|i| self.read[at * 4 + i]));
                let (long, channel) = (part(0) as usize, part(1));
                if long > MOST {
                    return Err("the sound server talks nonsense".into());
                }
                if self.read.len() < HEAD + long {
                    break;
                }
                let body = self.read[HEAD..HEAD + long].to_vec();
                self.read.drain(..HEAD + long);
                if channel != NOBODY {
                    return Ok(Some(Message::Sound(body)));
                }
                if let Some(message) = understand(&body) {
                    return Ok(Some(message));
                }
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(None);
            }
            let _ = self.stream.set_read_timeout(Some(left.max(Duration::from_millis(1))));
            let mut more = [0; 1 << 14];
            match self.stream.read(&mut more) {
                Ok(0) => return Err("the sound server is gone".into()),
                Ok(count) => self.read.extend(&more[..count]),
                Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
                Err(_) => return Err("the sound server is gone".into()),
            }
        }
    }
}

fn understand(body: &[u8]) -> Option<Message> {
    let mut rest = body;
    let (what, number) = (Value::read(&mut rest)?.as_number(), Value::read(&mut rest)?.as_number());
    let mut values = || {
        let mut all = Vec::new();
        while let Some(value) = Value::read(&mut rest) {
            all.push(value);
        }
        all
    };
    Some(match what {
        REPLY => Message::Answer(number, Some(values())),
        ERROR => Message::Answer(number, None),
        REQUEST => Message::Wants(values().get(1)?.as_number() as usize),
        PLAYING_ENDED | HEARING_ENDED => Message::Ended,
        CHANGED => Message::Changed,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_again() {
        let all = [
            Value::text("K\u{FC}che"), Value::Text(None), Value::Number(7), Value::Long(1 << 40), Value::Flag(true), Value::Flag(false), Value::Bytes(vec![1, 2, 3]),
            Value::Format(5, 2, 48_000), Value::Map(vec![1, 2]), Value::Volume(vec![65_536, 30_000]), Value::About(vec![("a".into(), "b c".into())]),
        ];
        let mut bytes = Vec::new();
        all.iter().for_each(|value| value.write(&mut bytes));
        let mut rest = &bytes[..];
        let again: Vec<Value> = std::iter::from_fn(|| Value::read(&mut rest)).collect();
        assert_eq!(again, all);
        for cut in 0..bytes.len() {
            let mut rest = &bytes[..cut];
            while Value::read(&mut rest).is_some() {}
        }
    }
}
