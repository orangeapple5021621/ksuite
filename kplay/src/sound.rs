//! Sound that is made or unpacked here.

use std::time::Duration;

/// Moments per second.
pub const RATE: usize = 44100;

/// Something that makes its samples itself, for both ears.
pub trait Sound: Send {
    fn length(&self) -> Duration;
    fn go(&mut self, to: Duration);
    /// Fills in the next samples and returns how many there were. None are left at 0.
    fn read(&mut self, out: &mut [[i16; 2]]) -> usize;
}
