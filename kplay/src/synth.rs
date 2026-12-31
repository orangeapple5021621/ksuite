//! Plays songs that are only written down with the instruments that Windows has: short recordings, each for a few keys.

use crate::feed::Sound;
use crate::midi::{Moment, What};
use std::path::Path;
use std::time::Duration;

pub const RATE: usize = 44100;
/// Controls and envelopes move on after so many samples.
const STEP: usize = 64;
const VOICES: usize = 128;
/// The quietest there is, in decibels.
const SILENT: f32 = -96.0;
const DRUMS: u8 = 9;
/// How long the last note may take to fade.
const TAIL: f64 = 2.0;

/// All the instruments of a file.
pub struct Band {
    instruments: Vec<Instrument>,
    waves: Vec<Wave>,
}

struct Instrument {
    is_drum: bool,
    bank: u16,
    number: u8,
    regions: Vec<Region>,
}

struct Region {
    keys: (u8, u8),
    hard: (u8, u8),
    /// Of these only one sounds at a time, such as an open and a closed hi-hat.
    group: u16,
    wave: usize,
    /// Without it that of the recording counts.
    tuning: Option<Tuning>,
    shape: Option<Shape>,
}

struct Wave {
    rate: f32,
    samples: Vec<f32>,
    tuning: Tuning,
}

#[derive(Clone, Copy)]
struct Tuning {
    key: f32,
    /// In decibels.
    louder: f32,
    /// Where it begins, and how long it is.
    around: Option<(usize, usize)>,
}

/// How loud and how high a note is from its beginning to its end. Times are in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    attack: f32,
    decay: f32,
    /// How much faster it fades for each key further up, in octaves of time.
    decay_by_key: f32,
    /// In decibels.
    sustain: f32,
    release: f32,
    pan: f32,
    sway: Sway,
    slide: Slide,
}

/// How a note trembles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sway {
    /// How often in a second, and from when on.
    often: f32,
    after: f32,
    /// How far up and down in keys, by itself and with the wheel turned up.
    keys: f32,
    keys_by_wheel: f32,
    /// In decibels.
    loud: f32,
}

/// How a note comes from another height, or goes there.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slide {
    keys: f32,
    attack: f32,
    decay: f32,
    /// How much of it stays.
    sustain: f32,
    release: f32,
}

const PLAIN: Shape = Shape {
    attack: 0.0,
    decay: 0.0,
    decay_by_key: 0.0,
    sustain: 0.0,
    release: 0.02,
    pan: 0.0,
    sway: Sway { often: 5.0, after: 0.01, keys: 0.0, keys_by_wheel: 0.5, loud: 0.0 },
    slide: Slide { keys: 0.0, attack: 0.0, decay: 0.0, sustain: 1.0, release: 0.0 },
};

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|two| u16::from_le_bytes([two[0], two[1]]))
}

fn long(bytes: &[u8], at: usize) -> Option<u32> {
    bytes.get(at..at + 4).map(|four| u32::from_le_bytes([four[0], four[1], four[2], four[3]]))
}

/// The parts of a part. Lists go by the name that stands in them.
fn parts(mut bytes: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut all = Vec::new();
    while let (Some(name), Some(size)) = (bytes.get(..4), long(bytes, 4)) {
        let inside = &bytes[8..(8 + size as usize).min(bytes.len())];
        match name {
            b"LIST" | b"RIFF" if inside.len() >= 4 => all.push((&inside[..4], &inside[4..])),
            _ => all.push((name, inside)),
        }
        bytes = bytes.get(8 + (size as usize).next_multiple_of(2)..).unwrap_or_default();
    }
    all
}

fn part<'a>(all: &[(&[u8], &'a [u8])], name: &[u8]) -> Option<&'a [u8]> {
    all.iter().find(|(own, _)| *own == name).map(|(_, inside)| *inside)
}

impl Band {
    /// The one that comes with Windows.
    pub fn of_windows() -> Option<Self> {
        let root = std::env::var_os("windir")?;
        Self::read(&std::fs::read(Path::new(&root).join(r"System32\drivers\gm.dls")).ok()?)
    }

