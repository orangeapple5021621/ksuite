//! Turns drawings into letters: finds the outline of what is dark, and writes a TrueType font with all of them.

use std::collections::HashMap;

/// How many points a drawing has on each side.
pub const SIDE: usize = 256;
/// The square a letter is made in, and how much of it hangs below the line.
const EM: i16 = 2048;
const BELOW: i16 = 410;
const SCALE: f32 = EM as f32 / SIDE as f32;
/// How far an outline may stray from the drawing, in points of it.
const SLACK: f32 = 0.3;
const NAME: &str = "K Suite Characters";

/// How dark each point of a drawing is, from 0 to 1, line by line.
pub struct Drawing(pub Vec<f32>);

type Point = (f32, f32);

impl Drawing {
    fn at(&self, x: i32, y: i32) -> f32 {
        let inside = |at: i32| (0..SIDE as i32).contains(&at);
        if inside(x) && inside(y) { self.0[y as usize * SIDE + x as usize] } else { 0.0 }
    }

    /// Closed lines around everything that is darker than half, which lies to their right.
    fn outlines(&self) -> Vec<Vec<Point>> {
        // Every line crosses from one side of a cell of four points to another.
        const TOP: u8 = 0;
        const RIGHT: u8 = 1;
        const BOTTOM: u8 = 2;
        const LEFT: u8 = 3;
        const WAYS: [&[(u8, u8)]; 16] = [
            &[], &[(TOP, LEFT)], &[(RIGHT, TOP)], &[(RIGHT, LEFT)],
            &[(BOTTOM, RIGHT)], &[(TOP, LEFT), (BOTTOM, RIGHT)], &[(BOTTOM, TOP)], &[(BOTTOM, LEFT)],
            &[(LEFT, BOTTOM)], &[(TOP, BOTTOM)], &[(RIGHT, TOP), (LEFT, BOTTOM)], &[(RIGHT, BOTTOM)],
            &[(LEFT, RIGHT)], &[(TOP, RIGHT)], &[(LEFT, TOP)], &[],
        ];
        let side = |x: i32, y: i32, which: u8| match which {
            TOP => (x, y, false),
            RIGHT => (x + 1, y, true),
            BOTTOM => (x, y + 1, false),
            _ => (x, y, true),
        };
        let mut next = HashMap::new();
        for y in -1..SIDE as i32 {
            for x in -1..SIDE as i32 {
                let dark = [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)].iter().enumerate().fold(0, |all, (i, (x, y))| all | ((self.at(*x, *y) >= 0.5) as usize) << i);
                for (from, to) in WAYS[dark] {
                    next.insert(side(x, y, *from), side(x, y, *to));
                }
            }
        }
        let place = |(x, y, is_down): (i32, i32, bool)| {
            let (here, there) = (self.at(x, y), if is_down { self.at(x, y + 1) } else { self.at(x + 1, y) });
            let part = if here == there { 0.5 } else { ((0.5 - here) / (there - here)).clamp(0.0, 1.0) };
            if is_down { (x as f32 + 0.5, y as f32 + part + 0.5) } else { (x as f32 + part + 0.5, y as f32 + 0.5) }
        };
        let mut starts: Vec<_> = next.keys().copied().collect();
        starts.sort_unstable();
        let mut outlines = Vec::new();
        for start in starts {
            let (mut line, mut at) = (Vec::new(), start);
            while let Some(to) = next.remove(&at) {
                line.push(place(at));
                at = to;
            }
            if line.len() > 2 {
                outlines.push(simpler(&line));
            }
        }
        outlines.retain(|line| line.len() > 2);
        outlines
    }
}

