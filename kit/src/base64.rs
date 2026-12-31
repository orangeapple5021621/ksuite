//! Bytes written with 64 letters.

const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// `for_addresses` leaves out what has a meaning in an address, and the filling at the end.
pub fn write(bytes: &[u8], for_addresses: bool) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for part in bytes.chunks(3) {
        let whole = part.iter().fold(0u32, |whole, b| whole << 8 | *b as u32) << (8 * (3 - part.len()));
        (0..=part.len()).for_each(|i| text.push(LETTERS[(whole >> (18 - 6 * i) & 63) as usize] as char));
        (part.len()..3).filter(|_| !for_addresses).for_each(|_| text.push('='));
    }
    if for_addresses { text.replace('+', "-").replace('/', "_") } else { text }
}

/// Reads both ways of writing it.
pub fn read(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(text.len() / 4 * 3);
    let (mut whole, mut bits) = (0u32, 0);
    for letter in text.bytes().filter(|letter| *letter != b'=') {
        let letter = match letter {
            b'-' => b'+',
            b'_' => b'/',
            letter => letter,
        };
        whole = whole << 6 | LETTERS.iter().position(|known| *known == letter)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((whole >> bits) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_come_back() {
        for text in ["", "a", "ab", "abc", "any carnal pleas\u{fc}re"] {
            [false, true].into_iter().for_each(|way| assert_eq!(read(&write(text.as_bytes(), way)).unwrap(), text.as_bytes()));
        }
        assert_eq!(write(b"any carnal pleas", false), "YW55IGNhcm5hbCBwbGVhcw==");
        assert_eq!(write(&[0xFB, 0xFF], true), "-_8");
        assert_eq!(read("-_8").unwrap(), [0xFB, 0xFF]);
        assert!(read("a b").is_none());
    }
}
