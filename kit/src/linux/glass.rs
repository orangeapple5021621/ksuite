//! Where a picture is painted, so that the desktop blurs what lies behind it there and nowhere else, and clicks beside it
//! reach what they seem to hit.

use crate::canvas::Canvas;

/// What is fainter than this, such as the edge of a shadow, has nothing blurred behind it.
const FAINT: u32 = 60;
/// Corners are rounded in steps of so many lines.
const STEP: usize = 2;

/// Left, top, width and height in real pixels.
pub type Piece = (i32, i32, i32, i32);

/// Where something has to be blurred behind it.
pub fn pieces(canvas: &Canvas) -> Vec<Piece> {
    walk(canvas, spans)
}

/// Where it takes clicks: from the first to the last point of every line that is not fully clear.
pub fn reach(canvas: &Canvas) -> Vec<Piece> {
    walk(canvas, |line| {
        let ends = line.iter().position(|p| *p != 0).zip(line.iter().rposition(|p| *p != 0));
        ends.map(|(first, last)| (first as i32, (last - first) as i32 + 1)).into_iter().collect()
    })
}

fn walk(canvas: &Canvas, spans: fn(&[u32]) -> Vec<(i32, i32)>) -> Vec<Piece> {
    let (w, h) = canvas.real_size();
    if w < 1 || h < 1 {
        return Vec::new();
    }
    let lines = canvas.whole().chunks_exact(w as usize);
    found(lines.step_by(STEP), h, spans)
}

fn found<'a>(lines: impl Iterator<Item = &'a [u32]>, h: i32, spans: fn(&[u32]) -> Vec<(i32, i32)>) -> Vec<Piece> {
    let (mut done, mut open) = (Vec::new(), Vec::<Piece>::new());
    for (line, y) in lines.zip((0..).step_by(STEP)) {
        let spans = spans(line);
        let goes_on = spans.len() == open.len() && spans.iter().zip(&open).all(|(new, old)| *new == (old.0, old.2));
        if !goes_on {
            done.append(&mut open);
            open.extend(spans.iter().map(|(x, w)| (*x, y, *w, 0)));
        }
        open.iter_mut().for_each(|piece| piece.3 = (y + STEP as i32).min(h) - piece.1);
    }
    done.append(&mut open);
    done
}

/// Where a line is painted: from where, and how far.
fn spans(line: &[u32]) -> Vec<(i32, i32)> {
    let (mut all, mut at) = (Vec::new(), 0);
    while let Some(start) = line[at..].iter().position(|p| p >> 24 >= FAINT) {
        let start = at + start;
        let long = line[start..].iter().position(|p| p >> 24 < FAINT).unwrap_or(line.len() - start);
        all.push((start as i32, long as i32));
        at = start + long;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painted_places_are_found() {
        const X: u32 = 0x9000_0000;
        let picture = [[0, X, X, 0, 0, X], [0, X, X, 0, 0, X], [X, X, X, X, 0, X], [0; 6], [X; 6], [X; 6], [X; 6]];
        assert_eq!(found(picture.iter().step_by(STEP).map(|line| &line[..]), 7, spans), [(1, 0, 2, 2), (5, 0, 1, 2), (0, 2, 4, 2), (5, 2, 1, 2), (0, 4, 6, 3)]);
        assert!(found([[0x1000_0000; 4]].iter().map(|line| &line[..]), 1, spans).is_empty());
    }
}
