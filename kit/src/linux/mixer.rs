//! How loud the speakers are, and every program that plays something.

use super::pulse::{Ask, Message, Pulse, Value, NOBODY};
use std::time::Duration;
use windows::core::Result;

/// What the server calls fully loud.
const FULL: f32 = 65_536.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Speakers,
    Microphones,
}

/// Speakers or a microphone.
#[derive(Clone, Debug)]
pub struct Device {
    /// What the server knows it by.
    pub id: String,
    pub name: String,
    pub in_use: bool,
    pub loud: Loud,
}

/// How loud something is, on every channel of its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loud {
    channels: Vec<u32>,
    pub is_muted: bool,
}

/// A program that plays something.
#[derive(Clone, Debug)]
pub struct Playing {
    number: u32,
    pub name: String,
    /// The file that runs, if the program says so.
    pub program: String,
    pub loud: Loud,
}

pub struct Mixer(Pulse);

impl Side {
    /// Whichever of them is in use.
    fn in_use(self) -> Value {
        Value::text(if self == Self::Speakers { "@DEFAULT_SINK@" } else { "@DEFAULT_SOURCE@" })
    }

    fn either(self, speakers: Ask, microphones: Ask) -> Ask {
        if self == Self::Speakers { speakers } else { microphones }
    }
}

impl Loud {
    /// From 0 to 1, or more if somebody has made it louder than it should be.
    pub fn level(&self) -> f32 {
        self.channels.iter().max().map_or(0.0, |loudest| *loudest as f32 / FULL)
    }

    pub fn muted(self, is_muted: bool) -> Self {
        Self { is_muted, ..self }
    }

    /// The same balance between the channels at another level.
    pub fn at(&self, level: f32) -> Self {
        let now = self.level();
        let channel = |one: &u32| (level.max(0.0) * FULL * if now > 0.0 { *one as f32 / FULL / now } else { 1.0 }).round() as u32;
        Self { channels: self.channels.iter().map(channel).collect(), ..*self }
    }

    fn read(channels: &Value, is_muted: Option<&Value>) -> Option<Self> {
        let Value::Volume(channels) = channels else { return None };
        Some(Self { channels: channels.clone(), is_muted: is_muted == Some(&Value::Flag(true)) })
    }
}

impl Mixer {
    pub fn open() -> Result<Self> {
        Pulse::connect().map(Self)
    }

    /// How loud the device in use is.
    pub fn loud(&mut self, side: Side) -> Result<Loud> {
        let about = self.0.ask(side.either(Ask::Speaker, Ask::Microphone), &[Value::Number(NOBODY), side.in_use()])?;
        about.get(6).and_then(|channels| Loud::read(channels, about.get(7))).ok_or_else(|| "the sound server says nothing about it".into())
    }

    pub fn set_loud(&mut self, side: Side, loud: &Loud) -> Result<()> {
        self.0.ask(side.either(Ask::SetSpeaker, Ask::SetMicrophone), &[Value::Number(NOBODY), side.in_use(), Value::Volume(loud.channels.clone())])?;
        self.0.ask(side.either(Ask::MuteSpeaker, Ask::MuteMicrophone), &[Value::Number(NOBODY), side.in_use(), Value::Flag(loud.is_muted)]).map(drop)
    }

    /// Everything that could be in use on a side.
    pub fn devices(&mut self, side: Side) -> Result<Vec<Device>> {
        const LONG: usize = 15;
        let about = self.0.ask(Ask::About, &[])?;
        let used = about.get(if side == Side::Speakers { 5 } else { 6 }).map(|name| name.as_text().to_string()).unwrap_or_default();
        let all = self.0.ask(side.either(Ask::Speakers, Ask::Microphones), &[])?;
        Ok(all.chunks_exact(LONG).filter_map(|one| {
            let (id, name) = (one[1].as_text(), one[2].as_text());
            // What speakers play can be recorded as well, and counts as a microphone for the server.
            let is_echo = side == Side::Microphones && one[8].as_number() != NOBODY;
            let loud = Loud::read(&one[6], one.get(7)).filter(|_| !is_echo)?;
            Some(Device { id: id.into(), name: if name.is_empty() { id.into() } else { name.into() }, in_use: id == used, loud })
        }).collect())
    }

