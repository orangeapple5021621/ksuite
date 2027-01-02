//! Outlines and places of letters, put in order by the kit.

use crate::letters::Font;
use crate::path::{curve, Path, Point};
use kit::outlines::{outline, Cell, Look, Step};

/// The cells count in units of the whole text.
struct Row {
    top: f32,
    left: f32,
    w: f32,
    from: usize,
    to: usize,
    cells: Vec<Cell>,
}

/// Text that has found its place; 0, 0 is where it was begun, at the top of the first line.
pub struct Block {
    rows: Vec<Row>,
    /// How high letters are, and how far it is from one line to the next.
    high: f32,
    down: f32,
    pub path: Path,
    pub w: f32,
    pub h: f32,
}

/// Places in `text` count its UTF-16 units.
pub fn lay(text: &[u16], font: &Font) -> Result<Block, std::convert::Infallible> {
    let look = Look { family: &font.family, size: font.size, is_bold: font.bold, is_slanted: font.italic, apart: font.apart };
    let (mut rows, mut lines, mut from) = (Vec::new(), Vec::new(), 0);
    for part in text.split(|unit| *unit == b'\n' as u16) {
        let row = String::from_utf16_lossy(part);
        // Which unit a byte of it belongs to.
        let mut units: Vec<usize> = row.chars().scan(from, |at, c| {
            let own = *at;
            *at += c.len_utf16();
            Some(std::iter::repeat_n(own, c.len_utf8()))
        }).flatten().collect();
        units.push(from + part.len());
        let line = outline(&row, &look);
        let cells = line.cells.iter().map(|cell| Cell { from: units[cell.from], to: units[cell.to], ..*cell }).collect();
        rows.push(Row { top: 0.0, left: 0.0, w: line.w, from, to: from + part.len(), cells });
        lines.push(line);
        from += part.len() + 1;
    }
    let high = lines.iter().map(|line| line.h).fold(1.0, f32::max);
    let (w, down) = (rows.iter().map(|row| row.w).fold(0.0, f32::max), high * font.lines);
    let mut path = Path::default();
    for (number, (row, line)) in rows.iter_mut().zip(&lines).enumerate() {
        (row.top, row.left) = (number as f32 * down, -row.w * font.side.min(2) as f32 / 2.0);
        let at = |p: Point| (p.0 + row.left, p.1 + row.top);
        for step in &line.steps {
            match (*step, path.0.last_mut()) {
                (Step::Move(to), _) => path.0.push(vec![at(to)]),
                (Step::Line(to), Some(last)) => last.push(at(to)),
                (Step::Curve(a, b, to), Some(last)) => last.extend(curve(last[last.len() - 1], at(a), at(b), at(to))),
                _ => {}
            }
        }
        for (top, thick) in [(font.under, line.under), (font.strike, line.strike)].into_iter().filter_map(|(is_on, bar)| (is_on && row.w > 0.0).then_some(bar)) {
            let bottom = top + thick.max(1.0);
            path.0.push([(0.0, top), (row.w, top), (row.w, bottom), (0.0, bottom)].map(at).to_vec());
        }
    }
    let h = down * (rows.len() - 1) as f32 + high.max(down);
    Ok(Block { rows, high, down, path, w, h })
}

impl Row {
    /// How far to the right the caret stands before a unit.
    fn x(&self, at: usize) -> f32 {
        let Some(cell) = self.cells.iter().find(|cell| (cell.from..cell.to).contains(&at)) else {
            let last = self.cells.iter().max_by_key(|cell| cell.to);
            return self.left + last.map_or(0.0, |cell| if cell.is_back { cell.x } else { cell.x + cell.w });
        };
        let part = (at - cell.from) as f32 / (cell.to - cell.from) as f32;
        self.left + cell.x + cell.w * if cell.is_back { 1.0 - part } else { part }
    }
}

impl Block {
    /// Where the caret stands before a unit: its upper end and how high it is.
    pub fn caret(&self, at: usize) -> (f32, f32, f32) {
        let row = self.rows.iter().find(|row| at <= row.to).unwrap_or(&self.rows[self.rows.len() - 1]);
        (row.x(at), row.top, self.high)
    }

    /// The place in the text that is closest to a point.
    pub fn at(&self, (x, y): Point) -> usize {
        let row = &self.rows[((y / self.down.max(1.0)).max(0.0) as usize).min(self.rows.len() - 1)];
        let ends = row.cells.iter().flat_map(|cell| [cell.from, cell.to]).chain([row.from]);
        ends.min_by(|a, b| (row.x(*a) - x).abs().total_cmp(&(row.x(*b) - x).abs())).unwrap_or(row.from)
    }

    /// The rectangles that cover a part of the text: left, top, width, height.
    pub fn marks(&self, from: usize, to: usize) -> Vec<(f32, f32, f32, f32)> {
        let mut all: Vec<(f32, f32, f32, f32)> = Vec::new();
        for row in self.rows.iter().filter(|row| from <= row.to && to > row.from) {
            let before = all.len();
            for cell in row.cells.iter().filter(|cell| cell.from < to && cell.to > from) {
                let (a, b) = (from.max(cell.from), to.min(cell.to));
                let part = |at: usize| (at - cell.from) as f32 / (cell.to - cell.from) as f32;
                let (start, wide) = (if cell.is_back { 1.0 - part(b) } else { part(a) }, part(b) - part(a));
                let (left, wide) = (row.left + cell.x + cell.w * start, cell.w * wide);
                match all[before..].last_mut() {
                    Some(last) if (last.0 + last.2 - left).abs() < 0.5 => last.2 += wide,
                    _ => all.push((left, row.top, wide, self.high)),
                }
            }
        }
        all
    }
}
