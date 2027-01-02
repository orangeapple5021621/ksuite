//! What one can do with a picture besides looking at it.

pub use crate::native::deeds::{copy, properties, put_on_desktop, turn_file};
use std::path::Path;
use std::process::Command;

/// How a camera was held, and how that is written after another quarter clockwise.
pub const QUARTER: [u32; 9] = [6, 6, 7, 8, 5, 2, 3, 4, 1];

/// Writes the file anew, for kinds that have no such place.
pub fn save_turned(path: &Path, quarters: u32) -> std::io::Result<()> {
    let mut found = kpaint::files::look(path)?;
    for _ in 0..quarters {
        let (w, h) = (found.h, found.w);
        found.px = (0..w * h).map(|i| found.px[(found.h - 1 - i % w) * found.w + i / w]).collect();
        (found.w, found.h) = (w, h);
    }
    kpaint::files::keep(path, &found)
}

/// Another program of the suite does it, if it is there.
pub fn hand_to(program: &str, words: &[&str], path: &Path) -> bool {
    kit::sibling(program).is_some_and(|program| kit::begin(Command::new(program).args(words).arg(path)).is_ok())
}

pub fn edit(path: &Path) -> bool {
    hand_to("kpaint.exe", &[], path)
}

pub fn print(path: &Path) -> bool {
    hand_to("kprint.exe", &[], path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarters_go_around() {
        for held in 1..=8u32 {
            let once = |held: u32| QUARTER[held as usize];
            assert_eq!(once(once(once(once(held)))), held);
            assert_ne!(once(once(held)), held);
        }
        assert_eq!((QUARTER[1], QUARTER[6], QUARTER[3], QUARTER[8]), (6, 3, 8, 1), "as cameras write them");
    }

    /// A file says how it was held, and the picture comes out that way.
    #[test]
    fn a_turned_file_is_read_turned() {
        let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
        let path = std::env::temp_dir().join(format!("kview turn {}.jpg", std::process::id()));
        let px: Vec<u32> = (0..32 * 16).map(|i| if i % 32 < 16 && i / 32 < 8 { 0xFFFF_0000 } else { 0xFF00_00FF }).collect();
        kpaint::files::keep(&path, &kpaint::files::Found { w: 32, h: 16, px, dpi: 96.0 }).unwrap();
        // Where the red corner is after each quarter: the first pixel, or the last one of the first row, and so on.
        for (size, corner) in [((16, 32), 1), ((32, 16), 2), ((16, 32), 3), ((32, 16), 0)] {
            turn_file(&path, 1).unwrap();
            let found = kpaint::files::look(&path).unwrap();
            assert_eq!((found.w, found.h), size);
            let is_red = |x: usize, y: usize| found.px[y * found.w + x] >> 16 & 255 > 150;
            let (right, down) = (found.w - 2, found.h - 2);
            assert_eq!([is_red(1, 1), is_red(right, 1), is_red(right, down), is_red(1, down)].iter().position(|red| *red), Some(corner));
        }
        let png = path.with_extension("png");
        kpaint::files::keep(&png, &kpaint::files::Found { w: 2, h: 1, px: vec![0xFFFF_0000, 0x8000_00FF], dpi: 96.0 }).unwrap();
        assert!(turn_file(&png, 1).is_err());
        save_turned(&png, 1).unwrap();
        let found = kpaint::files::look(&png).unwrap();
        assert_eq!((found.w, found.h, found.px), (1, 2, vec![0xFFFF_0000, 0x8000_00FF]));
        std::fs::remove_file(png).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
