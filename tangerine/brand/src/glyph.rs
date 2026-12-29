//! The fruit in one colour, for the small signs in menus and in the address bar. The engine draws these
//! from lists of numbers inside itself, and its pages from paths.

enum Step {
    Move([f32; 2]),
    /// Relative to where the pen is.
    Curve([f32; 6]),
    Close,
}
use Step::*;

const GRID: f32 = 24.0;
const FRUIT: [Step; 10] = [
    Move([12.0, 6.9]),
    Curve([4.86, 0.0, 8.8, 3.31, 8.8, 7.4]),
    Curve([0.0, 4.09, -3.94, 7.4, -8.8, 7.4]),
    Curve([-4.86, 0.0, -8.8, -3.31, -8.8, -7.4]),
    Curve([0.0, -4.09, 3.94, -7.4, 8.8, -7.4]),
    Close,
    Move([11.7, 5.5]),
    Curve([0.7, -2.7, 3.5, -4.2, 6.9, -3.6]),
    Curve([-0.9, 2.7, -3.7, 4.2, -6.9, 3.6]),
    Close,
];

/// The words for these steps inside the engine.
const MOVE_TO: u32 = 7;
const CURVE_BY: u32 = 18;
const CLOSE: u32 = 27;
const GRID_SIZE: u32 = 28;

/// The engine has seven logos inside, one of them twice.
pub const HOW_MANY: usize = 7;
/// How they begin, from the size of the grid on.
const LOGOS: [[u32; 6]; 6] = [
    [0x4170_0000, 0x07, 0x409d_70a4, 0x40f0_0000, 0x12, 0x0000_0000],
    [0x4200_0000, 0x07, 0x410d_1eb8, 0x4161_999a, 0x11, 0x4114_0000],
    [0x4180_0000, 0x07, 0x412e_e148, 0x40ac_28f6, 0x11, 0x4137_d70a],
    [0x4180_0000, 0x07, 0x40b0_0000, 0x4100_51ec, 0x12, 0x0000_0000],
    [0x4180_0000, 0x01, 0x07, 0x40c7_5c29, 0x411c_a3d7, 0x0a],
    [0x41c0_0000, 0x01, 0x07, 0x4112_e148, 0x416e_6666, 0x12],
];

fn words(size: f32) -> Vec<u32> {
    let scaled = |values: &[f32]| values.iter().map(|value| (value * size / GRID).to_bits()).collect::<Vec<_>>();
    FRUIT
        .iter()
        .flat_map(|step| match step {
            Move(to) => [vec![MOVE_TO], scaled(to)].concat(),
            Curve(by) => [vec![CURVE_BY], scaled(by)].concat(),
            Close => vec![CLOSE],
        })
        .collect()
}

pub fn path(size: f32) -> String {
    let scaled = |values: &[f32]| values.iter().map(|value| format!("{:.3}", value * size / GRID)).collect::<Vec<_>>().join(" ");
    FRUIT
        .iter()
        .map(|step| match step {
            Move(to) => format!("M{}", scaled(to)),
            Curve(by) => format!("c{}", scaled(by)),
            Close => "Z".into(),
        })
        .collect()
}

/// Puts the fruit where `engine` has its logos. Nothing may move in there, so what is left of a logo closes
/// the last line again and again. Tells how many were found.
pub fn draw_into(engine: &mut [u8]) -> usize {
    let word = |engine: &[u8], at: usize| engine.get(at..at + 4).map(|word| u32::from_le_bytes(word.try_into().unwrap()));
    let mut found = 0;
    for logo in LOGOS {
        let mark: Vec<u8> = [GRID_SIZE].iter().chain(&logo).flat_map(|word| word.to_le_bytes()).collect();
        let places: Vec<usize> = memchr::memmem::find_iter(engine, &mark).collect();
        for start in places {
            let first = start + 8;
            let end = (first..).step_by(4).find(|&at| word(engine, at).is_none_or(|word| word == GRID_SIZE)).unwrap();
            let last = (first..end).step_by(4).rev().find(|&at| word(engine, at) != Some(0)).unwrap_or(first);
            let new = words(f32::from_bits(logo[0]));
            if word(engine, last) != Some(CLOSE) || new.len() > (last - first) / 4 {
                continue;
            }
            for (at, word) in (first..=last).step_by(4).zip(new.into_iter().chain(std::iter::repeat(CLOSE))) {
                engine[at..at + 4].copy_from_slice(&word.to_le_bytes());
            }
            found += 1;
        }
    }
    found
}

/// The same sign in a page: the path inside of its group `chrome-product`.
pub fn draw_into_page(page: &str) -> Option<String> {
    let (before, sign) = page.split_once("id=\"chrome-product\"")?;
    let (kind, rest) = sign.split_once('>')?;
    let (_, after) = rest.split_once("</g>")?;
    let size = if kind.contains("0 0 16 16") { 16.0 } else { GRID };
    Some(format!("{before}id=\"chrome-product\"{kind}><path d=\"{}\"></path></g>{after}", path(size)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_logo_makes_room_for_the_fruit_and_keeps_its_length() {
        let mut engine: Vec<u32> = [&[5, 5, GRID_SIZE], &LOGOS[5][..], &[1; 60], &[CLOSE, 0, GRID_SIZE, 9]].concat();
        let mut bytes: Vec<u8> = engine.iter().flat_map(|word| word.to_le_bytes()).collect();
        assert_eq!(draw_into(&mut bytes), 1);
        let fruit = words(24.0);
        engine[4..4 + fruit.len()].copy_from_slice(&fruit);
        engine[4 + fruit.len()..70].fill(CLOSE);
        let now: Vec<u32> = bytes.chunks_exact(4).map(|word| u32::from_le_bytes(word.try_into().unwrap())).collect();
        assert_eq!(now, engine);
        assert_eq!(draw_into(&mut bytes), 0);
    }

    #[test]
    fn a_page_gets_the_sign_too() {
        let page = r#"<g id="a"></g><g id="chrome-product" viewBox="0 0 16 16"><path d="old"></path></g><g id="b"></g>"#;
        let new = draw_into_page(page).unwrap();
        assert!(new.starts_with(r#"<g id="a"></g><g id="chrome-product" viewBox="0 0 16 16"><path d="M8.000 4.600"#) && new.ends_with(r#"<g id="b"></g>"#) && !new.contains("old"));
        assert_eq!(draw_into_page("<g id=\"a\"></g>"), None);
    }
}
