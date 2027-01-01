//! Finds what is written in Base64 inside a script, the usual way to hide the real one.

const LEAST: usize = 160;
const MOST_RUNS: usize = 40;

fn value(letter: u8) -> Option<u32> {
    Some(match letter {
        b'A'..=b'Z' => letter - b'A',
        b'a'..=b'z' => letter - b'a' + 26,
        b'0'..=b'9' => letter - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    } as u32)
}

pub fn parts(text: &[u8]) -> Vec<Vec<u8>> {
    let is_letter = |letter: &u8| value(*letter).is_some();
    let runs = text.split(|letter| !is_letter(letter)).filter(|run| run.len() >= LEAST);
    runs.take(MOST_RUNS).map(|run| readable(decode(run))).collect()
}

fn decode(run: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(run.len() * 3 / 4);
    for four in run.chunks(4) {
        let all = four.iter().fold(0, |all, letter| all << 6 | value(*letter).unwrap_or(0)) << (6 * (4 - four.len()));
        bytes.extend(&all.to_be_bytes()[1..four.len().max(1)]);
    }
    bytes
}

/// PowerShell wants two bytes for each letter, which rules for scripts do not look for.
fn readable(bytes: Vec<u8>) -> Vec<u8> {
    let is_wide = bytes.len() > 20 && bytes.iter().skip(1).step_by(2).take(100).filter(|byte| **byte == 0).count() * 10 > bytes.len().min(200) / 2 * 8;
    if is_wide { bytes.into_iter().step_by(2).collect() } else { bytes }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn encode(bytes: &[u8]) -> String {
        const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bytes.chunks(3).flat_map(|three| {
            let all = (0..3).fold(0u32, |all, i| all << 8 | *three.get(i).unwrap_or(&0) as u32);
            (0..=three.len()).map(move |i| LETTERS[(all >> (18 - 6 * i) & 63) as usize] as char)
        }).collect()
    }

    #[test]
    fn hidden_text_comes_out() {
        let text = "Write-Host 'a rather long line of a script that somebody wanted to hide from everybody who looks at it' ".repeat(3);
        for bytes in [text.as_bytes().to_vec(), text.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>()] {
            let script = format!("$x = \"{}\"; run $x", encode(&bytes));
            assert_eq!(parts(script.as_bytes()), [text.as_bytes()]);
        }
        assert!(parts(b"nothing here, only words and a short QUJD").is_empty());
    }
}
