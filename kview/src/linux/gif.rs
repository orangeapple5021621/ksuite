//! Frames of a GIF.

use kit::pictures::Reel;
use kpaint::files::Found;

pub struct Gif(Reel);

impl Gif {
    /// None if there is nothing that moves.
    pub fn open(bytes: Vec<u8>) -> Option<Self> {
        Reel::open(bytes).map(Self)
    }

    /// The next frame as it is seen, from the start again after the last one.
    pub fn next(&mut self) -> Option<(Found, u32)> {
        self.0.next().map(|(flat, ms)| (flat.into(), ms))
    }
}
