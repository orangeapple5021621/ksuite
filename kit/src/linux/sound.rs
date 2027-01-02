//! Sound devices: playing to one, listening to a microphone, or to what is played.

use super::pulse::{Ask, Message, Pulse, Value, NOBODY};
use std::cell::{Cell, RefCell};
use std::time::Duration;
use windows::core::Result;

/// Left and right at one moment.
pub type Frame = [f32; 2];
/// Moments per second.
pub const RATE: u32 = 48_000;
const FRAME: usize = size_of::<Frame>();
/// How much sound is on its way at a time, in bytes.
const AHEAD: u32 = RATE / 20 * FRAME as u32;
/// The same for music, which has to go on whatever else the PC does.
pub const IN_STORE: Duration = Duration::from_millis(200);
const WAIT: Duration = Duration::from_millis(200);

/// Sound has its turn here without asking.
pub fn join_audio() {}

/// A device as the server describes it.
struct Device {
    name: String,
    about: String,
    /// It only repeats what some speakers play.
    is_echo: bool,
}

fn list(what: Ask) -> Vec<Device> {
    const LONG: usize = 15;
    let all = Pulse::connect().and_then(|mut pulse| pulse.ask(what, &[])).unwrap_or_default();
    all.chunks_exact(LONG).map(|one| Device { name: one[1].as_text().into(), about: one[2].as_text().into(), is_echo: what == Ask::Microphones && one[8].as_number() != NOBODY }).collect()
}

/// Everything that can play sound right now, as (id, name).
pub fn speakers() -> Vec<(String, String)> {
    list(Ask::Speakers).into_iter().map(|device| (device.name, device.about)).collect()
}

/// The same for everything that can hear.
pub fn microphones() -> Vec<(String, String)> {
    list(Ask::Microphones).into_iter().filter(|device| !device.is_echo).map(|device| (device.name, device.about)).collect()
}

/// The id of the speakers in use, or of the microphone.
pub fn default_id(microphone: bool) -> Option<String> {
    let about = Pulse::connect().and_then(|mut pulse| pulse.ask(Ask::About, &[])).ok()?;
    let name = about.get(if microphone { 6 } else { 5 })?.as_text().to_string();
    // Without a microphone the server would have one hear what the speakers play.
    let is_there = if microphone { microphones().iter().any(|(own, _)| *own == name) } else { !name.is_empty() };
    is_there.then_some(name)
}

pub fn microphones_in_use() -> Vec<String> {
    default_id(true).into_iter().collect()
}

/// 32-bit stereo. The server converts to and from whatever the device wants.
fn format(rate: u32) -> [Value; 2] {
    const FLOATS: u8 = 5;
    [Value::Format(FLOATS, 2, rate), Value::Map(vec![1, 2])]
}

fn title() -> Value {
    Value::About(vec![("media.name".into(), "K Suite".into())])
}

pub struct Speaker {
    pulse: RefCell<Pulse>,
    channel: u32,
    wanted: Cell<usize>,
}

impl Speaker {
    pub fn open(id: &str) -> Result<Self> {
        Self::with(id, RATE, AHEAD)
    }

    /// For music, with its own number of moments in a second. What is heard lies `IN_STORE` behind what was played.
    pub fn for_music(id: &str, rate: u32) -> Result<Self> {
        Self::with(id, rate, rate * IN_STORE.as_millis() as u32 / 1000 * FRAME as u32)
    }

    fn with(id: &str, rate: u32, ahead: u32) -> Result<Self> {
        const LOUD: u32 = 0x10000;
        let mut pulse = Pulse::connect()?;
        let flag = Value::Flag;
        let mut with = format(rate).to_vec();
        with.extend([Value::Number(NOBODY), Value::text(id), Value::Number(NOBODY), flag(false), Value::Number(ahead), Value::Number(NOBODY), Value::Number(NOBODY), Value::Number(0)]);
        with.push(Value::Volume(vec![LOUD; 2]));
        // Nothing special about its format, and the device may keep little in store.
        with.extend([false; 7].map(flag));
        with.extend([flag(false), flag(true), title()]);
        let answer = pulse.ask(Ask::Play, &with)?;
        let [channel, _, wanted] = [0, 1, 2].map(|at| answer.get(at).map_or(0, Value::as_number));
        Ok(Self { pulse: RefCell::new(pulse), channel, wanted: Cell::new(wanted as usize) })
    }

