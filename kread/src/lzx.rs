//! LZX as help files use it: 32 KB at a time, and every few of those everything that was learned is forgotten.

const FRAME: usize = 0x8000;
const LETTERS: usize = 256;
const LENGTHS: usize = 249;
/// Codes are no longer than this.
const LONGEST: usize = 16;
/// Codes up to this long are found with one look.
const QUICK: usize = 10;

struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
    held: u64,
    left: usize,
}

impl Bits<'_> {
    fn fill(&mut self) {
        while self.left <= 32 {
            let byte = |at: usize| self.bytes.get(at).copied().unwrap_or(0) as u64;
            self.held = self.held << 16 | byte(self.at + 1) << 8 | byte(self.at);
            self.at += 2;
            self.left += 16;
        }
    }

    /// The next bits, which stay where they are.
    fn peek(&mut self, count: usize) -> usize {
        self.fill();
        (self.held >> (self.left - count)) as usize & ((1 << count) - 1)
    }

    fn read(&mut self, count: usize) -> usize {
        let bits = self.peek(count);
        self.left -= count;
        bits
    }

    /// Goes to the next whole word.
    fn align(&mut self) {
        self.left -= self.left % 16;
    }

    /// Everything that was taken from the bytes too early is given back.
    fn to_bytes(&mut self) {
        self.at -= self.left / 16 * 2;
        (self.held, self.left) = (0, 0);
    }

    fn is_over(&self) -> bool {
        self.at > self.bytes.len() + 16
    }
}

/// Which letters stand behind which codes.
struct Tree {
    /// The letter and how long its code is, for every beginning of a short code.
    quick: Vec<(u16, u8)>,
    letters: Vec<u16>,
    counts: [usize; LONGEST + 1],
}

impl Tree {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0; LONGEST + 1];
        lengths.iter().for_each(|length| counts[*length as usize] += 1);
        counts[0] = 0;
        let mut letters = Vec::with_capacity(lengths.len());
        for length in 1..=LONGEST {
            letters.extend((0..lengths.len()).filter(|letter| lengths[*letter] as usize == length).map(|letter| letter as u16));
        }
        let mut quick = vec![(0, 0); 1 << QUICK];
        let (mut code, mut next) = (0, 0);
        for (length, count) in counts.iter().enumerate().take(QUICK + 1).skip(1) {
            for letter in &letters[next..next + count] {
                let wide = 1 << (QUICK - length);
                if let Some(places) = quick.get_mut(code * wide..(code + 1) * wide) {
                    places.fill((*letter, length as u8));
                }
                code += 1;
            }
            next += count;
            code <<= 1;
        }
        Self { quick, letters, counts }
    }

    fn read(&self, bits: &mut Bits) -> Option<usize> {
        let (letter, length) = self.quick[bits.peek(QUICK)];
        if length > 0 {
            bits.left -= length as usize;
            return Some(letter as usize);
        }
        let ahead = bits.peek(LONGEST);
        let (mut first, mut before) = (0, 0);
        for length in 1..=LONGEST {
            let code = ahead >> (LONGEST - length);
            let count = self.counts[length];
            if code >= first && code - first < count {
                bits.left -= length;
                return self.letters.get(before + code - first).map(|letter| *letter as usize);
            }
            first = (first + count) << 1;
            before += count;
        }
        None
    }
}

/// Reads how long the codes are. Each is told by how it differs from the one before in time.
fn lengths(bits: &mut Bits, of: &mut [u8]) -> Option<()> {
    let mut own = [0u8; 20];
    own.iter_mut().for_each(|length| *length = bits.read(4) as u8);
    let tree = Tree::new(&own);
    let differs = |before: u8, by: usize| ((before as usize + 17 - by) % 17) as u8;
    let mut at = 0;
    while at < of.len() {
        let (count, value) = match tree.read(bits)? {
            by @ 0..=16 => (1, differs(of[at], by)),
            17 => (bits.read(4) + 4, 0),
            18 => (bits.read(5) + 20, 0),
            _ => {
                let count = bits.read(1) + 4;
                (count, differs(of[at], tree.read(bits)?))
            }
        };
        let end = (at + count).min(of.len());
        of[at..end].fill(value);
        at = end;
    }
    Some(())
}

/// Unpacks what lies between two places where everything was forgotten. `size` is how much comes out.
pub fn unpack(bytes: &[u8], size: usize, window: usize) -> Option<Vec<u8>> {
    let slots = match window.trailing_zeros() {
        bits @ 15..=17 => 2 * bits as usize,
        18 => 36,
        19 => 38,
        20 => 42,
        21 => 50,
        _ => return None,
    };
    let more = |slot: usize| (slot / 2).saturating_sub(1).min(17);
    let begins: Vec<usize> = (0..slots).scan(0, |next, slot| Some(std::mem::replace(next, *next + (1 << more(slot))))).collect();

    let mut bits = Bits { bytes, at: 0, held: 0, left: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(size);
    // Programs could have their jumps rewritten to pack better. Nothing in a help file is one.
    if bits.read(1) == 1 {
        bits.read(32);
    }
    let (mut main, mut long) = (vec![0u8; LETTERS + slots * 8], [0u8; LENGTHS]);
    let mut last = [1usize; 3];
    while out.len() < size {
        let kind = bits.read(3);
        let end = out.len() + (bits.read(16) << 8 | bits.read(8));
        if kind == 3 {
            // At least one bit is always left out here, up to a whole word.
            bits.fill();
            bits.left -= (bits.left - 1) % 16 + 1;
            bits.to_bytes();
            for place in &mut last {
                *place = u32::from_le_bytes(bytes.get(bits.at..bits.at + 4)?.try_into().ok()?) as usize;
                bits.at += 4;
            }
            let count = (end - out.len()).min(size - out.len());
            out.extend_from_slice(bytes.get(bits.at..bits.at + count)?);
            bits.at += count + count % 2;
            continue;
        }
        let near = (kind == 2).then(|| {
            let mut own = [0u8; 8];
            own.iter_mut().for_each(|length| *length = bits.read(3) as u8);
            Tree::new(&own)
        });
        if !(1..=2).contains(&kind) {
            return None;
        }
        lengths(&mut bits, &mut main[..LETTERS])?;
        lengths(&mut bits, &mut main[LETTERS..])?;
        lengths(&mut bits, &mut long)?;
        let (letters, longer) = (Tree::new(&main), Tree::new(&long));
        while out.len() < end.min(size) {
            if bits.is_over() {
                return None;
            }
            let letter = letters.read(&mut bits)?;
            let Some(what) = letter.checked_sub(LETTERS) else {
                out.push(letter as u8);
                if out.len() % FRAME == 0 {
                    bits.align();
                }
                continue;
            };
            let mut count = what % 8 + 2;
            if count == 9 {
                count += longer.read(&mut bits)?;
            }
            let slot = what / 8;
            let back = match (slot, &near) {
                (0..=2, _) => {
                    last.swap(0, slot);
                    last[0]
                }
                (_, Some(near)) if more(slot) >= 3 => {
                    let far = bits.read(more(slot) - 3) << 3;
                    begins[slot] - 2 + far + near.read(&mut bits)?
                }
                _ => begins[slot] - 2 + bits.read(more(slot)),
            };
            if slot > 2 {
                last = [back, last[0], last[1]];
            }
            let mut from = out.len().checked_sub(back)?;
            for _ in 0..count {
                out.push(out[from]);
                from += 1;
            }
            if out.len() % FRAME == 0 {
                bits.align();
            }
        }
    }
    out.truncate(size);
    Some(out)
}