/// Leaves out points of a closed line that hardly change it.
fn simpler(line: &[Point]) -> Vec<Point> {
    let far = |from: Point, to: &Point| (from.0 - to.0).hypot(from.1 - to.1);
    let across = (0..line.len()).max_by(|a, b| far(line[0], &line[*a]).total_cmp(&far(line[0], &line[*b]))).unwrap_or(0);
    let round: Vec<Point> = line.iter().copied().chain([line[0]]).collect();
    let mut kept = vec![false; round.len()];
    let mut parts = vec![(0, across), (across, line.len())];
    while let Some((from, to)) = parts.pop() {
        (kept[from], kept[to]) = (true, true);
        let (a, b) = (round[from], round[to]);
        let length = far(a, &b).max(1e-6);
        let stray = |p: &Point| ((b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)).abs() / length;
        let widest = (from + 1..to).map(|i| (i, stray(&round[i]))).max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, _)) = widest.filter(|(_, stray)| *stray > SLACK) {
            parts.extend([(from, at), (at, to)]);
        }
    }
    (0..line.len()).filter(|i| kept[*i]).map(|i| round[i]).collect()
}

/// One letter as a font keeps it, with its box. Nothing if there is nothing to see.
fn glyph(drawing: &Drawing) -> (Vec<u8>, [i16; 4], usize, usize) {
    let lines: Vec<Vec<(i16, i16)>> = drawing.outlines().iter().map(|line| {
        line.iter().map(|(x, y)| ((x * SCALE).round() as i16, EM - BELOW - (y * SCALE).round() as i16)).collect()
    }).collect();
    let points: Vec<(i16, i16)> = lines.concat();
    if points.is_empty() {
        return (Vec::new(), [0; 4], 0, 0);
    }
    let edge = |of: fn(&(i16, i16)) -> i16| (points.iter().map(of).min().unwrap_or(0), points.iter().map(of).max().unwrap_or(0));
    let ((left, right), (low, high)) = (edge(|p| p.0), edge(|p| p.1));
    let mut out = Bytes::default();
    out.signed(&[lines.len() as i16, left, low, right, high]);
    let mut end = -1i32;
    for line in &lines {
        end += line.len() as i32;
        out.short(&[end as u16]);
    }
    out.short(&[0]);
    // Every point is a corner, written with two bytes in each direction.
    out.0.extend(std::iter::repeat_n(1u8, points.len()));
    for of in [|p: &(i16, i16)| p.0, |p: &(i16, i16)| p.1] {
        let mut before = 0;
        for point in &points {
            out.signed(&[of(point) - before]);
            before = of(point);
        }
    }
    (out.0, [left, low, right, high], points.len(), lines.len())
}

#[derive(Default)]
struct Bytes(Vec<u8>);

impl Bytes {
    fn short(&mut self, all: &[u16]) {
        self.0.extend(all.iter().flat_map(|value| value.to_be_bytes()));
    }

    fn signed(&mut self, all: &[i16]) {
        self.0.extend(all.iter().flat_map(|value| value.to_be_bytes()));
    }

    fn long(&mut self, all: &[u32]) {
        self.0.extend(all.iter().flat_map(|value| value.to_be_bytes()));
    }
}

