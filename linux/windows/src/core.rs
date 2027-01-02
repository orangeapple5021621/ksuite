//! Texts as Windows counts them, in units of 16 bits.

pub use crate::w;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(transparent)]
pub struct PCWSTR(pub *const u16);

impl PCWSTR {
    pub const fn null() -> Self {
        Self(std::ptr::null())
    }

    pub fn is_null(&self) -> bool {
        self.0.is_null()
    }

    /// # Safety
    /// It has to point to a text that ends with a zero, as what `w!` makes does.
    pub unsafe fn text(&self) -> String {
        let long = (0..).take_while(|i| *self.0.add(*i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(self.0, long))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
#[repr(transparent)]
pub struct BOOL(pub i32);

impl BOOL {
    pub fn as_bool(self) -> bool {
        self.0 != 0
    }
}

impl From<bool> for BOOL {
    fn from(on: bool) -> Self {
        Self(on as i32)
    }
}

/// A number for something that Windows knows by it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct GUID(pub u128);

impl GUID {
    pub const fn from_u128(number: u128) -> Self {
        Self(number)
    }
}

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// The next letter of `text` and where the one after it starts.
const fn letter(text: &[u8], at: usize) -> (u32, usize) {
    let first = text[at] as u32;
    let (mut value, more) = match first {
        0..=0x7F => return (first, at + 1),
        0xC0..=0xDF => (first & 0x1F, 1),
        0xE0..=0xEF => (first & 0x0F, 2),
        _ => (first & 0x07, 3),
    };
    let mut step = 1;
    while step <= more {
        value = value << 6 | (text[at + step] as u32 & 0x3F);
        step += 1;
    }
    (value, at + more + 1)
}

#[doc(hidden)]
pub const fn long(text: &str) -> usize {
    let (text, mut at, mut long) = (text.as_bytes(), 0, 0);
    while at < text.len() {
        let (value, next) = letter(text, at);
        long += if value > 0xFFFF { 2 } else { 1 };
        at = next;
    }
    long
}

#[doc(hidden)]
pub const fn units<const LONG: usize>(text: &str) -> [u16; LONG] {
    let (text, mut at, mut count, mut units) = (text.as_bytes(), 0, 0, [0; LONG]);
    while at < text.len() {
        let (value, next) = letter(text, at);
        if value > 0xFFFF {
            units[count] = (0xD800 + ((value - 0x10000) >> 10)) as u16;
            units[count + 1] = (0xDC00 + ((value - 0x10000) & 0x3FF)) as u16;
            count += 2;
        } else {
            units[count] = value as u16;
            count += 1;
        }
        at = next;
    }
    units
}

/// A text that ends with a zero, made while the program is built.
#[macro_export]
macro_rules! w {
    ($text:literal) => {{
        const LONG: usize = $crate::core::long($text) + 1;
        const UNITS: &[u16; LONG] = &$crate::core::units::<LONG>($text);
        $crate::core::PCWSTR(UNITS.as_ptr())
    }};
}

#[cfg(test)]
mod tests {
    #[test]
    fn texts_come_back_as_they_were() {
        assert_eq!(unsafe { crate::w!("plain, \u{DC}bung \u{4E2D} \u{1F600}").text() }, "plain, \u{DC}bung \u{4E2D} \u{1F600}");
        assert_eq!(unsafe { crate::w!("").text() }, "");
    }
}