    /// Has every program play through this device, or hear it, from now on.
    pub fn choose(&mut self, side: Side, id: &str) -> Result<()> {
        self.0.ask(side.either(Ask::UseSpeaker, Ask::UseMicrophone), &[Value::text(id)]).map(drop)
    }

    /// Everything that plays, or has just stopped.
    pub fn playing(&mut self) -> Result<Vec<Playing>> {
        const LONG: usize = 14;
        let all = self.0.ask(Ask::Programs, &[])?;
        Ok(all.chunks_exact(LONG).filter_map(|one| {
            let Value::About(about) = &one[13] else { return None };
            let said = |name: &str| about.iter().find(|(own, _)| own == name).map(|(_, value)| value.clone()).filter(|value| !value.is_empty());
            let program = said("application.process.binary").unwrap_or_default();
            let name = said("application.name").or_else(|| said("media.name")).or_else(|| Some(program.clone()).filter(|name| !name.is_empty()))?;
            Some(Playing { number: one[0].as_number(), name, program, loud: Loud::read(&one[7], one.get(12))? })
        }).collect())
    }

    pub fn set_playing(&mut self, one: &Playing, loud: &Loud) -> Result<()> {
        self.0.ask(Ask::SetProgram, &[Value::Number(one.number), Value::Volume(loud.channels.clone())]).map(drop)
    }

    /// Has the server say so whenever the speakers or the programs change.
    pub fn follow(&mut self) -> Result<()> {
        const SPEAKERS: u32 = 1;
        const PROGRAMS: u32 = 4;
        const SERVER: u32 = 128;
        self.0.ask(Ask::Follow, &[Value::Number(SPEAKERS | PROGRAMS | SERVER)]).map(drop)
    }

    /// Waits until something has changed. One change comes as a burst of messages.
    pub fn wait(&mut self) -> Result<()> {
        const LONG: Duration = Duration::from_secs(24 * 3600);
        const CALM: Duration = Duration::from_millis(15);
        while !matches!(self.0.next(LONG)?, Some(Message::Changed)) {}
        while self.0.next(CALM)?.is_some() {}
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_balance_stays_when_the_level_changes() {
        let loud = Loud { channels: vec![32_768, 16_384], is_muted: false };
        assert_eq!((loud.level(), loud.at(1.0).channels, loud.at(0.0).channels), (0.5, vec![65_536, 32_768], vec![0, 0]));
        assert_eq!(loud.at(0.0).at(0.25).channels, [16_384, 16_384], "silence has no balance");
    }

    /// Changes how loud the speakers are and puts it back.
    #[test]
    #[ignore = "talks to the real speakers"]
    fn a_change_is_heard_of() {
        let (mut own, mut other) = (Mixer::open().unwrap(), Mixer::open().unwrap());
        let before = own.loud(Side::Speakers).unwrap();
        other.follow().unwrap();
        own.set_loud(Side::Speakers, &Loud { is_muted: true, ..before.at(0.31) }).unwrap();
        other.wait().unwrap();
        let now = other.loud(Side::Speakers).unwrap();
        own.set_loud(Side::Speakers, &before).unwrap();
        println!("{before:?}, then {now:?}, and {:?} play", own.playing().unwrap());
        assert!((now.level() - 0.31).abs() < 0.01 && now.is_muted);
        assert_eq!(own.loud(Side::Speakers).unwrap(), before);
        let all = [Side::Speakers, Side::Microphones].map(|side| own.devices(side).unwrap());
        println!("{all:?}");
        assert_eq!(all[0].iter().filter(|one| one.in_use).count(), 1);
    }
}
