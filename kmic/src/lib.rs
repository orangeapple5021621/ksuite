//! Adds the soundboard's music to the microphone. This runs inside Windows' audio engine, which loads it by
//! itself (`effect`) or through Equalizer APO (`plugin`), so it stays small: the sound arrives finished through
//! shared memory, and nothing here may panic, wait or allocate while audio runs.

pub mod effect;
pub mod link;
pub mod plugin;
pub mod ring;
pub mod sinc;

/// One moment of stereo sound: left and right.
pub type Frame = [f32; 2];

/// Frames a second of everything the soundboard makes.
pub const RATE: f64 = 48_000.0;

/// The loudest sample that leaves the suite, a hair below full scale.
pub const CEILING: f32 = 0.97;

pub fn peak([left, right]: Frame) -> f32 {
    left.abs().max(right.abs())
}
