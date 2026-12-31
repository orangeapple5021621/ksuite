//! Makes QR codes, as small ones as an address needs: up to 106 letters, with the lowest protection, since a screen
//! has no scratches.

/// How many bytes of words and of protection a code of each size holds.
const SIZES: [(usize, usize); 5] = [(19, 7), (34, 10), (55, 15), (80, 20), (108, 26)];

pub struct Code {
    pub side: usize,
    /// Row by row, true for dark.
    dots: Vec<bool>,
    /// The parts that every code has, which no mask changes.
    is_fixed: Vec<bool>,
}

impl Code {
    pub fn of(text: &str) -> Option<Self> {
        // A sign for bytes, their number, and the end need three bytes at most.
        let size = SIZES.iter().position(|(room, _)| text.len() + 2 <= *room)?;
        let (room, guard) = SIZES[size];
        let mut words = packed(text.as_bytes(), room);
        words.extend(protection(&words, guard));
        let plain = Self::drawn(size + 1, &words);
        (0..8).map(|mask| plain.masked(mask)).min_by_key(Self::ugliness)
    }

    pub fn is_dark(&self, x: usize, y: usize) -> bool {
        self.dots[y * self.side + x]
    }

    fn fix(&mut self, x: usize, y: usize, is_dark: bool) {
        let at = y * self.side + x;
        (self.dots[at], self.is_fixed[at]) = (is_dark, true);
    }

    fn drawn(version: usize, words: &[u8]) -> Self {
        let side = 17 + version * 4;
        let mut code = Self { side, dots: vec![false; side * side], is_fixed: vec![false; side * side] };
        for i in 0..side {
            code.fix(6, i, i % 2 == 0);
            code.fix(i, 6, i % 2 == 0);
        }
        for (left, top) in [(0, 0), (side - 7, 0), (0, side - 7)] {
            code.ring(left as i32 + 3, top as i32 + 3, 4, &[true, true, false, true, false]);
        }
        if version > 1 {
            code.ring(side as i32 - 7, side as i32 - 7, 2, &[true, false, true]);
        }
        code.sign(0);
        let bits = words.iter().flat_map(|word| (0..8).rev().map(move |bit| word >> bit & 1 == 1));
        let places: Vec<usize> = code.way().collect();
        for (at, bit) in places.into_iter().zip(bits) {
            code.dots[at] = bit;
        }
        code
    }

    /// Squares inside each other around a point, with a colour for each distance.
    fn ring(&mut self, x: i32, y: i32, reach: i32, colors: &[bool]) {
        for (dx, dy) in (-reach..=reach).flat_map(|dy| (-reach..=reach).map(move |dx| (dx, dy))) {
            let (x, y) = (x + dx, y + dy);
            if (0..self.side as i32).contains(&x) && (0..self.side as i32).contains(&y) {
                self.fix(x as usize, y as usize, colors[dx.abs().max(dy.abs()) as usize]);
            }
        }
    }

    /// The free places in the order in which they are filled: in pairs of columns from the right, up and down.
    fn way(&self) -> impl Iterator<Item = usize> + '_ {
        let columns = (1..self.side).rev().step_by(2).map(|right| if right <= 6 { right - 1 } else { right });
        columns.enumerate().flat_map(move |(i, right)| {
            (0..self.side).flat_map(move |step| {
                let y = if i % 2 == 0 { self.side - 1 - step } else { step };
                [y * self.side + right, y * self.side + right - 1]
            })
        }).filter(|at| !self.is_fixed[*at])
    }

    /// Which mask was used, twice, so that a reader finds it.
    fn sign(&mut self, mask: usize) {
        const LOW: usize = 1;
        let data = LOW << 3 | mask;
        let rest = (0..10).fold(data, |rest, _| rest << 1 ^ (rest >> 9) * 0x537);
        let bits = (data << 10 | rest) ^ 0x5412;
        let (side, bit) = (self.side, |i: usize| bits >> i & 1 == 1);
        for i in 0..15 {
            let (x, y) = match i {
                0..=5 => (8, i),
                6 | 7 => (8, i + 1),
                8 => (7, 8),
                _ => (14 - i, 8),
            };
            self.fix(x, y, bit(i));
            let (x, y) = if i < 8 { (side - 1 - i, 8) } else { (8, side - 15 + i) };
            self.fix(x, y, bit(i));
        }
        self.fix(8, side - 8, true);
    }

    fn masked(&self, mask: usize) -> Self {
        let mut code = Self { side: self.side, dots: self.dots.clone(), is_fixed: self.is_fixed.clone() };
        for (at, dot) in code.dots.iter_mut().enumerate().filter(|(at, _)| !self.is_fixed[*at]) {
            let (x, y) = (at % self.side, at / self.side);
            *dot ^= match mask {
                0 => (x + y) % 2,
                1 => y % 2,
                2 => x % 3,
                3 => (x + y) % 3,
                4 => (x / 3 + y / 2) % 2,
                5 => x * y % 2 + x * y % 3,
                6 => (x * y % 2 + x * y % 3) % 2,
                _ => ((x + y) % 2 + x * y % 3) % 2,
            } == 0;
        }
        code.sign(mask);
        code
    }

    /// How hard it is to read, after the rules of the standard: long lines, blocks, false corners, too much of one colour.
    fn ugliness(&self) -> usize {
        const CORNER: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
        let side = self.side;
        let mut sum = 0;
        for i in 0..side {
            let lines: [Vec<bool>; 2] = [(0..side).map(|k| self.is_dark(k, i)).collect(), (0..side).map(|k| self.is_dark(i, k)).collect()];
            for line in lines {
                sum += line.chunk_by(|a, b| a == b).filter(|run| run.len() >= 5).map(|run| run.len() - 2).sum::<usize>();
                sum += line.windows(11).filter(|part| part.iter().eq(&CORNER) || part.iter().rev().eq(&CORNER)).count() * 40;
            }
        }
        let is_block = |x: usize, y: usize| [(1, 0), (0, 1), (1, 1)].iter().all(|(dx, dy)| self.is_dark(x + dx, y + dy) == self.is_dark(x, y));
        sum += (0..side - 1).flat_map(|y| (0..side - 1).map(move |x| (x, y))).filter(|(x, y)| is_block(*x, *y)).count() * 3;
        let dark = self.dots.iter().filter(|dot| **dot).count() * 100 / (side * side);
        sum + dark.abs_diff(50) / 5 * 10
    }
}

