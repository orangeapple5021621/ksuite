//! Numbers that stay exact as long as they are whole, and how they are written.

/// Whole numbers up to this are written out.
const LONG: i128 = 10i128.pow(33);
const DIGITS: usize = 15;

#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub near: f64,
    /// The same without any rounding, if it is whole and not huge.
    pub whole: Option<i128>,
}

impl From<f64> for Number {
    fn from(near: f64) -> Self {
        let is_exact = near.fract() == 0.0 && near.abs() < (1u64 << 53) as f64;
        Self { near, whole: is_exact.then_some(near as i128) }
    }
}

impl From<i128> for Number {
    fn from(whole: i128) -> Self {
        Self { near: whole as f64, whole: Some(whole) }
    }
}

impl Number {
    fn with(self, other: Self, exact: fn(i128, i128) -> Option<i128>, near: fn(f64, f64) -> f64) -> Self {
        let whole = self.whole.zip(other.whole).and_then(|(a, b)| exact(a, b));
        whole.map_or_else(|| near(self.near, other.near).into(), Self::from)
    }

    pub fn plus(self, other: Self) -> Self {
        let sum = self.with(other, i128::checked_add, |a, b| a + b);
        // What is left of 0.1 + 0.2 - 0.3 is only the error of the way there.
        let is_noise = sum.near.abs() < 1e-15 * self.near.abs().max(other.near.abs());
        if is_noise { 0.0.into() } else { sum }
    }

    pub fn minus(self, other: Self) -> Self {
        self.plus(other.negative())
    }

    pub fn negative(self) -> Self {
        Self { near: -self.near, whole: self.whole.map(|whole| -whole) }
    }

    pub fn times(self, other: Self) -> Self {
        self.with(other, i128::checked_mul, |a, b| a * b)
    }

    pub fn over(self, other: Self) -> Self {
        self.with(other, |a, b| (a.checked_rem(b)? == 0).then_some(a / b), |a, b| a / b)
    }

    /// What is left after dividing, with the sign of `other` as in mathematics.
    pub fn rest(self, other: Self) -> Self {
        self.with(other, |a, b| a.checked_rem_euclid(b).map(|rest| if rest != 0 && b < 0 { rest + b } else { rest }), |a, b| a - b * (a / b).floor())
    }

    pub fn power(self, other: Self) -> Self {
        self.with(other, |a, b| a.checked_pow(u32::try_from(b).ok()?), f64::powf)
    }

    /// With the usual signs and gaps between thousands.
    pub fn text(self) -> String {
        match self.whole.filter(|whole| whole.abs() < LONG) {
            Some(whole) => signed(whole < 0, &grouped(&whole.unsigned_abs().to_string())),
            None => written(self.near),
        }
    }
}

fn signed(negative: bool, digits: &str) -> String {
    if negative { format!("\u{2212}{digits}") } else { digits.into() }
}

pub fn grouped(digits: &str) -> String {
    in_groups(digits, 3, ',')
}

pub fn in_groups(digits: &str, size: usize, between: char) -> String {
    let count = digits.chars().count();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (count - i) % size == 0 {
            out.push(between);
        }
        out.push(digit);
    }
    out
}

fn written(value: f64) -> String {
    let text = format!("{:.*e}", DIGITS - 1, value.abs());
    let Some((digits, power)) = text.split_once('e') else { return "Not a number".into() };
    let digits = digits.replace('.', "");
    let digits = match digits.trim_end_matches('0') {
        "" => "0",
        digits => digits,
    };
    let power: i32 = power.parse().unwrap_or(0);
    let plain = match power {
        -7..0 => format!("0.{}{digits}", "0".repeat(-power as usize - 1)),
        0..15 => {
            let before = power as usize + 1;
            let padded = format!("{digits:0<before$}");
            let (whole, part) = padded.split_at(before);
            if part.is_empty() { grouped(whole) } else { format!("{}.{part}", grouped(whole)) }
        }
        _ => {
            let (first, rest) = digits.split_at(1);
            let sign = if power < 0 { '\u{2212}' } else { '+' };
            format!("{first}{}{rest}E{sign}{}", if rest.is_empty() { "" } else { "." }, power.abs())
        }
    };
    signed(value < 0.0 && digits != "0", &plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_written_as_people_do() {
        for (value, text) in [(0.0, "0"), (-0.0, "0"), (1234567.0, "1,234,567"), (0.1 + 0.2, "0.3"), (-1234.5, "\u{2212}1,234.5"), (1e20 / 3.0, "3.33333333333333E+19"), (0.00025, "0.00025"), (2.5e-9, "2.5E\u{2212}9"), (1e15, "1,000,000,000,000,000"), (100.0 / 3.0, "33.3333333333333")] {
            assert_eq!(Number::from(value).text(), text, "{value}");
        }
    }

    #[test]
    fn whole_numbers_stay_exact() {
        let two = Number::from(2i128);
        assert_eq!(two.power(64i128.into()).text(), "18,446,744,073,709,551,616");
        assert_eq!(two.power(Number::from(-1i128)).text(), "0.5");
        assert_eq!(Number::from(7i128).over(two).text(), "3.5");
        assert_eq!(Number::from(-7i128).rest(3i128.into()).text(), "2");
        assert_eq!(Number::from(7i128).rest(Number::from(-3i128)).text(), "\u{2212}2");
        assert_eq!(Number::from(5.5).rest(two).text(), "1.5");
        let near = Number::from(0.1).plus(0.2.into()).minus(0.3.into());
        assert_eq!(near.text(), "0");
    }
}
