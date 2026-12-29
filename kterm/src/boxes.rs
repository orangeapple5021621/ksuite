//! Lines, blocks and arrows that programs build their screens from. Fonts leave gaps between them, so
//! they are drawn to fit the cell exactly.

/// How many pieces a pixel is cut into each way, for smooth edges.
const FINE: i32 = 4;

/// Left, up, right and down of a line: 0 nothing, 1 thin, 2 thick, 3 double.
fn arms(c: u32) -> [u8; 4] {
    const TABLE: [u16; 116] = [
        0x0011, 0x0021, 0x0012, 0x0022, 0x1001, 0x2001, 0x1002, 0x2002, 0x0110, 0x0120, 0x0210, 0x0220, 0x1100, 0x2100, 0x1200, 0x2200, // 250C
        0x0111, 0x0121, 0x0211, 0x0112, 0x0212, 0x0221, 0x0122, 0x0222, 0x1101, 0x2101, 0x1201, 0x1102, 0x1202, 0x2201, 0x2102, 0x2202, // 251C
        0x1011, 0x2011, 0x1021, 0x2021, 0x1012, 0x2012, 0x1022, 0x2022, 0x1110, 0x2110, 0x1120, 0x2120, 0x1210, 0x2210, 0x1220, 0x2220, // 252C
        0x1111, 0x2111, 0x1121, 0x2121, 0x1211, 0x1112, 0x1212, 0x2211, 0x1221, 0x2112, 0x1122, 0x2221, 0x2122, 0x2212, 0x1222, 0x2222, // 253C
        0, 0, 0, 0, 0x3030, 0x0303, 0x0031, 0x0013, 0x0033, 0x3001, 0x1003, 0x3003, 0x0130, 0x0310, 0x0330, 0x3100, // 254C
        0x1300, 0x3300, 0x0131, 0x0313, 0x0333, 0x3101, 0x1303, 0x3303, 0x3031, 0x1013, 0x3033, 0x3130, 0x1310, 0x3330, 0x3131, 0x1313, // 255C
        0x3333, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x0100, 0x0010, 0x0001, 0x2000, 0x0200, 0x0020, 0x0002, // 256C
        0x1020, 0x0102, 0x2010, 0x0201, // 257C
    ];
    let row = match c {
        0x2500 => 0x1010,
        0x2501 => 0x2020,
        0x2502 => 0x0101,
        0x2503 => 0x0202,
        0x250C..=0x257F => TABLE[(c - 0x250C) as usize],
        _ => 0,
    };
    [12, 8, 4, 0].map(|shift| (row >> shift & 15) as u8)
}

