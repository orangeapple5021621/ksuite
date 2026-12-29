//! Softening, fast at any width: three running averages come very close to a real Gaussian blur.

use crate::area;

/// Values that a blur can add up.
trait Sum: Copy + Send + Sync + Default {
    fn plus(&mut self, other: Self);
    fn minus(&mut self, other: Self);
    fn times(self, by: f32) -> Self;
}

impl Sum for f32 {
    fn plus(&mut self, other: Self) {
        *self += other;
    }

    fn minus(&mut self, other: Self) {
        *self -= other;
    }

    fn times(self, by: f32) -> Self {
        self * by
    }
}

impl Sum for [f32; 4] {
    fn plus(&mut self, other: Self) {
        self.iter_mut().zip(other).for_each(|(a, b)| *a += b);
    }

    fn minus(&mut self, other: Self) {
        self.iter_mut().zip(other).for_each(|(a, b)| *a -= b);
    }

    fn times(self, by: f32) -> Self {
        self.map(|a| a * by)
    }
}

/// How far each of the three averages reaches, for a blur of `sigma`.
fn reaches(sigma: f32) -> [usize; 3] {
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut low = ideal as i32;
    if low % 2 == 0 {
        low -= 1;
    }
    let low = low.max(1);
    let few = ((12.0 * sigma * sigma - (3 * low * low + 12 * low + 9) as f32) / (-4 * low - 4) as f32).round() as i32;
    [0, 1, 2].map(|i| ((if i < few { low } else { low + 2 }) / 2) as usize)
}

/// The average of every value and those up to `reach` beside it. The last one repeats beyond the end.
fn average<T: Sum>(from: &[T], to: &mut [T], reach: usize) {
    let count = from.len();
    let share = 1.0 / (reach * 2 + 1) as f32;
    let at = |i: isize| from[i.clamp(0, count as isize - 1) as usize];
    let mut sum = T::default();
    (-(reach as isize)..=reach as isize).for_each(|i| sum.plus(at(i)));
    for (i, out) in to.iter_mut().enumerate() {
        *out = sum.times(share);
        sum.plus(at((i + reach + 1) as isize));
        sum.minus(at(i as isize - reach as isize));
    }
}

fn along<T: Sum>(px: &mut [T], wide: usize, reaches: &[usize]) {
    area::rows(px, wide, |_, row| {
        let mut other = vec![T::default(); row.len()];
        for reach in reaches.iter().filter(|reach| **reach > 0) {
            average(row, &mut other, *reach);
            row.copy_from_slice(&other);
        }
    });
}

/// Rows become columns.
pub fn flip<T: Copy + Send + Sync + Default>(px: &[T], wide: usize) -> Vec<T> {
    let tall = px.len() / wide.max(1);
    let mut out = vec![T::default(); px.len()];
    // In small blocks, so that what belongs together stays close in memory.
    const BLOCK: usize = 32;
    area::rows(&mut out, tall * BLOCK.min(wide), |block, part| {
        let first = block * BLOCK.min(wide);
        for top in (0..tall).step_by(BLOCK) {
            for (x, column) in part.chunks_mut(tall).enumerate() {
                for y in top..(top + BLOCK).min(tall) {
                    column[y] = px[y * wide + first + x];
                }
            }
        }
    });
    out
}

fn both_ways<T: Sum>(px: &mut Vec<T>, wide: usize, across: &[usize], down: &[usize]) {
    let tall = px.len() / wide.max(1);
    if px.is_empty() {
        return;
    }
    along(px, wide, across);
    if down.iter().any(|reach| *reach > 0) {
        let mut turned = flip(px, wide);
        along(&mut turned, tall, down);
        *px = flip(&turned, tall);
    }
}

pub fn soften(px: &mut Vec<f32>, wide: usize, sigma: f32) {
    if sigma > 0.05 {
        both_ways(px, wide, &reaches(sigma), &reaches(sigma));
    }
}

/// The same for colours that are multiplied with their alpha.
pub fn soften_colours(px: &mut Vec<[f32; 4]>, wide: usize, sigma: f32) {
    if sigma > 0.05 {
        both_ways(px, wide, &reaches(sigma), &reaches(sigma));
    }
}

/// Plain averages over a rectangle.
pub fn boxed(px: &mut Vec<[f32; 4]>, wide: usize, across: usize, down: usize) {
    both_ways(px, wide, &[across], &[down]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blur_spreads_but_loses_nothing() {
        let (w, h) = (101, 81);
        for sigma in [0.8, 2.0, 7.5] {
            let mut px = vec![0.0; w * h];
            px[40 * w + 50] = 1000.0;
            soften(&mut px, w, sigma);
            let sum: f32 = px.iter().sum();
            assert!((sum - 1000.0).abs() < 2.0, "{sum}");
            let spread: f32 = px.iter().enumerate().map(|(i, p)| p * ((i % w) as f32 - 50.0).powi(2)).sum::<f32>() / sum;
            assert!((spread.sqrt() - sigma).abs() < 0.35, "{sigma}: {}", spread.sqrt());
            assert!((px[40 * w + 45] - px[35 * w + 50]).abs() < 0.01, "the same in both directions");
        }
        let mut even = vec![[7.0; 4]; w * h];
        soften_colours(&mut even, w, 12.0);
        assert!(even.iter().all(|p| (p[2] - 7.0).abs() < 0.01), "edges stay as they are");
    }

    #[test]
    fn rows_become_columns() {
        for (w, h) in [(3, 2), (70, 45), (1, 9), (500, 300)] {
            let px: Vec<u32> = (0..(w * h) as u32).collect();
            let turned = flip(&px, w);
            assert!((0..h).all(|y| (0..w).all(|x| turned[x * h + y] == px[y * w + x])), "{w} x {h}");
            assert_eq!(flip(&turned, h), px);
        }
    }
}
