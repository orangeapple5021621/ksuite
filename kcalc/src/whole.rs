//! Whole numbers as a processor sees them: with a size, in several bases, and bit by bit.

use crate::math::Trouble;
use crate::number::{grouped, in_groups};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Base {
    Hex,
    Dec,
    Oct,
    Bin,
}

pub const BASES: [(Base, &str); 4] = [(Base::Hex, "HEX"), (Base::Dec, "DEC"), (Base::Oct, "OCT"), (Base::Bin, "BIN")];
pub const WIDTHS: [(u32, &str); 4] = [(64, "64 bit"), (32, "32 bit"), (16, "16 bit"), (8, "8 bit")];

impl Base {
    pub fn count(self) -> u32 {
        match self {
            Self::Hex => 16,
            Self::Dec => 10,
            Self::Oct => 8,
            Self::Bin => 2,
        }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

/// Keeps what fits into `width` bits, with its sign.
pub fn fit(value: i64, width: u32) -> i64 {
    let spare = 64 - width;
    value << spare >> spare
}

pub fn text(value: i64, base: Base, width: u32) -> String {
    let bits = value as u64 & (u64::MAX >> (64 - width));
    match base {
        Base::Dec if value < 0 => format!("\u{2212}{}", grouped(&value.unsigned_abs().to_string())),
        Base::Dec => grouped(&value.to_string()),
        Base::Hex => in_groups(&format!("{bits:X}"), 4, ' '),
        Base::Oct => in_groups(&format!("{bits:o}"), 3, ' '),
        Base::Bin => {
            let digits = format!("{bits:b}");
            let long = digits.len().next_multiple_of(4);
            in_groups(&format!("{digits:0>long$}"), 4, ' ')
        }
    }
}

pub fn work_out(line: &str, base: Base, width: u32, answer: i64) -> Result<i64> {
    let line: Vec<char> = line.trim_end().chars().filter(|c| *c != ',').collect();
    let mut reader = Reader { line: &line, at: 0, base, width, answer, depth: 0 };
    let value = reader.level(0)?;
    if reader.at < line.len() { Err(Trouble::Unclear) } else { Ok(value) }
}

struct Reader<'a> {
    line: &'a [char],
    at: usize,
    base: Base,
    width: u32,
    answer: i64,
    depth: usize,
}

/// From what is done last to what is done first.
const LEVELS: [&[&str]; 5] = [&["OR"], &["XOR"], &["AND"], &["<<", ">>"], &["+", "\u{2212}", "-"]];
const DEEPEST: usize = 200;

impl Reader<'_> {
    /// A gap ends a number: without it, `F AND 1` would begin with the number FA.
    fn skip_gap(&mut self) {
        self.at += self.line[self.at..].iter().take_while(|c| c.is_whitespace()).count();
    }

    fn take(&mut self, words: &[&'static str]) -> Option<&'static str> {
        self.skip_gap();
        let word = words.iter().find(|word| word.chars().enumerate().all(|(i, c)| self.line.get(self.at + i) == Some(&c)))?;
        self.at += word.chars().count();
        Some(word)
    }

    fn level(&mut self, level: usize) -> Result<i64> {
        let Some(signs) = LEVELS.get(level) else { return self.product() };
        let mut value = self.level(level + 1)?;
        while let Some(sign) = self.take(signs) {
            let by = self.level(level + 1)?;
            let far = u32::try_from(by).ok().filter(|by| *by < self.width);
            value = match sign {
                "OR" => value | by,
                "XOR" => value ^ by,
                "AND" => value & by,
                "<<" => far.map_or(0, |by| value << by),
                ">>" => far.map_or(value >> 63, |by| value >> by),
                "+" => value.wrapping_add(by),
                _ => value.wrapping_sub(by),
            };
            value = fit(value, self.width);
        }
        Ok(value)
    }

    fn product(&mut self) -> Result<i64> {
        let mut value = self.single()?;
        while let Some(sign) = self.take(&["\u{D7}", "*", "\u{F7}", "/", "mod"]) {
            let by = self.single()?;
            value = match sign {
                "\u{D7}" | "*" => value.wrapping_mul(by),
                _ if by == 0 => return Err(Trouble::ByZero),
                "mod" => value.wrapping_rem(by),
                _ => value.wrapping_div(by),
            };
            value = fit(value, self.width);
        }
        Ok(value)
    }

    fn single(&mut self) -> Result<i64> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return Err(Trouble::TooLarge);
        }
        let value = match self.take(&["\u{2212}", "-", "+", "NOT", "(", "Ans"]) {
            Some("\u{2212}" | "-") => self.single()?.wrapping_neg(),
            Some("+") => self.single()?,
            Some("NOT") => !self.single()?,
            Some("Ans") => self.answer,
            Some(_) => {
                let value = self.level(0)?;
                if self.take(&[")"]).is_none() && self.at < self.line.len() {
                    return Err(Trouble::Unclear);
                }
                value
            }
            None => self.number()?,
        };
        self.depth -= 1;
        Ok(fit(value, self.width))
    }

