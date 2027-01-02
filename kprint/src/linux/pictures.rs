//! Pictures from files.

use crate::work::Picture;
use kit::pictures::{read, Flat};
use kit::sheets::Sheet;
use std::path::Path;

/// How large the sheet in a file is, in hundredths of a millimetre.
pub fn sheet_size(file: &Path) -> Option<(i32, i32)> {
    Some(size_of(&Sheet::open(file).ok()?))
}

pub fn size_of(sheet: &Sheet) -> (i32, i32) {
    let real = |twips: f32| (twips * 2540.0 / 1440.0).round() as i32;
    (real(sheet.w), real(sheet.h))
}

/// How many pictures a file holds. Of those with several pages only the first is printed.
pub fn pictures_in(_: &Path) -> Result<u32, String> {
    Ok(1)
}

/// Not larger than `most` in either direction.
pub fn open(file: &Path, _: u32, most: u32) -> Result<Picture, String> {
    let bytes = std::fs::read(file).map_err(|error| error.to_string())?;
    let flat = read(&bytes).ok_or("This kind of picture can't be read")?;
    let dpi = if flat.dpi >= 30.0 { flat.dpi } else { kit::pictures::USUAL_DPI };
    let inches = (flat.w as f32 / dpi, flat.h as f32 / dpi);
    let Flat { w, h, px, .. } = if flat.w.max(flat.h) > most as usize { smaller(&flat, most as usize) } else { flat };
    // White paper shows where a picture is clear.
    let on_white = |p: u32| {
        let a = p >> 24;
        [16, 8, 0].iter().fold(0xFF, |all, shift| all << 8 | ((p >> shift & 255) * a + 255 * (255 - a) + 127) / 255)
    };
    Ok(Picture { w: w as i32, h: h as i32, px: px.into_iter().map(on_white).collect(), inches })
}

/// Every new pixel is the middle of those that it stands for.
fn smaller(flat: &Flat, most: usize) -> Flat {
    let by = most as f64 / flat.w.max(flat.h) as f64;
    let (w, h) = (((flat.w as f64 * by) as usize).max(1), ((flat.h as f64 * by) as usize).max(1));
    let part = |at: usize, of: usize, all: usize| at * all / of..((at + 1) * all / of).max(at * all / of + 1);
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (mut sum, mut count) = ([0u64; 4], 0);
            for row in part(y, h, flat.h) {
                for p in &flat.px[row * flat.w..][part(x, w, flat.w)] {
                    let a = (p >> 24) as u64;
                    [16, 8, 0].iter().zip(&mut sum).for_each(|(shift, sum)| *sum += (p >> shift & 255) as u64 * a);
                    sum[3] += a;
                    count += 1;
                }
            }
            let a = sum[3] / count;
            px.push(sum[..3].iter().fold(a as u32, |all, sum| all << 8 | sum.checked_div(a * count).unwrap_or(0).min(255) as u32));
        }
    }
    Flat { w, h, px, dpi: flat.dpi }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kit::pictures::{write, Kind};

    #[test]
    fn pictures_lie_on_white() {
        let file = std::env::temp_dir().join(format!("kprint picture {}.png", std::process::id()));
        let px: Vec<u32> = (0..64 * 32).map(|i| if i % 64 < 32 { 0xFFFF_0000 } else { 0x0000_0000 }).collect();
        std::fs::write(&file, write(Kind::Png, (64, 32), &px, true, 96.0).unwrap()).unwrap();
        let whole = open(&file, 0, u32::MAX).unwrap();
        assert_eq!((whole.w, whole.h, whole.px[0], whole.px[63]), (64, 32, 0xFFFF_0000, 0xFFFF_FFFF));
        let small = open(&file, 0, 16).unwrap();
        assert_eq!((small.w, small.h, small.px[7], small.px[8]), (16, 8, 0xFFFF_0000, 0xFFFF_FFFF));
        assert!((small.inches.0 - 64.0 / 96.0).abs() < 0.01 && open(Path::new("/not there.png"), 0, 9).is_err());
        std::fs::remove_file(file).unwrap();
    }
}
