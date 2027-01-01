//! Reads a line such as `2(3 + 4)² − 10%` and works it out.

use crate::number::Number;
use std::f64::consts::{E, PI};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Angle {
    Degrees,
    Radians,
    Gradians,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Trouble {
    /// More has to follow.
    Unfinished,
    Unclear,
    ByZero,
    TooLarge,
    /// Such as the root of a negative number.
    NoResult,
}

impl Trouble {
    pub fn words(self) -> &'static str {
        match self {
            Self::Unfinished => "Something is missing",
            Self::Unclear => "This cannot be worked out",
            Self::ByZero => "Nothing can be divided by zero",
            Self::TooLarge => "Too large to work out",
            Self::NoResult => "There is no result",
        }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

#[derive(Clone, Copy)]
pub struct Known {
    pub angle: Angle,
    /// The result before.
    pub answer: Number,
    /// Only there while a graph is drawn.
    pub x: Option<f64>,
}

pub const FUNCTIONS: [&str; 25] = [
    "asinh", "acosh", "atanh", "asin", "acos", "atan", "sinh", "cosh", "tanh", "sin", "cos", "tan", "sec", "csc", "cot", "ln", "log2", "log", "sqrt", "cbrt", "abs", "exp", "floor", "ceil", "round",
];

pub fn work_out(line: &str, known: Known) -> Result<Number> {
    let line: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    let mut reader = Reader { line: &line, at: 0, known, depth: 0 };
    let value = reader.sum()?;
    // Whoever forgets the last bracket still means what comes before it.
    match reader.peek() {
        None if value.near.is_nan() => Err(Trouble::NoResult),
        None if value.near.is_infinite() => Err(Trouble::TooLarge),
        None => Ok(value),
        Some(_) => Err(Trouble::Unclear),
    }
}

struct Reader<'a> {
    line: &'a [char],
    at: usize,
    known: Known,
    depth: usize,
}

const DEEPEST: usize = 200;

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.line.get(self.at).copied()
    }

    fn take(&mut self, wanted: &[char]) -> Option<char> {
        let c = self.peek().filter(|c| wanted.contains(c))?;
        self.at += 1;
        Some(c)
    }

    fn take_word(&mut self, word: &str) -> bool {
        let fits = word.chars().enumerate().all(|(i, c)| self.line.get(self.at + i) == Some(&c));
        if fits {
            self.at += word.chars().count();
        }
        fits
    }

    fn sum(&mut self) -> Result<Number> {
        let mut total = self.product()?.0;
        while let Some(sign) = self.take(&['+', '-', '\u{2212}']) {
            let (value, is_share) = self.product()?;
            // 200 + 10% are 10% more than 200.
            let value = if is_share { total.times(value) } else { value };
            total = if sign == '+' { total.plus(value) } else { total.minus(value) };
        }
        Ok(total)
    }

    /// Also says whether it is nothing but a percentage.
    fn product(&mut self) -> Result<(Number, bool)> {
        let (mut total, mut is_share) = self.signed()?;
        loop {
            if self.take(&['\u{D7}', '*', '\u{B7}']).is_some() {
                total = total.times(self.signed()?.0);
            } else if self.take(&['\u{F7}', '/', ':']).is_some() {
                let by = self.signed()?.0;
                if by.near == 0.0 {
                    return Err(Trouble::ByZero);
                }
                total = total.over(by);
            } else if self.take_word("mod") {
                let by = self.signed()?.0;
                if by.near == 0.0 {
                    return Err(Trouble::ByZero);
                }
                total = total.rest(by);
            } else if self.peek().is_some_and(|c| c == '(' || c == '\u{221A}' || c == '\u{221B}' || c.is_alphabetic() || c.is_ascii_digit() && !self.follows_a_number()) {
                total = total.times(self.power()?.0);
            } else {
                return Ok((total, is_share));
            }
            is_share = false;
        }
    }

    /// Two numbers next to each other are a slip, and not to be multiplied.
    fn follows_a_number(&self) -> bool {
        self.at > 0 && (self.line[self.at - 1].is_ascii_digit() || self.line[self.at - 1] == '.')
    }

    fn signed(&mut self) -> Result<(Number, bool)> {
        self.deeper(|reader| match reader.take(&['+', '-', '\u{2212}']) {
            Some('+') => reader.signed(),
            Some(_) => reader.signed().map(|(value, is_share)| (value.negative(), is_share)),
            None => reader.power(),
        })
    }

    fn deeper<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        self.depth += 1;
        let read = if self.depth > DEEPEST { Err(Trouble::TooLarge) } else { read(self) };
        self.depth -= 1;
        read
    }

    fn power(&mut self) -> Result<(Number, bool)> {
        let (base, is_share) = self.with_endings()?;
        if self.take(&['^']).is_none() {
            return Ok((base, is_share));
        }
        let by = self.signed()?.0;
        raised(base, by).map(|value| (value, false))
    }

    fn with_endings(&mut self) -> Result<(Number, bool)> {
        let mut value = self.atom()?;
        let mut is_share = false;
        while let Some(ending) = self.take(&['!', '%', '\u{B2}', '\u{B3}', '\u{B0}']) {
            is_share = ending == '%';
            value = match ending {
                '!' => factorial(value)?,
                '%' => value.over(100i128.into()),
                '\u{B2}' => value.times(value),
                '\u{B3}' => value.times(value).times(value),
                _ => value.times(self.turn().into()).over(360i128.into()),
            };
        }
        Ok((value, is_share))
    }

    fn atom(&mut self) -> Result<Number> {
        let Some(c) = self.peek() else { return Err(Trouble::Unfinished) };
        if c.is_ascii_digit() || c == '.' {
            return self.number();
        }
        if self.take(&['(']).is_some() {
            return self.inside();
        }
        if self.take(&['\u{221A}']).is_some() {
            let of = self.deeper(Self::with_endings)?.0;
            return self.apply("sqrt", of);
        }
        if self.take(&['\u{221B}']).is_some() {
            let of = self.deeper(Self::with_endings)?.0;
            return self.apply("cbrt", of);
        }
        for name in FUNCTIONS {
            if self.take_word(name) {
                // As it is written on paper, and on the keys.
                let turned = self.take_word("\u{207B}\u{B9}");
                if self.take(&['(']).is_none() {
                    return Err(if self.peek().is_none() { Trouble::Unfinished } else { Trouble::Unclear });
                }
                let of = self.inside()?;
                return if turned { self.apply(&format!("a{name}"), of) } else { self.apply(name, of) };
            }
        }
        if self.take_word("Ans") {
            return Ok(self.known.answer);
        }
        match (c, self.known.x) {
            ('\u{3C0}', _) => self.constant(PI),
            ('e', _) => self.constant(E),
            ('x', Some(x)) => self.constant(x),
            _ => Err(Trouble::Unclear),
        }
    }

    fn constant(&mut self, value: f64) -> Result<Number> {
        self.at += 1;
        Ok(value.into())
    }

    fn inside(&mut self) -> Result<Number> {
        let value = self.deeper(Self::sum)?;
        if self.take(&[')']).is_none() && self.peek().is_some() {
            return Err(Trouble::Unclear);
        }
        Ok(value)
    }

    fn number(&mut self) -> Result<Number> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        // An exponent, but only with digits behind it.
        if self.peek() == Some('E') {
            let sign = self.line.get(self.at + 1).is_some_and(|c| ['+', '-', '\u{2212}'].contains(c)) as usize;
            let digits = self.line[(self.at + 1 + sign).min(self.line.len())..].iter().take_while(|c| c.is_ascii_digit()).count();
            if digits == 0 {
                return Err(Trouble::Unfinished);
            }
            self.at += 1 + sign + digits;
        }
        let text: String = self.line[start..self.at].iter().map(|c| if *c == '\u{2212}' { '-' } else { *c }).collect();
        match text.parse::<i128>() {
            Ok(whole) => Ok(whole.into()),
            Err(_) => text.parse::<f64>().map(Number::from).map_err(|_| Trouble::Unclear),
        }
    }

    /// How much a full circle is.
    fn turn(&self) -> f64 {
        match self.known.angle {
            Angle::Degrees => 360.0,
            Angle::Radians => 2.0 * PI,
            Angle::Gradians => 400.0,
        }
    }

    fn apply(&self, name: &str, of: Number) -> Result<Number> {
        let (x, turn) = (of.near, self.turn());
        let back = |radians: f64| radians / (2.0 * PI) * turn;
        let (sin, cos) = sine(x, turn);
        let part = |of: f64, by: f64| if by == 0.0 { f64::NAN } else { of / by };
        let value = match name {
            "sin" => sin,
            "cos" => cos,
            "tan" => part(sin, cos),
            "sec" => part(1.0, cos),
            "csc" => part(1.0, sin),
            "cot" => part(cos, sin),
            "asin" => back(x.asin()),
            "acos" => back(x.acos()),
            "atan" => back(x.atan()),
            "sinh" => x.sinh(),
            "cosh" => x.cosh(),
            "tanh" => x.tanh(),
            "asinh" => x.asinh(),
            "acosh" => x.acosh(),
            "atanh" => x.atanh(),
            "ln" | "log" | "log2" if x == 0.0 => f64::NAN,
            "ln" => x.ln(),
            "log" => x.log10(),
            "log2" => x.log2(),
            "sqrt" => return Ok(root(of)?),
            "cbrt" => x.cbrt(),
            "exp" => x.exp(),
            "abs" => return Ok(if x < 0.0 { of.negative() } else { of }),
            "floor" if of.whole.is_none() => x.floor(),
            "ceil" if of.whole.is_none() => x.ceil(),
            "round" if of.whole.is_none() => x.round(),
            "floor" | "ceil" | "round" => return Ok(of),
            _ => return Err(Trouble::Unclear),
        };
        if value.is_nan() { Err(Trouble::NoResult) } else { Ok(value.into()) }
    }
}