    fn read(bytes: &[u8]) -> Option<Self> {
        let whole = parts(bytes);
        let all = parts(part(&whole, b"DLS ")?);
        let pool = part(&all, b"wvpl")?;
        let places = part(&all, b"ptbl")?;
        let from = long(places, 0)? as usize;
        let count = (long(places, 4)? as usize).min(places.len() / 4);
        let waves = (0..count).map(|at| {
            let place = long(places, from + at * 4)? as usize;
            let (_, wave) = parts(pool.get(place..)?).into_iter().next()?;
            Wave::read(wave)
        });
        let waves: Vec<Wave> = waves.map(|wave| wave.unwrap_or(Wave { rate: RATE as f32, samples: Vec::new(), tuning: Tuning { key: 60.0, louder: 0.0, around: None } })).collect();
        let instruments: Vec<Instrument> = parts(part(&all, b"lins")?).into_iter().filter(|(name, _)| *name == b"ins ").filter_map(|(_, told)| Instrument::read(told)).collect();
        (!instruments.is_empty() && !waves.is_empty()).then_some(Self { instruments, waves })
    }

    /// What is asked for, or what is closest to it.
    fn instrument(&self, is_drum: bool, bank: u16, number: u8) -> Option<&Instrument> {
        let find = |bank: u16, number: u8| self.instruments.iter().find(|own| own.is_drum == is_drum && own.bank == bank && own.number == number);
        find(bank, number).or_else(|| find(0, number)).or_else(|| find(0, 0))
    }
}

impl Instrument {
    fn read(told: &[u8]) -> Option<Self> {
        let all = parts(told);
        let head = part(&all, b"insh")?;
        let (bank, number) = (long(head, 4)?, long(head, 8)?);
        let shape = part(&all, b"lart").and_then(Shape::read);
        let regions = parts(part(&all, b"lrgn")?).into_iter().filter(|(name, _)| name.starts_with(b"rgn")).filter_map(|(_, told)| Region::read(told, shape)).collect();
        Some(Self { is_drum: bank >> 31 == 1, bank: (bank >> 1 & 0x3F80 | bank & 0x7F) as u16, number: number as u8, regions })
    }
}

impl Region {
    fn read(told: &[u8], shape: Option<Shape>) -> Option<Self> {
        let all = parts(told);
        let head = part(&all, b"rgnh")?;
        let edge = |at: usize| short(head, at).map(|edge| edge.min(127) as u8);
        Some(Self {
            keys: (edge(0)?, edge(2)?),
            hard: (edge(4)?, edge(6)?),
            group: short(head, 10)?,
            wave: long(part(&all, b"wlnk")?, 8)? as usize,
            tuning: part(&all, b"wsmp").and_then(Tuning::read),
            shape: part(&all, b"lart").and_then(Shape::read).or(shape),
        })
    }
}

impl Tuning {
    fn read(told: &[u8]) -> Option<Self> {
        let size = long(told, 0)? as usize;
        let louder = long(told, 8)? as i32 as f32 / 655_360.0;
        let around = (long(told, 16)? > 0).then(|| Some((long(told, size + 8)? as usize, long(told, size + 12)? as usize))).flatten();
        // The recording is as high as this key, a little more or less.
        let key = short(told, 4)? as f32 - short(told, 6)? as i16 as f32 / 100.0;
        Some(Self { key, louder: louder.clamp(SILENT, 24.0), around: around.filter(|(_, count)| *count > 0) })
    }
}

impl Wave {
    fn read(told: &[u8]) -> Option<Self> {
        let all = parts(told);
        let (about, data) = (part(&all, b"fmt ")?, part(&all, b"data")?);
        let samples: Vec<f32> = match short(about, 14)? {
            8 => data.iter().map(|byte| (*byte as f32 - 128.0) / 128.0).collect(),
            16 => data.chunks_exact(2).map(|two| i16::from_le_bytes([two[0], two[1]]) as f32 / 32768.0).collect(),
            _ => return None,
        };
        let mut tuning = part(&all, b"wsmp").and_then(Tuning::read).unwrap_or(Tuning { key: 60.0, louder: 0.0, around: None });
        tuning.around = tuning.around.filter(|(from, count)| from + count <= samples.len());
        Some(Self { rate: long(about, 4)? as f32, samples, tuning })
    }
}

