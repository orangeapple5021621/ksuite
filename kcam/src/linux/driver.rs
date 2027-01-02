//! What the kernel has to say about cameras, in its own words: Video4Linux.

use rustix::fd::AsFd;
use rustix::io::Result;
use rustix::ioctl::{ioctl, opcode, Setter, Updater};

/// Pictures come in, one after the other.
const CAPTURE: u32 = 1;
/// The memory for them belongs to the driver.
const MAPPED: u32 = 1;
const GROUP: u8 = b'V';

/// The numbers of the kernel lie as its header files have them, so these must neither change their order nor their size.
macro_rules! told {
    ($($(#[$about:meta])* $name:ident $size:literal $(align $align:literal)? { $($field:ident: $kind:ty,)* })*) => {$(
        $(#[$about])*
        #[repr(C $(, align($align))?)]
        #[derive(Clone, Copy)]
        pub struct $name { $(pub $field: $kind,)* }

        const _: () = assert!(size_of::<$name>() == $size);

        impl $name {
            pub fn empty() -> Self {
                // Nothing but numbers, for which nought is always right.
                unsafe { std::mem::zeroed() }
            }
        }
    )*};
}

told! {
    Abilities 104 { driver: [u8; 16], card: [u8; 32], bus: [u8; 32], version: u32, all: u32, own: u32, rest: [u32; 3], }
    /// A way in which the camera can send pictures.
    Kind 64 { at: u32, stream: u32, flags: u32, about: [u8; 32], code: [u8; 4], rest: [u32; 4], }
    Sizes 44 { at: u32, code: [u8; 4], how: u32, parts: [u32; 6], rest: [u32; 2], }
    Speeds 52 { at: u32, code: [u8; 4], w: u32, h: u32, how: u32, parts: [u32; 6], rest: [u32; 2], }
    Format 208 align 8 { stream: u32, gap: u32, w: u32, h: u32, code: [u8; 4], field: u32, pitch: u32, size: u32, colours: u32, private: u32, flags: u32, matrix: u32, range: u32, curve: u32, rest: [u32; 38], }
    Pace 204 { stream: u32, ability: u32, mode: u32, seconds: u32, pictures: u32, extended: u32, buffers: u32, rest: [u32; 44], }
    Request 20 { count: u32, stream: u32, memory: u32, abilities: u32, flags: u32, }
    Buffer 88 align 8 { at: u32, stream: u32, used: u32, flags: u32, field: u32, gap: u32, time: [i64; 2], code: [u32; 4], number: u32, memory: u32, place: u64, long: u32, rest: u32, asked: u32, end: u32, }
}

impl Abilities {
    pub fn of(camera: impl AsFd) -> Result<Self> {
        let mut told = Self::empty();
        unsafe { ioctl(camera, Updater::<{ opcode::read::<Abilities>(GROUP, 0) }, _>::new(&mut told)) }?;
        Ok(told)
    }

    /// Some devices only send words about pictures, and others take pictures in.
    pub fn sends_pictures(&self) -> bool {
        const TELLS_OWN: u32 = 0x8000_0000;
        const STREAMS: u32 = 0x0400_0000;
        let able = if self.all & TELLS_OWN != 0 { self.own } else { self.all };
        able & CAPTURE != 0 && able & STREAMS != 0
    }
}

/// How many entries of a list are looked at, should a driver never end it.
const MOST: u32 = 256;

pub fn kinds(camera: impl AsFd) -> Vec<[u8; 4]> {
    let one = |at| {
        let mut told = Kind { at, stream: CAPTURE, ..Kind::empty() };
        unsafe { ioctl(&camera, Updater::<{ opcode::read_write::<Kind>(GROUP, 2) }, _>::new(&mut told)) }.ok().map(|()| told.code)
    };
    (0..MOST).map_while(one).collect()
}

/// Those that are listed one by one.
const SINGLE: u32 = 1;

/// The sizes that pictures of a kind can have. Devices that take any only show theirs in the one that they have now.
pub fn sizes(camera: impl AsFd, code: [u8; 4]) -> Vec<(u32, u32)> {
    let one = |at| {
        let mut told = Sizes { at, code, ..Sizes::empty() };
        unsafe { ioctl(&camera, Updater::<{ opcode::read_write::<Sizes>(GROUP, 74) }, _>::new(&mut told)) }.ok().map(|()| told)
    };
    match one(0) {
        Some(first) if first.how == SINGLE => std::iter::once(first).chain((1..MOST).map_while(one)).map(|told| (told.parts[0], told.parts[1])).collect(),
        Some(_) => format(&camera).into_iter().map(|format| (format.w, format.h)).collect(),
        None => Vec::new(),
    }
}

/// The shortest time between two pictures, as a fraction of a second.
pub fn speed(camera: impl AsFd, code: [u8; 4], (w, h): (u32, u32)) -> Option<(u32, u32)> {
    let one = |at| {
        let mut told = Speeds { at, code, w, h, ..Speeds::empty() };
        unsafe { ioctl(&camera, Updater::<{ opcode::read_write::<Speeds>(GROUP, 75) }, _>::new(&mut told)) }.ok().map(|()| told)
    };
    let first = one(0)?;
    let listed = (1..MOST).map_while(|at| (first.how == SINGLE).then(|| one(at))?);
    let all = std::iter::once(first).chain(listed).map(|told| (told.parts[0], told.parts[1]));
    all.filter(|(seconds, pictures)| *seconds > 0 && *pictures > 0).min_by(|a, b| (a.0 as u64 * b.1 as u64).cmp(&(b.0 as u64 * a.1 as u64)))
}

/// How it sends pictures now.
pub fn format(camera: impl AsFd) -> Result<Format> {
    let mut told = Format { stream: CAPTURE, ..Format::empty() };
    unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Format>(GROUP, 4) }, _>::new(&mut told)) }?;
    Ok(told)
}