/// A font with these letters. They have to be in order.
pub fn font(letters: &[(char, Drawing)]) -> Vec<u8> {
    let count = letters.len() as u16 + 1;
    let (mut shapes, mut places, mut metrics) = (Vec::new(), Bytes::default(), Bytes::default());
    let (mut most, mut whole) = ((0, 0), [0i16; 4]);
    // The first one stands for letters that are not there.
    places.long(&[0, 0]);
    metrics.short(&[EM as u16, 0]);
    for (_, drawing) in letters {
        let (shape, edges, points, lines) = glyph(drawing);
        shapes.extend(shape);
        shapes.resize(shapes.len().next_multiple_of(4), 0);
        places.long(&[shapes.len() as u32]);
        metrics.short(&[EM as u16]);
        metrics.signed(&[edges[0]]);
        most = (points.max(most.0), lines.max(most.1));
        whole = [whole[0].min(edges[0]), whole[1].min(edges[1]), whole[2].max(edges[2]), whole[3].max(edges[3])];
    }
    if shapes.is_empty() {
        shapes = vec![0; 4];
    }

    let mut head = Bytes::default();
    head.long(&[0x0001_0000, 0x0001_0000, 0, 0x5F0F_3CF5]);
    head.short(&[0x000B, EM as u16]);
    head.long(&[0, 0, 0, 0]);
    head.signed(&whole);
    head.short(&[0, 8, 2, 1, 0]);

    let mut across = Bytes::default();
    across.long(&[0x0001_0000]);
    across.signed(&[EM - BELOW, -BELOW, 0, EM, 0, 0, whole[2], 1, 0, 0, 0, 0, 0, 0, 0]);
    across.short(&[count]);

    let mut limits = Bytes::default();
    limits.long(&[0x0001_0000]);
    limits.short(&[count, most.0 as u16, most.1 as u16, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);

    let (first, last) = (letters.first().map_or(0, |one| one.0 as u16), letters.last().map_or(0, |one| one.0 as u16));
    let mut about = Bytes::default();
    about.short(&[3, EM as u16, 400, 5, 0, 1024, 1024, 0, 256, 1024, 1024, 0, 512, 100, 500, 0, 0, 0, 0, 0, 0]);
    // The part of Unicode that is left to everybody.
    about.long(&[0, 1 << 28, 0, 0]);
    about.0.extend(b"KSUI");
    about.short(&[0x40, first, last]);
    about.signed(&[EM - BELOW, -BELOW, 0]);
    about.short(&[(EM - BELOW) as u16, BELOW as u16]);
    about.long(&[1, 0]);
    about.short(&[1000, 1400, 0, 32, 0]);

    let mut simple = Bytes::default();
    simple.long(&[0x0003_0000, 0, 0, 0, 0, 0, 0, 0]);

    let tables = [
        (*b"OS/2", about.0),
        (*b"cmap", numbers(letters.iter().map(|one| one.0 as u16))),
        (*b"glyf", shapes),
        (*b"head", head.0),
        (*b"hhea", across.0),
        (*b"hmtx", metrics.0),
        (*b"loca", places.0),
        (*b"maxp", limits.0),
        (*b"name", names()),
        (*b"post", simple.0),
    ];
    joined(&tables)
}

/// Which shape belongs to which number of Unicode. The shapes stand in the same order.
fn numbers(letters: impl ExactSizeIterator<Item = u16>) -> Vec<u8> {
    let count = letters.len() as u16 + 1;
    let step = count.ilog2() as u16;
    let ends: Vec<u16> = letters.chain([0xFFFF]).collect();
    let shifts: Vec<u16> = (1..).zip(&ends).map(|(shape, letter): (u16, _)| if *letter == 0xFFFF { 1 } else { shape.wrapping_sub(*letter) }).collect();
    let mut out = Bytes::default();
    out.short(&[0, 1, 3, 1]);
    out.long(&[12]);
    out.short(&[4, 16 + count * 8, 0, count * 2, 2 << step, step, count * 2 - (2 << step)]);
    out.short(&ends);
    out.short(&[0]);
    out.short(&ends);
    out.short(&shifts);
    out.short(&vec![0; count as usize]);
    out.0
}

fn names() -> Vec<u8> {
    let texts = [(1, NAME), (2, "Regular"), (3, NAME), (4, NAME), (5, "Version 1.0"), (6, "KSuiteCharacters")];
    let (mut list, mut words) = (Bytes::default(), Bytes::default());
    list.short(&[0, texts.len() as u16, 6 + 12 * texts.len() as u16]);
    for (which, text) in texts {
        let units: Vec<u16> = text.encode_utf16().collect();
        list.short(&[3, 1, 0x409, which, units.len() as u16 * 2, words.0.len() as u16]);
        words.short(&units);
    }
    [list.0, words.0].concat()
}

fn sum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0, |all, part| all.wrapping_add(part.iter().enumerate().fold(0, |word, (i, byte)| word | (*byte as u32) << (24 - i * 8))))
}

