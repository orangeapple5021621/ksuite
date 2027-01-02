//! Scanned pages in files: made small for the screen, turned, and saved as pictures or as a PDF.

use crate::native::picture::{leaf, write_page};
pub use crate::native::picture::{pack, see};
use crate::pdf;
use std::fs::File;
use std::io::{BufWriter, Result};
use std::path::{Path, PathBuf};

/// A page as it is kept until it is saved.
#[derive(Clone, PartialEq, Debug)]
pub struct Page {
    pub file: PathBuf,
    pub dots: f32,
    /// Quarters to the right.
    pub turns: u32,
}

/// A picture for the screen.
#[derive(Clone, Default)]
pub struct Seen {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Kind {
    #[default]
    Pdf,
    Jpeg,
    Png,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Pdf, Kind::Jpeg, Kind::Png];

    pub fn ending(self) -> &'static str {
        ["pdf", "jpg", "png"][self as usize]
    }

    pub fn name(self) -> &'static str {
        ["PDF", "JPEG picture", "PNG picture"][self as usize]
    }

    pub fn of(file: &Path) -> Option<Self> {
        let ending = file.extension()?.to_string_lossy().to_lowercase();
        Self::ALL.into_iter().find(|kind| kind.ending() == ending || (*kind == Kind::Jpeg && ending == "jpeg"))
    }
}

/// Pictures get a file each, and the first one has the name that was asked for.
pub fn names(to: &Path, count: usize) -> Vec<PathBuf> {
    let (stem, ending) = (to.file_stem().unwrap_or_default().to_string_lossy(), to.extension().unwrap_or_default().to_string_lossy());
    let mut number = 1;
    (0..count).map(|i| {
        if i == 0 {
            return to.to_path_buf();
        }
        // The dialog only asked about the first one.
        loop {
            number += 1;
            let name = to.with_file_name(format!("{stem} {number}.{ending}"));
            if !name.exists() {
                return name;
            }
        }
    }).collect()
}

/// Writes all pages. What was there before stays until everything has worked.
pub fn save(pages: &[Page], to: &Path, kind: Kind) -> Result<()> {
    let beside = |file: &Path| file.with_file_name(format!("{}.part", file.file_name().unwrap_or_default().to_string_lossy()));
    let names = if kind == Kind::Pdf { vec![to.to_path_buf()] } else { names(to, pages.len()) };
    let write_all = || match kind {
        Kind::Pdf => pdf::write(BufWriter::new(File::create(beside(to))?), pages.len(), pages.iter().map(leaf)),
        _ => pages.iter().zip(&names).try_for_each(|(page, name)| write_page(page, &beside(name), kind)),
    };
    let result = write_all().and_then(|()| names.iter().try_for_each(|name| std::fs::rename(beside(name), name)));
    if result.is_err() {
        names.iter().for_each(|name| _ = std::fs::remove_file(beside(name)));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::picture::tests::{measured, scanned};

    fn folder(name: &str) -> PathBuf {
        crate::native::begin();
        let folder = std::env::temp_dir().join(format!("kpage {name} {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn page(folder: &Path, bits: usize, turns: u32) -> Page {
        let (raw, file) = (folder.join(format!("{bits} {turns}.raw")), folder.join(format!("{bits} {turns}.png")));
        std::fs::write(&raw, scanned(400, 600, bits)).unwrap();
        pack(&raw, &file, 100.0).unwrap();
        assert!(!raw.exists());
        Page { file, dots: 100.0, turns }
    }

    fn is_dark(seen: &Seen, x: f32, y: f32) -> bool {
        let p = seen.px[(seen.h as f32 * y) as usize * seen.w as usize + (seen.w as f32 * x) as usize];
        (p >> 8 & 255) < 128
    }

    #[test]
    fn pages_are_seen_the_way_they_are_turned() {
        let folder = folder("seen");
        for bits in [1, 8, 24] {
            for (turns, corner) in [(0, (0.2, 0.2)), (1, (0.8, 0.2)), (2, (0.8, 0.8)), (3, (0.2, 0.8))] {
                let page = page(&folder, bits, turns);
                let seen = see(&page.file, turns, (300, 300)).unwrap();
                assert_eq!((seen.w, seen.h), if turns % 2 == 0 { (200, 300) } else { (300, 200) });
                for (x, y) in [(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)] {
                    assert_eq!(is_dark(&seen, x, y), (x, y) == corner, "{bits} bits, {turns} turns, at {x} {y}");
                }
            }
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pictures_keep_their_size_and_get_a_file_each() {
        let folder = folder("saved");
        let pages = [page(&folder, 24, 1), page(&folder, 1, 0), page(&folder, 8, 0)];
        for kind in [Kind::Jpeg, Kind::Png] {
            let to = folder.join(format!("Scan.{}", kind.ending()));
            std::fs::write(folder.join(format!("Scan 2.{}", kind.ending())), "mine").unwrap();
            let names = names(&to, 3);
            save(&pages, &to, kind).unwrap();
            assert_eq!(names.iter().map(|name| name.file_stem().unwrap().to_str().unwrap()).collect::<Vec<_>>(), ["Scan", "Scan 3", "Scan 4"]);
            for (name, wanted) in names.iter().zip([(600, 400), (400, 600), (400, 600)]) {
                assert_eq!(measured(name), (wanted, 100.0));
            }
        }
        assert!(std::fs::read_dir(&folder).unwrap().flatten().all(|entry| !entry.path().to_string_lossy().ends_with(".part")));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Windows' own PDF reader looks at it in `pdf.ps1` of the checks. Here only the parts are counted.
    #[test]
    fn a_pdf_takes_every_kind_of_page() {
        let folder = folder("pdf");
        let pages = [page(&folder, 24, 0), page(&folder, 8, 1), page(&folder, 1, 0)];
        let to = std::env::var_os("KPAGE_KEEP").map_or(folder.join("all.pdf"), PathBuf::from);
        save(&pages, &to, Kind::Pdf).unwrap();
        let text: String = std::fs::read(&to).unwrap().iter().map(|byte| *byte as char).collect();
        assert_eq!((text.matches("/DCTDecode").count(), text.matches("/FlateDecode").count(), text.matches("/Type/Page/").count()), (2, 1, 3));
        assert!(text.contains("/MediaBox[0 0 288.00 432.00]") && text.contains("/MediaBox[0 0 432.00 288.00]"));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn endings_say_the_kind() {
        assert_eq!(["a.pdf", "a.JPG", "a.jpeg", "a.png", "a.txt", "a"].map(|name| Kind::of(Path::new(name))), [Some(Kind::Pdf), Some(Kind::Jpeg), Some(Kind::Jpeg), Some(Kind::Png), None, None]);
    }
}