    /// Stands still, with everything that is in store, or goes on from there.
    pub fn pause(&self, is_on: bool) -> Result<()> {
        self.pulse.borrow_mut().ask(Ask::Pause, &[Value::Number(self.channel), Value::Flag(is_on)]).map(|_| ())
    }

    /// Lets go of what is in store.
    pub fn forget(&self) -> Result<()> {
        self.pulse.borrow_mut().ask(Ask::Forget, &[Value::Number(self.channel)]).map(|_| ())
    }

    /// Waits until there is room, then has `fill` make that much sound.
    pub fn play(&self, fill: impl FnOnce(&mut [Frame])) -> Result<()> {
        let mut pulse = self.pulse.borrow_mut();
        if self.wanted.get() < FRAME {
            match pulse.next(WAIT)? {
                Some(Message::Wants(bytes)) => self.wanted.set(self.wanted.get() + bytes),
                Some(Message::Ended) => return Err("the speakers are gone".into()),
                _ => return Ok(()),
            }
        }
        let count = (self.wanted.get() / FRAME).min(RATE as usize / 4);
        if count > 0 {
            let mut room = vec![[0.0; 2]; count];
            fill(&mut room);
            self.wanted.set(self.wanted.get() - count * FRAME);
            let bytes: Vec<u8> = room.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
            pulse.send(self.channel, &bytes)?;
        }
        Ok(())
    }
}

/// Hears a microphone, or what programs play.
pub struct Listener {
    pulse: RefCell<Pulse>,
}

impl Listener {
    /// Hears one program, on whichever device it plays.
    pub fn open(process: u32) -> Result<Self> {
        const LONG: usize = 14;
        let mut pulse = Pulse::connect()?;
        let all = pulse.ask(Ask::Programs, &[])?;
        let is_its = |one: &&[Value]| matches!(&one[13], Value::About(about) if about.iter().any(|(name, value)| name == "application.process.id" && *value == process.to_string()));
        let found = all.chunks_exact(LONG).find(is_its).ok_or("the program plays nothing")?;
        let echo = echo_of(&mut pulse, |device| device[0].as_number() == found[4].as_number())?;
        Self::hear_from(pulse, &echo, found[0].as_number())
    }

    /// Hears everything that is played.
    pub fn others() -> Result<Self> {
        let mut pulse = Pulse::connect()?;
        let about = pulse.ask(Ask::About, &[])?;
        let speakers = about.get(5).map_or("", Value::as_text).to_string();
        let echo = echo_of(&mut pulse, |device| device[1].as_text() == speakers)?;
        Self::hear_from(pulse, &echo, NOBODY)
    }

    pub fn microphone(id: &str) -> Result<Self> {
        if id.is_empty() {
            return Err("there is no microphone".into());
        }
        Self::hear_from(Pulse::connect()?, id, NOBODY)
    }

    pub fn microphone_for(id: &str, _is_call: bool) -> Result<Self> {
        Self::microphone(id)
    }

    fn hear_from(mut pulse: Pulse, device: &str, program: u32) -> Result<Self> {
        let flag = Value::Flag;
        let mut with = format(RATE).to_vec();
        with.extend([Value::Number(NOBODY), Value::text(device), Value::Number(NOBODY), flag(false), Value::Number(AHEAD / 2)]);
        with.extend([false; 7].map(flag));
        with.extend([flag(false), flag(true), title(), Value::Number(program)]);
        pulse.ask(Ask::Hear, &with)?;
        Ok(Self { pulse: RefCell::new(pulse) })
    }

    /// Waits for sound and hands over all there is.
    pub fn hear(&self, mut take: impl FnMut(&[Frame])) -> Result<()> {
        let mut pulse = self.pulse.borrow_mut();
        let mut wait = WAIT;
        while let Some(message) = pulse.next(wait)? {
            wait = Duration::ZERO;
            match message {
                Message::Sound(bytes) => {
                    let value = |at: &[u8]| f32::from_le_bytes([at[0], at[1], at[2], at[3]]);
                    let frames: Vec<Frame> = bytes.chunks_exact(FRAME).map(|one| [value(one), value(&one[4..])]).collect();
                    take(&frames);
                }
                Message::Ended => return Err("the device is gone".into()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// The device that repeats what some speakers play.
fn echo_of(pulse: &mut Pulse, is_wanted: impl Fn(&[Value]) -> bool) -> Result<String> {
    const LONG: usize = 15;
    let all = pulse.ask(Ask::Speakers, &[])?;
    let found = all.chunks_exact(LONG).find(|device| is_wanted(device)).ok_or("there are no speakers")?;
    Ok(found[9].as_text().into())
}