/// Exact at every quarter of a turn, where the usual way leaves a tiny rest.
fn sine(x: f64, turn: f64) -> (f64, f64) {
    let quarters = x / turn * 4.0;
    if (quarters - quarters.round()).abs() < 1e-13 && quarters.abs() < 1e12 {
        return [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][quarters.round().rem_euclid(4.0) as usize];
    }
    (x / turn * 2.0 * PI).sin_cos()
}

fn root(of: Number) -> Result<Number> {
    if of.near < 0.0 {
        return Err(Trouble::NoResult);
    }
    let near = of.near.sqrt();
    let whole = near.round() as i128;
    Ok(if of.whole.is_some_and(|of| whole.checked_mul(whole) == Some(of)) { whole.into() } else { near.into() })
}

fn raised(base: Number, by: Number) -> Result<Number> {
    if base.near == 0.0 && by.near < 0.0 {
        return Err(Trouble::ByZero);
    }
    let value = base.power(by);
    match value.near {
        near if near.is_nan() => Err(Trouble::NoResult),
        near if near.is_infinite() => Err(Trouble::TooLarge),
        _ => Ok(value),
    }
}

fn factorial(of: Number) -> Result<Number> {
    const MOST: i128 = 170;
    match of.whole {
        Some(n @ 0..=MOST) => Ok((1..=n).fold(Number::from(1i128), |product, n| product.times(n.into()))),
        Some(n) if n > MOST => Err(Trouble::TooLarge),
        _ => Err(Trouble::NoResult),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KNOWN: Known = Known { angle: Angle::Degrees, answer: Number { near: 12.0, whole: Some(12) }, x: None };

    fn text(line: &str) -> String {
        work_out(line, KNOWN).map_or_else(|trouble| format!("{trouble:?}"), Number::text)
    }

    #[test]
    fn lines_are_worked_out_as_on_paper() {
        for (line, result) in [
            ("2+3*4", "14"),
            ("(2 + 3) \u{D7} 4", "20"),
            ("2(3+4)", "14"),
            ("(1+1)(2+1)", "6"),
            ("2\u{3C0}", "6.28318530717959"),
            ("-3\u{B2}", "\u{2212}9"),
            ("2^3^2", "512"),
            ("2^-2", "0.25"),
            ("10-4-3", "3"),
            ("100/10/5", "2"),
            ("7 mod 4", "3"),
            ("5!", "120"),
            ("30!", "265,252,859,812,191,058,636,308,480,000,000"),
            ("200+10%", "220"),
            ("200-10%", "180"),
            ("200*10%", "20"),
            ("50%", "0.5"),
            ("Ans*2", "24"),
            ("1.5E+3", "1,500"),
            ("2E3", "2,000"),
            ("\u{221A}16+1", "5"),
            ("\u{221A}(9)", "3"),
            ("\u{221B}27", "3"),
            ("(2+3", "5"),
            ("0.1+0.2", "0.3"),
            ("2^64", "18,446,744,073,709,551,616"),
            ("--5", "5"),
        ] {
            assert_eq!(text(line), result, "{line}");
        }
        assert_eq!(text("30!"), Number::from((1..=30).product::<i128>()).text());
    }

    #[test]
    fn functions_know_their_angles() {
        for (line, result) in [("sin(30)", "0.5"), ("sin(180)", "0"), ("cos(90)", "0"), ("tan(45)", "1"), ("tan(90)", "NoResult"), ("asin(1)", "90"), ("sin\u{207B}\u{B9}(0.5)", "30"), ("log(1000)", "3"), ("log2(8)", "3"), ("ln(e)", "1"), ("abs(-4)", "4"), ("floor(-1.5)", "\u{2212}2"), ("cosh(0)", "1")] {
            assert_eq!(text(line), result, "{line}");
        }
        let radians = Known { angle: Angle::Radians, ..KNOWN };
        assert_eq!(work_out("sin(\u{3C0}/2)", radians).unwrap().text(), "1");
        assert_eq!(work_out("sin(90\u{B0})", radians).unwrap().text(), "1");
        assert_eq!(work_out("cos(\u{3C0})", radians).unwrap().text(), "\u{2212}1");
        assert_eq!(work_out("x^2-1", Known { x: Some(3.0), ..KNOWN }).unwrap().text(), "8");
    }

    #[test]
    fn what_does_not_work_says_why() {
        for (line, trouble) in [("", "Unfinished"), ("2+", "Unfinished"), ("sin", "Unfinished"), ("2E", "Unfinished"), ("5/0", "ByZero"), ("0^-1", "ByZero"), ("5 mod 0", "ByZero"), ("\u{221A}(-1)", "NoResult"), ("171!", "TooLarge"), ("1.5!", "NoResult"), ("10^400", "TooLarge"), ("2+*3", "Unclear"), ("1.2.3", "Unclear"), ("x", "Unclear"), ("3)", "Unclear"), ("ln(0)", "NoResult")] {
            assert_eq!(text(line), trouble, "{line}");
        }
        assert_eq!(text(&"(".repeat(5000)), "TooLarge");
    }
}