    fn number(&mut self) -> Result<i64> {
        self.skip_gap();
        let rest = &self.line[self.at..];
        let digits: String = rest.iter().take_while(|c| c.is_digit(self.base.count())).collect();
        if digits.is_empty() {
            return Err(if rest.is_empty() { Trouble::Unfinished } else { Trouble::Unclear });
        }
        self.at += digits.len();
        let value = u64::from_str_radix(&digits, self.base.count()).map_err(|_| Trouble::TooLarge)?;
        // All bits may be written out, but no more than there are.
        if self.width < 64 && value >> self.width != 0 { Err(Trouble::TooLarge) } else { Ok(value as i64) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_numbers_keep_to_their_size() {
        let go = |line: &str, base, width| work_out(line, base, width, 5).map_or_else(|trouble| format!("{trouble:?}"), |value| value.to_string());
        for (line, base, width, result) in [
            ("FF AND 0F", Base::Hex, 64, "15"),
            ("A AND B", Base::Hex, 64, "10"),
            ("12 34", Base::Dec, 64, "Unclear"),
            ("1 OR 2 XOR 3", Base::Dec, 64, "1"),
            ("1010 << 10", Base::Bin, 64, "40"),
            ("7F+1", Base::Hex, 8, "-128"),
            ("FF", Base::Hex, 8, "-1"),
            ("1FF", Base::Hex, 8, "TooLarge"),
            ("NOT 0", Base::Dec, 32, "-1"),
            ("\u{2212}7 mod 3", Base::Dec, 64, "-1"),
            ("7\u{F7}2", Base::Dec, 64, "3"),
            ("1/0", Base::Dec, 64, "ByZero"),
            ("2+3*4", Base::Dec, 64, "14"),
            ("(2+3)*4", Base::Dec, 64, "20"),
            ("Ans+1", Base::Dec, 64, "6"),
            ("1<<64", Base::Dec, 64, "0"),
            ("\u{2212}8>>1", Base::Dec, 64, "-4"),
            ("8", Base::Oct, 64, "Unclear"),
            ("1+", Base::Dec, 64, "Unfinished"),
        ] {
            assert_eq!(go(line, base, width), result, "{line}");
        }
        assert_eq!(go(&"(".repeat(5000), Base::Dec, 64), "TooLarge");
    }

    #[test]
    fn every_base_is_written_in_groups() {
        assert_eq!(BASES.map(|(base, _)| text(1234567, base, 32)), ["12 D687", "1,234,567", "4 553 207", "0001 0010 1101 0110 1000 0111"]);
        assert_eq!(BASES.map(|(base, _)| text(-1, base, 8)), ["FF", "\u{2212}1", "377", "1111 1111"]);
        assert_eq!(text(i64::MIN, Base::Hex, 64), "8000 0000 0000 0000");
        assert_eq!(text(0, Base::Bin, 64), "0000");
    }
}