impl Shape {
    fn read(lists: &[u8]) -> Option<Self> {
        let all = parts(lists);
        let told = part(&all, b"art1").or(part(&all, b"art2"))?;
        let (from, count) = (long(told, 0)? as usize, long(told, 4)? as usize);
        let mut shape = PLAIN;
        let seconds = |scale: i32| if scale == i32::MIN { 0.0 } else { (scale as f32 / 65536.0 / 1200.0).clamp(-20.0, 6.0).exp2() };
        for order in told.get(from..)?.chunks_exact(12).take(count) {
            let (source, by, goal, scale) = (short(order, 0)?, short(order, 2)?, short(order, 4)?, long(order, 8)? as i32);
            let keys = scale as f32 / 65536.0 / 100.0;
            match (source, goal) {
                (1, 3) if by == 0 => shape.sway.keys = keys,
                (1, 3) => shape.sway.keys_by_wheel = keys,
                (1, 1) => shape.sway.loud = scale as f32 / 655_360.0,
                // As high as a tone, of which key 69 swings 440 times.
                (0, 0x104) => shape.sway.often = (440.0 * ((keys - 69.0) / 12.0).exp2()).clamp(0.01, 40.0),
                (0, 0x105) => shape.sway.after = seconds(scale),
                (5, 3) => shape.slide.keys = keys,
                (0, 0x30A) => shape.slide.attack = seconds(scale),
                (0, 0x30B) => shape.slide.decay = seconds(scale),
                (0, 0x30D) => shape.slide.release = seconds(scale),
                (0, 0x30E) => shape.slide.sustain = (scale as f32 / 65536.0 / 1000.0).clamp(0.0, 1.0),
                (0, 0x206) => shape.attack = seconds(scale),
                (0, 0x207) => shape.decay = seconds(scale),
                (3, 0x207) => shape.decay_by_key = scale as f32 / 65536.0 / 1200.0,
                (0, 0x209) => shape.release = seconds(scale),
                // In thousandths of all there is between loud and silent.
                (0, 0x20A) => shape.sustain = SILENT * (1.0 - (scale as f32 / 65536.0 / 1000.0).clamp(0.0, 1.0)),
                (0, 4) => shape.pan = (scale as f32 / 65536.0 / 500.0).clamp(-1.0, 1.0),
                _ => {}
            }
        }
        Some(shape)
    }
}

#[derive(Clone, Copy)]
struct Channel {
    bank: u16,
    number: u8,
    volume: u8,
    expression: u8,
    pan: u8,
    /// In keys.
    bend: f32,
    reach: f32,
    wheel: u8,
    has_pedal: bool,
    /// Which of the rarer settings the next number is for.
    asked: (u8, u8),
}

const QUIET: Channel = Channel { bank: 0, number: 0, volume: 100, expression: 127, pan: 64, bend: 0.0, reach: 2.0, wheel: 0, has_pedal: false, asked: (127, 127) };

struct Voice {
    channel: u8,
    key: u8,
    group: u16,
    wave: usize,
    around: Option<(usize, usize)>,
    /// Where in the recording it is, and how far it goes with each sample as long as nothing bends.
    at: f64,
    pace: f64,
    loud: f32,
    pan: f32,
    shape: Shape,
    decay: f32,
    age: f32,
    /// How loud the envelope is, in decibels.
    level: f32,
    /// How much of the slide there is.
    slid: f32,
    is_up: bool,
    /// Its key is up, but the pedal still holds it.
    is_held: bool,
    /// How loud it was at last on each side, so that changes do not click.
    before: Option<(f32, f32)>,
}

pub struct Synth {
    band: Band,
    song: Vec<Moment>,
    next: usize,
    /// In samples.
    now: u64,
    channels: [Channel; 16],
    voices: Vec<Voice>,
    /// How much has to be taken back so that nothing is cut off.
    limit: f32,
}

/// Loudness in this trade goes with the square of a setting. In decibels.
fn squared(setting: u8) -> f32 {
    if setting == 0 { SILENT } else { 40.0 * (setting as f32 / 127.0).log10() }
}

fn times(decibels: f32) -> f32 {
    if decibels <= SILENT { 0.0 } else { 10f32.powf(decibels / 20.0) }
}

impl Synth {
    pub fn new(band: Band, song: Vec<Moment>) -> Self {
        Self { band, song, next: 0, now: 0, channels: [QUIET; 16], voices: Vec::new(), limit: 1.0 }
    }