fn joined(tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let count = tables.len() as u16;
    let step = count.ilog2() as u16;
    let mut out = Bytes::default();
    out.long(&[0x0001_0000]);
    out.short(&[count, 16 << step, step, count * 16 - (16 << step)]);
    let mut at = 12 + tables.len() * 16;
    let mut head = 0;
    for (name, table) in tables {
        if name == b"head" {
            head = at;
        }
        out.0.extend(name);
        out.long(&[sum(table), at as u32, table.len() as u32]);
        at += table.len().next_multiple_of(4);
    }
    for (_, table) in tables {
        out.0.extend(table);
        out.0.resize(out.0.len().next_multiple_of(4), 0);
    }
    let whole = 0xB1B0_AFBAu32.wrapping_sub(sum(&out.0));
    out.0[head + 8..head + 12].copy_from_slice(&whole.to_be_bytes());
    out.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(is_dark: impl Fn(f32, f32) -> bool) -> Drawing {
        Drawing((0..SIDE * SIDE).map(|i| is_dark((i % SIDE) as f32, (i / SIDE) as f32) as u8 as f32).collect())
    }

    /// Twice the area inside a line, negative where it goes round against the clock.
    fn area(line: &[Point]) -> f32 {
        (0..line.len()).map(|i| {
            let (a, b) = (line[i], line[(i + 1) % line.len()]);
            a.0 * b.1 - b.0 * a.1
        }).sum()
    }

    #[test]
    fn a_square_has_four_corners_and_a_ring_a_hole() {
        let square = drawing(|x, y| (50.0..100.0).contains(&x) && (60.0..90.0).contains(&y)).outlines();
        assert!(square.len() == 1 && (4..=8).contains(&square[0].len()), "{square:?}");
        assert!((area(&square[0]) / 2.0 - 1500.0).abs() < 90.0);
        let far = |i: usize| ((i % SIDE) as f32 - 128.0).hypot((i / SIDE) as f32 - 128.0);
        let ring = Drawing((0..SIDE * SIDE).map(|i| (100.5 - far(i)).clamp(0.0, 1.0) * (far(i) - 29.5).clamp(0.0, 1.0)).collect()).outlines();
        let mut areas: Vec<f32> = ring.iter().map(|line| area(line)).collect();
        areas.sort_by(f32::total_cmp);
        assert!(areas.len() == 2 && areas[0] < 0.0 && areas[1] > 0.0 && ring.iter().all(|line| line.len() < 90), "{areas:?}");
    }

    #[test]
    fn what_touches_the_edge_and_what_is_empty() {
        assert_eq!(drawing(|_, _| true).outlines().len(), 1);
        assert!(drawing(|_, _| false).outlines().is_empty());
        let chess = drawing(|x, y| (x as usize / 32 + y as usize / 32) % 2 == 0).outlines();
        assert!(!chess.is_empty() && chess.iter().map(|line| area(line)).sum::<f32>() > 0.0);
    }

    /// Windows itself reads the font and says how wide a letter is and whether it knows it.
    #[test]
    fn windows_takes_the_font() {
        use windows::core::*;
        use windows::Win32::Graphics::Gdi::*;
        let bytes = font(&[('\u{E000}', drawing(|x, y| (x - 128.0).hypot(y - 128.0) < 100.0)), ('\u{E001}', drawing(|_, _| false)), ('\u{E010}', drawing(|x, _| x < 20.0))]);
        assert_eq!(sum(&bytes), 0xB1B0_AFBA);
        unsafe {
            let count = 0u32;
            let font = AddFontMemResourceEx(bytes.as_ptr().cast(), bytes.len() as u32, None, &count);
            assert!(!font.is_invalid() && count == 1);
            let card = CreateCompatibleDC(None);
            let letters = CreateFontW(-100, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, DEFAULT_QUALITY, 0, &HSTRING::from(NAME));
            SelectObject(card, letters.into());
            let mut name = [0u16; 64];
            GetTextFaceW(card, Some(&mut name));
            assert_eq!(String::from_utf16_lossy(&name).trim_end_matches('\0'), NAME);
            let mut shapes = [0u16; 4];
            GetGlyphIndicesW(card, w!("\u{E000}\u{E001}\u{E010}A"), 4, shapes.as_mut_ptr(), GGI_MARK_NONEXISTING_GLYPHS);
            assert_eq!(shapes, [1, 2, 3, 0xFFFF]);
            let _ = DeleteDC(card);
            let _ = RemoveFontMemResourceEx(font);
        }
    }
}