/// The text with its sign and length in front, filled up to `room`.
fn packed(text: &[u8], room: usize) -> Vec<u8> {
    const BYTES: u8 = 0b0100;
    let long = text.len() as u8;
    let mut words = vec![BYTES << 4 | long >> 4];
    let mut before = long;
    for byte in text {
        words.push(before << 4 | byte >> 4);
        before = *byte;
    }
    words.push(before << 4);
    words.extend([0xEC, 0x11].into_iter().cycle().take(room - words.len()));
    words
}

/// Multiplies as these codes count: without carrying, and never above a byte.
fn times(a: u8, b: u8) -> u8 {
    (0..8).rev().fold(0u8, |sum, bit| sum << 1 ^ (sum >> 7) * 0x1D ^ (b >> bit & 1) * a)
}

/// The bytes from which a reader mends what it could not see (Reed-Solomon).
fn protection(words: &[u8], count: usize) -> Vec<u8> {
    let mut divisor = vec![0u8; count];
    divisor[count - 1] = 1;
    let mut root = 1;
    for _ in 0..count {
        for i in 0..count {
            divisor[i] = times(divisor[i], root) ^ divisor.get(i + 1).copied().unwrap_or(0);
        }
        root = times(root, 2);
    }
    let mut rest = vec![0u8; count];
    for word in words {
        let factor = word ^ rest.remove(0);
        rest.push(0);
        rest.iter_mut().zip(&divisor).for_each(|(rest, by)| *rest ^= times(*by, factor));
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(code: &Code) -> String {
        const DOT: usize = 6;
        let wide = (code.side + 8) * DOT;
        let is_dark = |x: usize, y: usize| {
            let (x, y) = ((x / DOT).wrapping_sub(4), (y / DOT).wrapping_sub(4));
            x < code.side && y < code.side && code.is_dark(x, y)
        };
        let mut picture = rqrr::PreparedImage::prepare_from_greyscale(wide, wide, |x, y| if is_dark(x, y) { 0 } else { 255 });
        picture.detect_grids()[0].decode().unwrap().1
    }

    #[test]
    fn a_reader_understands_every_size() {
        for long in [5, 17, 18, 32, 33, 45, 53, 54, 78, 79, 106] {
            let text: String = "http://192.168.178.123:51234/aB3_-xYz".chars().cycle().take(long).collect();
            assert_eq!(read(&Code::of(&text).unwrap()), text, "{long} letters");
        }
        assert!(Code::of(&"a".repeat(107)).is_none());
    }

    #[test]
    fn every_mask_can_be_read() {
        let mut words = packed(b"http://10.0.0.7:5/a", 34);
        words.extend(protection(&words, 10));
        let plain = Code::drawn(2, &words);
        (0..8).for_each(|mask| assert_eq!(read(&plain.masked(mask)), "http://10.0.0.7:5/a", "mask {mask}"));
    }

    /// The example that explains the standard: "HELLO WORLD" in version 1-M.
    #[test]
    fn the_protection_is_that_of_the_standard() {
        let words = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
        assert_eq!(protection(&words, 10), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }
}