    fn happen(&mut self, moment: Moment, is_heard: bool) {
        let number = moment.channel;
        let channel = &mut self.channels[number as usize & 15];
        match moment.what {
            What::Instrument(program) => channel.number = program,
            What::Bend(by) => channel.bend = by,
            What::Key(key, 0) => {
                let has_pedal = channel.has_pedal;
                for voice in self.voices.iter_mut().filter(|voice| voice.channel == number && voice.key == key && !voice.is_up) {
                    (voice.is_held, voice.is_up) = (has_pedal, !has_pedal);
                }
            }
            What::Key(key, hard) if is_heard => _ = self.strike(number, key, hard),
            What::Key(..) => {}
            What::Control(what, value) => match what {
                0 => channel.bank = channel.bank & 0x7F | (value as u16) << 7,
                32 => channel.bank = channel.bank & 0x3F80 | value as u16,
                1 => channel.wheel = value,
                7 => channel.volume = value,
                10 => channel.pan = value,
                11 => channel.expression = value,
                64 => {
                    channel.has_pedal = value >= 64;
                    if value < 64 {
                        self.voices.iter_mut().filter(|voice| voice.channel == number && voice.is_held).for_each(|voice| voice.is_up = true);
                    }
                }
                98 | 99 => channel.asked = (127, 127),
                100 => channel.asked.1 = value,
                101 => channel.asked.0 = value,
                6 if channel.asked == (0, 0) => channel.reach = value as f32,
                120 => self.voices.retain(|voice| voice.channel != number),
                121 => *channel = Channel { bank: channel.bank, number: channel.number, volume: channel.volume, pan: channel.pan, ..QUIET },
                123..=127 => self.voices.iter_mut().filter(|voice| voice.channel == number).for_each(|voice| voice.is_up = true),
                _ => {}
            },
        }
    }

    fn strike(&mut self, number: u8, key: u8, hard: u8) -> Option<()> {
        let channel = &self.channels[number as usize & 15];
        let instrument = self.band.instrument(number == DRUMS, if number == DRUMS { 0 } else { channel.bank }, channel.number)?;
        let has = |edges: (u8, u8), own: u8| (edges.0..=edges.1).contains(&own);
        let region = instrument.regions.iter().find(|region| has(region.keys, key) && has(region.hard, hard))?;
        let wave = self.band.waves.get(region.wave).filter(|wave| !wave.samples.is_empty())?;
        let mut tuning = region.tuning.unwrap_or(wave.tuning);
        tuning.around = tuning.around.filter(|(from, count)| from + count <= wave.samples.len());
        let shape = region.shape.unwrap_or(PLAIN);
        let voice = Voice {
            channel: number,
            key,
            group: region.group,
            wave: region.wave,
            around: tuning.around,
            at: 0.0,
            pace: ((key as f64 - tuning.key as f64) / 12.0).exp2() * wave.rate as f64 / RATE as f64,
            loud: squared(hard) + tuning.louder,
            pan: shape.pan,
            shape,
            decay: shape.decay * (shape.decay_by_key * key as f32 / 128.0).exp2(),
            age: 0.0,
            level: if shape.attack > 0.0 { SILENT } else { 0.0 },
            slid: if shape.slide.attack > 0.0 { 0.0 } else { 1.0 },
            is_up: false,
            is_held: false,
            before: None,
        };
        for other in self.voices.iter_mut().filter(|other| other.channel == number && !other.is_up) {
            // The same key again, or another of a group, ends what sounds.
            if other.key == key || voice.group != 0 && other.group == voice.group {
                other.is_up = true;
                other.shape.release = other.shape.release.min(0.15);
            }
        }
        if self.voices.len() >= VOICES {
            let quietest = (0..self.voices.len()).min_by(|a, b| self.voices[*a].level.total_cmp(&self.voices[*b].level))?;
            self.voices.swap_remove(quietest);
        }
        self.voices.push(voice);
        Some(())
    }