/// Asks for pictures of a kind. The camera may answer with others.
pub fn set_format(camera: impl AsFd, code: [u8; 4], (w, h): (u32, u32)) -> Result<Format> {
    /// Whole pictures, not every second line in turn.
    const WHOLE: u32 = 1;
    let mut told = Format { stream: CAPTURE, w, h, code, field: WHOLE, ..Format::empty() };
    unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Format>(GROUP, 5) }, _>::new(&mut told)) }?;
    Ok(told)
}

pub fn set_speed(camera: impl AsFd, (seconds, pictures): (u32, u32)) -> Result<()> {
    let mut told = Pace { stream: CAPTURE, seconds, pictures, ..Pace::empty() };
    unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Pace>(GROUP, 22) }, _>::new(&mut told)) }
}

/// Has the driver make room for so many pictures, or for none. Returns how many there are.
pub fn room(camera: impl AsFd, count: u32) -> Result<u32> {
    let mut told = Request { count, stream: CAPTURE, memory: MAPPED, ..Request::empty() };
    unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Request>(GROUP, 8) }, _>::new(&mut told)) }?;
    Ok(told.count)
}

impl Buffer {
    const IS_DAMAGED: u32 = 0x40;

    fn at(at: u32) -> Self {
        Self { at, stream: CAPTURE, memory: MAPPED, ..Self::empty() }
    }

    /// Where the memory for a picture lies, and how long it is.
    pub fn place(camera: impl AsFd, at: u32) -> Result<(u64, usize)> {
        let mut told = Self::at(at);
        unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Buffer>(GROUP, 9) }, _>::new(&mut told)) }?;
        // Only the lower half is used, whatever is in the other one.
        Ok((told.place & 0xFFFF_FFFF, told.long as usize))
    }

    /// Lets the camera fill it.
    pub fn give(camera: impl AsFd, at: u32) -> Result<()> {
        let mut told = Self::at(at);
        unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Buffer>(GROUP, 15) }, _>::new(&mut told)) }
    }

    /// Takes one that is filled.
    pub fn take(camera: impl AsFd) -> Result<Self> {
        let mut told = Self::at(0);
        unsafe { ioctl(camera, Updater::<{ opcode::read_write::<Buffer>(GROUP, 17) }, _>::new(&mut told)) }?;
        Ok(told)
    }

    pub fn is_whole(&self) -> bool {
        self.flags & Self::IS_DAMAGED == 0 && self.used > 0
    }
}

pub fn turn(camera: impl AsFd, on: bool) -> Result<()> {
    const ON: u32 = opcode::write::<u32>(GROUP, 18) as u32;
    const OFF: u32 = opcode::write::<u32>(GROUP, 19) as u32;
    unsafe {
        if on {
            ioctl(camera, Setter::<{ ON as _ }, u32>::new(CAPTURE))
        } else {
            ioctl(camera, Setter::<{ OFF as _ }, u32>::new(CAPTURE))
        }
    }
}