/// The coverage of every pixel of a cell that is `w` by `h`, for the characters that are drawn here.
pub fn draw(c: char, w: i32, h: i32) -> Option<Vec<u8>> {
    let (wide, high) = (w as f32, h as f32);
    let thin = (high / 15.0).round().max(1.0);
    let code = c as u32;
    let mask = match code {
        0x2504..=0x250B | 0x254C..=0x254F => {
            let (parts, thick, upright) = match code {
                0x254C..=0x254F => (2.0, code & 1 == 1, code >= 0x254E),
                _ => (if code < 0x2508 { 3.0 } else { 4.0 }, code & 1 == 1, code & 2 == 2),
            };
            let line = if thick { thin * 2.0 } else { thin };
            paint(w, h, |x, y| {
                let (along, across, long, short) = if upright { (y, x, high, wide) } else { (x, y, wide, high) };
                let from = ((short - line) / 2.0).round();
                (from..from + line).contains(&across) && (along * parts / long).fract() < 0.6
            })
        }
        0x256D..=0x2570 => {
            // The bend looks at the right or left, and at the bottom or top.
            let (right, down) = (code == 0x256D || code == 0x2570, code <= 0x256E);
            let (from_x, from_y) = (((wide - thin) / 2.0).round(), ((high - thin) / 2.0).round());
            let (cx, cy) = (from_x + thin / 2.0, from_y + thin / 2.0);
            let bend = cx.min(wide - cx).min(high / 2.0);
            paint(w, h, |x, y| {
                let (x, y) = (if right { x - cx } else { cx - x }, if down { y - cy } else { cy - y });
                if x < bend && y < bend {
                    let away = ((x - bend).powi(2) + (y - bend).powi(2)).sqrt();
                    (away - bend).abs() <= thin / 2.0
                } else {
                    (x.abs() <= thin / 2.0 && y >= bend) || (y.abs() <= thin / 2.0 && x >= bend)
                }
            })
        }
        0x2571..=0x2573 => {
            let long = (wide * wide + high * high).sqrt();
            let near = |x: f32, y: f32| ((x * high + y * wide - wide * high) / long).abs() <= thin * 0.6;
            paint(w, h, |x, y| (code != 0x2572 && near(x, y)) || (code != 0x2571 && near(wide - x, y)))
        }
        0x2500..=0x257F => lines(arms(code), w, h, thin),
        0x2580..=0x259F => {
            let eighth = |of: f32, n: u32| (of * n as f32 / 8.0).round();
            let quarters: u32 = match code {
                0x2596 => 4,
                0x2597 => 8,
                0x2598 => 1,
                0x2599 => 13,
                0x259A => 9,
                0x259B => 7,
                0x259C => 11,
                0x259D => 2,
                0x259E => 6,
                0x259F => 14,
                _ => 0,
            };
            let (middle, half) = (eighth(wide, 4), eighth(high, 4));
            match code {
                0x2580 => paint(w, h, |_, y| y < half),
                0x2581..=0x2588 => paint(w, h, |_, y| y >= high - eighth(high, code - 0x2580)),
                0x2589..=0x258F => paint(w, h, |x, _| x < eighth(wide, 0x2590 - code)),
                0x2590 => paint(w, h, |x, _| x >= middle),
                0x2591..=0x2593 => vec![[64, 128, 191][(code - 0x2591) as usize]; (w * h) as usize],
                0x2594 => paint(w, h, |_, y| y < eighth(high, 1).max(1.0)),
                0x2595 => paint(w, h, |x, _| x >= wide - eighth(wide, 1).max(1.0)),
                _ => paint(w, h, |x, y| quarters >> ((x >= middle) as u32 + (y >= half) as u32 * 2) & 1 == 1),
            }
        }
        0x2800..=0x28FF => {
            const DOTS: [(f32, f32); 8] = [(0.0, 0.0), (0.0, 1.0), (0.0, 2.0), (1.0, 0.0), (1.0, 1.0), (1.0, 2.0), (0.0, 3.0), (1.0, 3.0)];
            let size = (wide / 5.0).min(high / 10.0).max(0.7);
            paint(w, h, |x, y| {
                DOTS.iter().enumerate().filter(|(bit, _)| (code - 0x2800) >> bit & 1 == 1).any(|(_, (column, row))| {
                    let (dx, dy) = (x - wide * (0.25 + column * 0.5), y - high * (0.125 + row * 0.25));
                    dx * dx + dy * dy <= size * size
                })
            })
        }
        0x1FB00..=0x1FB3B => {
            // Six fields; the two halves have characters of their own and are left out.
            let n = code - 0x1FB00 + 1;
            let fields = n + (n >= 21) as u32 + (n >= 41) as u32;
            paint(w, h, |x, y| fields >> ((x >= (wide / 2.0).round()) as u32 + ((y * 3.0 / high) as u32).min(2) * 2) & 1 == 1)
        }
        0xE0B0..=0xE0B7 => {
            let (left, thin_line) = (code & 2 == 2, code & 1 == 1);
            let half = high / 2.0;
            let edge = |y: f32| {
                let away = (y - half).abs() / half;
                wide * if code < 0xE0B4 { 1.0 - away } else { (1.0 - away * away).max(0.0).sqrt() }
            };
            paint(w, h, |x, y| {
                let x = if left { wide - x } else { x };
                x <= edge(y) && (!thin_line || x >= edge(y) - thin * 1.5)
            })
        }
        0xE0B8 | 0xE0BA | 0xE0BC | 0xE0BE => {
            let (right, top) = (code & 2 == 2, code >= 0xE0BC);
            paint(w, h, |x, y| {
                let (x, y) = (if right { wide - x } else { x }, if top { high - y } else { y });
                x / wide <= y / high
            })
        }
        _ => return None,
    };
    Some(mask)
}