    /// Adds the next samples of every voice.
    fn mix(&mut self, out: &mut [[f32; 2]]) {
        let seconds = out.len() as f32 / RATE as f32;
        let (channels, waves) = (&self.channels, &self.band.waves);
        self.voices.retain_mut(|voice| {
            let channel = &channels[voice.channel as usize & 15];
            voice.shape(seconds);
            if voice.level <= SILENT && voice.age > voice.shape.attack {
                return false;
            }
            let sway = voice.shape.sway;
            let swing = ((voice.age - sway.after).max(0.0) * sway.often * std::f32::consts::TAU).sin();
            let keys = channel.bend * channel.reach + voice.shape.slide.keys * voice.slid + swing * (sway.keys + sway.keys_by_wheel * channel.wheel as f32 / 127.0);
            let pace = voice.pace * (keys as f64 / 12.0).exp2();
            let loud = times(voice.loud + voice.level + swing * sway.loud + squared(channel.volume) + squared(channel.expression));
            let turn = ((channel.pan as f32 - 64.0) / 63.0 + voice.pan).clamp(-1.0, 1.0) * 0.25 + 0.25;
            let (right, left) = (turn * std::f32::consts::PI).sin_cos();
            let goal = (loud * left, loud * right);
            let begins = voice.before.replace(goal).unwrap_or(if voice.shape.attack > 0.0 { (0.0, 0.0) } else { goal });
            voice.sound(&waves[voice.wave].samples, pace, begins, goal, out)
        });
    }
}

impl Voice {
    /// Moves on how loud and how high it is.
    fn shape(&mut self, seconds: f32) {
        self.age += seconds;
        let slide = self.shape.slide;
        let part = |time: f32| if time > 0.001 { seconds / time } else { 1.0 };
        self.slid = if self.is_up {
            (self.slid - part(slide.release)).max(0.0)
        } else if self.age < slide.attack {
            self.age / slide.attack
        } else {
            (self.slid.max(if self.age - seconds < slide.attack { 1.0 } else { 0.0 }) - part(slide.decay)).max(slide.sustain)
        };
        let fade = |time: f32| if time > 0.001 { SILENT * seconds / time } else { SILENT };
        if self.is_up {
            self.level += fade(self.shape.release);
        } else if self.age < self.shape.attack {
            self.level = (20.0 * (self.age / self.shape.attack).log10()).max(SILENT);
        } else {
            let from = if self.age - seconds < self.shape.attack { 0.0 } else { self.level };
            self.level = if from > self.shape.sustain { (from + fade(self.decay)).max(self.shape.sustain) } else { from };
        }
        self.level = self.level.max(SILENT);
    }

    /// Returns whether anything of it is left.
    fn sound(&mut self, samples: &[f32], pace: f64, from: (f32, f32), to: (f32, f32), out: &mut [[f32; 2]]) -> bool {
        let end = self.around.map_or(samples.len(), |(from, count)| from + count);
        let count = out.len() as f32;
        for (step, out) in out.iter_mut().enumerate() {
            if self.at as usize >= end {
                let Some((_, long)) = self.around else { return false };
                while self.at as usize >= end {
                    self.at -= long as f64;
                }
            }
            let (at, part) = (self.at as usize, self.at.fract() as f32);
            let sample = |by: usize| {
                let at = at + by;
                let at = if at > end { self.around.map_or(end, |(_, long)| at - long) } else { at };
                // One further back than asked, so that there is no place before the first.
                samples.get(at.wrapping_sub(1)).copied().unwrap_or(0.0)
            };
            // A curve through the four samples around the place.
            let (a, b, c, d) = (sample(0), sample(1), sample(2), sample(3));
            let sound = b + 0.5 * part * (c - a + part * (2.0 * a - 5.0 * b + 4.0 * c - d + part * (3.0 * (b - c) + d - a)));
            let share = step as f32 / count;
            out[0] += sound * (from.0 + (to.0 - from.0) * share);
            out[1] += sound * (from.1 + (to.1 - from.1) * share);
            self.at += pace;
        }
        true
    }
}

impl Sound for Synth {
    fn length(&self) -> Duration {
        Duration::from_secs_f64(self.song.last().map_or(0.0, |last| last.at) + TAIL)
    }

    fn go(&mut self, to: Duration) {
        self.voices.clear();
        self.channels = [QUIET; 16];
        self.now = (to.as_secs_f64() * RATE as f64) as u64;
        self.next = self.song.partition_point(|moment| moment.at < to.as_secs_f64());
        for at in 0..self.next {
            self.happen(self.song[at], false);
        }
    }

