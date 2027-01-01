//! Breaks files, for tests: what comes from strangers must not bring a reader down.

/// The file with a few things wrong in it, others in every `round`.
pub fn spoilt(whole: &[u8], round: u32) -> Vec<u8> {
    let (mut file, mut chance) = (whole.to_vec(), round.wrapping_mul(0x9E37_79B9) | 1);
    let mut dice = |sides: usize| {
        chance ^= chance << 13;
        chance ^= chance >> 17;
        chance ^= chance << 5;
        chance as usize % sides.max(1)
    };
    for _ in 0..1 + dice(4) {
        if file.is_empty() {
            return file;
        }
        let at = dice(file.len());
        let to = (at + 1 + dice(40)).min(file.len());
        match dice(7) {
            0 => file[at] = dice(256) as u8,
            1 => file[at] = whole[dice(whole.len())],
            2 => file.truncate(at),
            3 => _ = file.drain(at..to),
            4 => file.splice(at..at, whole[dice(whole.len())..].iter().take(60).copied()).for_each(drop),
            5 => file.splice(at..at, [b"\xF0\x9F\x98\x80", &b"99999999999"[..], b"-1", b"&#", b"\"", b"\n ", b"=", b"\xC3", b"<", b":"][dice(10)].iter().copied()).for_each(drop),
            _ => {
                let part = file[at..to].to_vec();
                file.splice(at..at, part).for_each(drop);
            }
        }
    }
    file
}