/// Arms that meet in the middle of the cell. A double arm is a thick one with its middle taken out.
fn lines([left, up, right, down]: [u8; 4], w: i32, h: i32, thin: f32) -> Vec<u8> {
    let (wide, high) = (w as f32, h as f32);
    let across = |size: f32, kind: u8| {
        let line = [0.0, thin, thin * 2.0, thin * 3.0][kind as usize];
        let from = ((size - line) / 2.0).round();
        (from, from + line)
    };
    // How far an arm reaches past the middle, given the arms it meets.
    let reach = |other: u8, sides: (u8, u8)| match (other > 0, sides.0.max(sides.1)) {
        (true, _) | (_, 0) => 0.0,
        (_, 3) if sides.0 == sides.1 => -thin / 2.0,
        (_, 1) => thin / 2.0,
        (_, 2) => thin,
        _ => thin * 1.5,
    };
    let solid = |kind: u8, back: f32, along: f32, across_at: f32, size: f32| {
        let (from, to) = across(size, kind);
        kind > 0 && along >= -back - 0.01 && across_at >= from && across_at < to
    };
    let hole = |kind: u8, meets: (u8, u8), other: u8, along: f32, across_at: f32, size: f32| {
        let (from, _) = across(size, 3);
        let begins = if meets.0 == 3 || meets.1 == 3 || other == 3 { -thin / 2.0 } else { thin / 2.0 };
        kind == 3 && along >= begins - 0.01 && across_at >= from + thin && across_at < from + thin * 2.0
    };
    let middle = |size: f32| ((size - thin) / 2.0).round() + thin / 2.0;
    let (cx, cy) = (middle(wide), middle(high));
    let (upright, flat) = ((up, down), (left, right));
    paint(w, h, |x, y| {
        let (back_h, back_v) = (|other| reach(other, upright), |other| reach(other, flat));
        let double = |kind: u8, other: u8, back: f32| if kind == 3 && other == 0 && back < 0.0 { 0.0 } else { back };
        let light = |kind: u8| kind != 3;
        let cut = hole(left, upright, right, cx - x, y, high) || hole(right, upright, left, x - cx, y, high) || hole(up, flat, down, cy - y, x, wide) || hole(down, flat, up, y - cy, x, wide);
        let arms = [
            (left, double(left, right, back_h(right)), cx - x, y, high),
            (right, double(right, left, back_h(left)), x - cx, y, high),
            (up, double(up, down, back_v(down)), cy - y, x, wide),
            (down, double(down, up, back_v(up)), y - cy, x, wide),
        ];
        arms.iter().any(|(kind, back, along, at, size)| (light(*kind) || !cut) && solid(*kind, *back, *along, *at, *size))
    })
}

fn paint(w: i32, h: i32, inside: impl Fn(f32, f32) -> bool) -> Vec<u8> {
    let part = |i: i32| (i as f32 + 0.5) / FINE as f32;
    let pixel = |x: i32, y: i32| {
        let hits = (0..FINE * FINE).filter(|i| inside(x as f32 + part(i % FINE), y as f32 + part(i / FINE))).count();
        (hits * 255 / (FINE * FINE) as usize) as u8
    };
    (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| pixel(x, y)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether a character touches the left, upper, right and lower edge of its cell.
    fn edges(c: char, w: i32, h: i32) -> [bool; 4] {
        let mask = draw(c, w, h).unwrap();
        let at = |x: i32, y: i32| mask[(y * w + x) as usize] > 100;
        [(0..h).any(|y| at(0, y)), (0..w).any(|x| at(x, 0)), (0..h).any(|y| at(w - 1, y)), (0..w).any(|x| at(x, h - 1))]
    }

    #[test]
    fn every_line_reaches_its_neighbours() {
        for (w, h) in [(8, 17), (9, 20), (11, 24), (16, 33)] {
            for code in 0x2500..=0x257Fu32 {
                let c = char::from_u32(code).unwrap();
                let arms = arms(code);
                if arms != [0; 4] {
                    assert_eq!(edges(c, w, h), arms.map(|arm| arm > 0), "{c} in {w}x{h}");
                }
            }
            for (c, wanted) in [('╭', [false, false, true, true]), ('╮', [true, false, false, true]), ('╯', [true, true, false, false]), ('╰', [false, true, true, false]), ('█', [true; 4])] {
                assert_eq!(edges(c, w, h), wanted, "{c}");
            }
        }
    }

    #[test]
    fn the_same_line_is_in_the_same_place_in_every_character() {
        let (w, h) = (9, 20);
        let column = |c: char, x: i32| -> Vec<u8> { let mask = draw(c, w, h).unwrap(); (0..h).map(|y| mask[(y * w + x) as usize]).collect() };
        let row = |c: char, y: i32| draw(c, w, h).unwrap()[(y * w) as usize..((y + 1) * w) as usize].to_vec();
        for c in "┌├┬┼└┴╭╰┎╓╟╫╥".chars() {
            assert_eq!(column(c, w - 1), column('─', w - 1), "{c}");
        }
        for c in "╔╠╦╬╚╩╒╞╪╤".chars() {
            assert_eq!(column(c, w - 1), column('═', w - 1), "{c}");
        }
        for c in "┌┐├┤┬┼╭╮╒╕╞╡╤╪┍┑".chars() {
            assert_eq!(row(c, h - 1), row('│', h - 1), "{c}");
        }
        for c in "╔╗╠╣╦╬╓╖╟╢╥╫".chars() {
            assert_eq!(row(c, h - 1), row('║', h - 1), "{c}");
        }
        assert!(draw('a', w, h).is_none() && draw('▓', w, h).unwrap().iter().all(|a| *a == 191));
    }

    #[test]
    #[ignore]
    fn show() {
        for c in "╔╦╒╤╓╥╠╬╪╫╞╟".chars() {
            println!("{c}");
            draw(c, 14, 20).unwrap().chunks(14).for_each(|row| println!("{}", row.iter().map(|a| [' ', '.', '+', '#'][*a as usize / 64]).collect::<String>()));
        }
    }
}