    fn read(&mut self, out: &mut [[i16; 2]]) -> usize {
        // Quieter than each alone, as many sound together.
        const SHARE: f32 = 0.55;
        let left = (self.length().as_secs_f64() * RATE as f64) as u64;
        let count = out.len().min(left.saturating_sub(self.now) as usize);
        for out in out[..count].chunks_mut(STEP) {
            let now = self.now as f64 / RATE as f64;
            while let Some(moment) = self.song.get(self.next).filter(|moment| moment.at <= now).copied() {
                self.happen(moment, true);
                self.next += 1;
            }
            let mut mixed = [[0.0f32; 2]; STEP];
            let mixed = &mut mixed[..out.len()];
            self.mix(mixed);
            let loudest = mixed.iter().flatten().fold(0.0f32, |most, sample| most.max(sample.abs())) * SHARE;
            self.limit = if loudest * self.limit > 0.98 { 0.98 / loudest } else { (self.limit * 1.0008).min(1.0) };
            let share = SHARE * self.limit * 32767.0;
            out.iter_mut().zip(mixed.iter()).for_each(|(out, sample)| *out = sample.map(|sample| (sample * share) as i16));
            self.now += out.len() as u64;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi;

    fn play(song: Vec<Moment>) -> Option<Vec<[i16; 2]>> {
        let mut synth = Synth::new(Band::of_windows()?, song);
        let mut out = vec![[0; 2]; (synth.length().as_secs_f64() * RATE as f64) as usize];
        assert_eq!(synth.read(&mut out), out.len());
        Some(out)
    }

    fn loud(out: &[[i16; 2]]) -> f64 {
        (out.iter().map(|sample| (sample[0] as f64).powi(2)).sum::<f64>() / out.len() as f64).sqrt()
    }

    #[test]
    fn a_note_has_its_height_and_ends() {
        let at = |at: f64, what: What| Moment { at, channel: 0, what };
        // A flute, because its tone is almost a pure one.
        let song = vec![at(0.0, What::Instrument(73)), at(0.1, What::Key(69, 110)), at(2.0, What::Key(69, 0))];
        let Some(out) = play(song) else { return };
        let part = &out[RATE..RATE + RATE / 2];
        let mean = |lag: usize| part[..RATE / 4].iter().zip(&part[lag..]).map(|(a, b)| a[0] as f64 * b[0] as f64).sum::<f64>();
        let period = (60..160).max_by(|a, b| mean(*a).total_cmp(&mean(*b))).unwrap();
        assert!((99..=101).contains(&period), "{period}");
        assert!(loud(&out[..RATE / 12]) == 0.0 && loud(part) > 300.0 && loud(&out[RATE * 7 / 2..]) < 3.0);
    }

    #[test]
    fn it_goes_where_it_is_sent() {
        let at = |at: f64, what: What| Moment { at, channel: 0, what };
        let song = vec![at(0.0, What::Control(7, 0)), at(1.0, What::Key(60, 100)), at(2.0, What::Control(7, 100)), at(3.0, What::Key(64, 100))];
        let Some(band) = Band::of_windows() else { return };
        let mut synth = Synth::new(band, song);
        synth.go(Duration::from_secs_f64(2.5));
        assert_eq!((synth.next, synth.voices.len(), synth.channels[0].volume), (3, 0, 100));
        let mut out = vec![[0; 2]; RATE];
        synth.read(&mut out);
        assert!(loud(&out[..RATE / 4]) == 0.0 && loud(&out[RATE / 2 + 2000..]) > 100.0);
        synth.go(Duration::from_secs(60));
        assert_eq!(synth.read(&mut out), 0);
    }

    /// `MID=file OUT=file cargo test --release -p kplay -- --ignored --nocapture written`
    #[test]
    #[ignore]
    fn a_song_is_written() {
        let bytes = std::fs::read(std::env::var("MID").unwrap()).unwrap();
        let start = std::time::Instant::now();
        let out = play(midi::read(&bytes).unwrap()).unwrap();
        let loudest = out.iter().flatten().map(|sample| sample.unsigned_abs()).max().unwrap();
        println!("{:.1} s of music in {:.2} s, loudest {loudest}, on average {:.0}", out.len() as f64 / RATE as f64, start.elapsed().as_secs_f64(), loud(&out));
        let samples: Vec<u8> = out.iter().flatten().flat_map(|sample| sample.to_le_bytes()).collect();
        let head = [&b"RIFF"[..], &(samples.len() as u32 + 36).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes(), &1u16.to_le_bytes(), &2u16.to_le_bytes(), &(RATE as u32).to_le_bytes(), &(RATE as u32 * 4).to_le_bytes(), &4u16.to_le_bytes(), &16u16.to_le_bytes(), b"data", &(samples.len() as u32).to_le_bytes()].concat();
        std::fs::write(std::env::var("OUT").unwrap(), [head, samples].concat()).unwrap();
    }
}
