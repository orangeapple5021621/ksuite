//! Finds lines of letters that Windows' reader has passed over. It leaves out whole lines now and then, such as
//! numbers made of many ones, and whoever hides private things has to know about those as well.

use crate::grab::Shot;
use crate::read::{around, Word};
use kit::Rect;

/// So much darker or lighter than what is behind it is a letter.
const CONTRAST: i32 = 48;
/// Fewer signs beside each other than this say little.
const ENOUGH: usize = 6;

pub fn lines(shot: &Shot, read: &[Vec<Word>]) -> Vec<Rect> {
    let words: Vec<Rect> = read.iter().flatten().map(|word| word.place).collect();
    let mut heights: Vec<f32> = words.iter().map(|word| word.h).collect();
    heights.sort_by(f32::total_cmp);
    let tall = heights.get(heights.len() / 2).copied().unwrap_or(15.0).clamp(7.0, 90.0);
    let is_read = |sign: &Rect| words.iter().any(|word| word.has(sign.centre().0, sign.centre().1));
    let mut signs: Vec<Rect> = signs(shot, tall).into_iter().filter(|sign| !is_read(sign)).collect();
    signs.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut groups: Vec<(usize, Rect, Rect)> = Vec::new();
    for sign in signs {
        let follows = |last: &Rect| (last.bottom() - sign.bottom()).abs() <= tall * 0.2 && sign.x - last.right() <= tall * 1.3;
        match groups.iter_mut().filter(|(_, last, _)| follows(last)).min_by(|a, b| (sign.x - a.1.right()).total_cmp(&(sign.x - b.1.right()))) {
            Some((count, last, all)) => (*count, *last, *all) = (*count + 1, sign, around(*all, sign)),
            None => groups.push((1, sign, sign)),
        }
    }
    // A comma or a letter that hangs lower breaks a line in two.
    let mut found: Vec<Rect> = Vec::new();
    for (_, _, part) in groups.into_iter().filter(|(count, ..)| *count >= ENOUGH) {
        let continues = |line: &&mut Rect| (line.centre().1 - part.centre().1).abs() < tall * 0.4 && part.x - line.right() < tall * 4.0;
        match found.iter_mut().find(continues) {
            Some(line) => *line = around(*line, part),
            None => found.push(part),
        }
    }
    found
}

/// Everything that hangs together, stands out from what is behind it, and is about as large as a letter.
fn signs(shot: &Shot, tall: f32) -> Vec<Rect> {
    let (w, h) = (shot.w as usize, shot.h as usize);
    let light: Vec<u8> = shot.px.iter().map(|p| {
        let p = crate::save::on_white(*p);
        ((p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29 >> 8) as u8
    }).collect();
    let side = (tall * 2.0).ceil() as usize;
    let across = w.div_ceil(side);
    let behind = behind(&light, w, side);
    let mut ink: Vec<bool> = light.iter().enumerate().map(|(i, light)| (*light as i32 - behind[i / w / side * across + i % w / side]).abs() > CONTRAST).collect();
    let (mut found, mut open) = (Vec::new(), Vec::new());
    for start in 0..w * h {
        if !std::mem::take(&mut ink[start]) {
            continue;
        }
        let (mut left, mut top, mut right, mut bottom) = (start % w, start / w, start % w, start / w);
        open.push(start);
        while let Some(at) = open.pop() {
            let (x, y) = (at % w, at / w);
            (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
            for y in y.saturating_sub(1)..(y + 2).min(h) {
                for x in x.saturating_sub(1)..(x + 2).min(w) {
                    if std::mem::take(&mut ink[y * w + x]) {
                        open.push(y * w + x);
                    }
                }
            }
        }
        let sign = Rect::new(left as f32, top as f32, (right - left + 1) as f32, (bottom - top + 1) as f32);
        if (tall * 0.45..tall * 1.4).contains(&sign.h) && sign.w < tall * 1.6 {
            found.push(sign);
        }
    }
    found
}

/// The most common lightness around each square of the picture.
fn behind(light: &[u8], w: usize, side: usize) -> Vec<i32> {
    let (h, across) = (light.len() / w, w.div_ceil(side));
    let down = h.div_ceil(side);
    let mut counts = vec![[0u32; 32]; across * down];
    for (i, light) in light.iter().enumerate() {
        counts[i / w / side * across + i % w / side][(*light >> 3) as usize] += 1;
    }
    (0..across * down).map(|at| {
        let (column, row) = (at % across, at / across);
        let mut all = [0u32; 32];
        for row in row.saturating_sub(1)..(row + 2).min(down) {
            for column in column.saturating_sub(1)..(column + 2).min(across) {
                all.iter_mut().zip(counts[row * across + column]).for_each(|(sum, count)| *sum += count);
            }
        }
        let most = (0..32).max_by_key(|level| all[*level]).unwrap_or(0);
        most as i32 * 8 + 4
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::{Align, Canvas, Style, Text};

    fn written(all: &[(&str, f32, f32)], dark: bool) -> Shot {
        let (mut canvas, mut text) = (Canvas::exact(600, 200), Text::new());
        let (paper, ink) = if dark { (0x1E1F22, 0xE8E8EA) } else { (0xFFFFFF, 0x202124) };
        canvas.fill(Rect::new(0.0, 0.0, 600.0, 200.0), 0.0, kit::rgb(paper));
        for (words, x, y) in all {
            text.draw(&mut canvas, words, Style::ui(14.0, 400), (*x, *y), Align::Left, kit::rgb(ink));
        }
        Shot { w: 600, h: 200, px: canvas.pixels().to_vec() }
    }

    #[test]
    fn lines_that_nobody_read_are_found() {
        for dark in [false, true] {
            let shot = written(&[("Card 4111 1111 1111 1111, paid on Monday", 40.0, 50.0), ("ok", 40.0, 120.0)], dark);
            let found = lines(&shot, &[]);
            assert_eq!(found.len(), 1, "{found:?}");
            assert!(found[0].x < 44.0 && found[0].right() > 200.0 && found[0].has(100.0, 50.0));
            let read = [vec![Word { text: "Card and so on".into(), place: Rect::new(36.0, 38.0, 300.0, 24.0) }]];
            assert!(lines(&shot, &read).is_empty());
        }
    }

    #[test]
    fn pictures_and_signs_far_apart_are_no_lines() {
        let mut shot = written(&[], false);
        for (i, p) in shot.px.iter_mut().enumerate() {
            let (x, y) = (i as i32 % 600, i as i32 / 600);
            *p = 0xFF00_0000 | ((x * x / 90 + y * 3) as u32 & 255) << 8 | (y as u32 & 255);
        }
        assert!(lines(&shot, &[]).is_empty());
        let icons = written(&(0..9).map(|i| ("o", 40.0 + i as f32 * 60.0, 50.0)).collect::<Vec<_>>(), false);
        assert!(lines(&icons, &[]).is_empty());
    }
}
