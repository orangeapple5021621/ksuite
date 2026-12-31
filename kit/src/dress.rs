//! What the suite's programs look like: like the ones of Windows that do the same, in the highlight colour. The pictures are read from
//! the PC. Kify, Kcord, Tangerine and what else Windows has nothing like keep the icon in their file.

use crate::art::{self, Art};
use crate::canvas::Sprite;
use crate::{settings, theme};
use std::path::Path;

const PICTURES: [(&str, Art); 28] = [
    ("kapp", ("imageres.dll", 87)),
    ("kcalc", art::CALCULATOR),
    ("kcam", ("imageres.dll", 57)),
    ("kclock", ("timedate.cpl", 50)),
    ("kcontrol", ("imageres.dll", 27)),
    ("kfiles", ("imageres.dll", 5325)),
    ("kfont", ("fontview.exe", 150)),
    ("kget", ("shell32.dll", 231)),
    ("khelp", ("imageres.dll", 79)),
    ("knote", ("notepad.exe", 2)),
    ("kpage", ("imageres.dll", 95)),
    ("kpaint", ("eudcedit.exe", 2)),
    ("kplay", ("imageres.dll", 23)),
    ("kprint", ("imageres.dll", 51)),
    ("kread", ("imageres.dll", 99)),
    ("krec", ("ddores.dll", 2014)),
    ("kremote", ("mstscax.dll", 13400)),
    ("ksend", ("ddores.dll", 2035)),
    ("ksettings", ("shell32.dll", 16826)),
    ("kshell", ("shell32.dll", 16759)),
    ("ksnip", ("shell32.dll", 16762)),
    ("kstick", ("imageres.dll", 5306)),
    ("ktask", ("Taskmgr.exe", 30651)),
    ("kterm", ("imageres.dll", 5323)),
    ("kview", ("shell32.dll", 51586)),
    ("kwall", ("imageres.dll", 197)),
    ("kway", ("shell32.dll", 16826)),
    ("kwrite", ("shell32.dll", 2)),
];

/// Programs of Windows, and which of ours does their work where the suite stands in for them.
const STANDS_FOR: [(&str, &str); 11] = [
    ("calc", "kcalc"),
    ("control", "kcontrol"),
    ("fontview", "kfont"),
    ("hh", "kread"),
    ("msra", "khelp"),
    ("mstsc", "kremote"),
    ("notepad", "knote"),
    ("taskmgr", "ktask"),
    ("wfs", "kpage"),
    ("wiaacmgr", "kpage"),
    ("write", "kwrite"),
];

/// The picture of a program of the suite, if it has one of these and nobody gave it another.
pub fn picture(program: &str, size: i32) -> Option<Sprite> {
    let path = Path::new(program);
    let name = path.file_stem()?.to_str()?;
    let of = |all: &[(&str, &'static str)]| all.iter().find(|(own, _)| own.eq_ignore_ascii_case(name)).map(|(_, ours)| *ours);
    let ours = match of(&PICTURES.map(|(own, _)| (own, own))) {
        Some(own) => is_ours(path).then_some(own),
        None => of(&STANDS_FOR).filter(|_| crate::program::maker(program).as_deref() == Some("K Suite")),
    }?;
    let is_plain = !settings::folder().join("icons").join(format!("{ours}.ico")).exists();
    is_plain.then(|| named(ours, size))?
}

/// The same for the name of the program alone.
pub fn named(name: &str, size: i32) -> Option<Sprite> {
    let (_, picture) = PICTURES.iter().find(|(own, _)| own.eq_ignore_ascii_case(name))?;
    art::drawn(*picture, size, theme::accent().rgb)
}

/// Others may have programs that are called the same.
fn is_ours(program: &Path) -> bool {
    let is_there = |folder: &Path| program.parent().is_some_and(|own| own.as_os_str().eq_ignore_ascii_case(folder));
    let beside = std::env::current_exe().ok().and_then(|own| own.parent().map(is_there));
    let copies = || Path::new(&std::env::var_os("ProgramFiles").unwrap_or_default()).join("K Suite");
    program.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe")) && (beside == Some(true) || is_there(&settings::folder()) || is_there(&copies()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_finds_its_picture() {
        let missing: Vec<&str> = PICTURES.iter().filter(|(_, picture)| art::drawn(*picture, 64, 0xFF7A1F).is_none()).map(|(name, _)| *name).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn only_our_own_programs_are_dressed() {
        let own = settings::folder();
        let at = |folder: &Path, name: &str| picture(&folder.join(name).to_string_lossy(), 32).is_some();
        assert!(at(&own, "kcalc.exe") && at(&own, "KCALC.EXE"));
        assert!(!at(Path::new(r"C:\Program Files\KDE"), "kcalc.exe") && !at(&own, "kmusic.exe") && !at(&own, "kcalc.txt"));
    }

    /// Lays all of them side by side into the file `KIT_SHEET`.
    #[test]
    #[ignore]
    fn sheet() {
        const SIDE: i32 = 96;
        let mut canvas = crate::Canvas::new(PICTURES.len() as i32 / 3 * (SIDE + 24) + 144, 6 * (SIDE + 24));
        for (half, (paper, colour)) in [(0x1A_1A1C, 0xFF7A1F), (0xF3_F3F3, 0xFF7A1F)].into_iter().enumerate() {
            let top = half as f32 * 3.0 * (SIDE + 24) as f32;
            canvas.fill(crate::Rect::new(0.0, top, canvas.w as f32, 3.0 * (SIDE + 24) as f32), 0.0, crate::Color { rgb: paper, a: 255 });
            for (i, (_, picture)) in PICTURES.iter().enumerate() {
                let Some(icon) = art::drawn(*picture, SIDE, colour) else { continue };
                let column = PICTURES.len().div_ceil(3);
                let place = crate::Rect::new((i % column * (SIDE as usize + 24)) as f32 + 12.0, top + (i / column * (SIDE as usize + 24)) as f32 + 12.0, SIDE as f32, SIDE as f32);
                canvas.sprite(&icon, place, 1.0);
            }
        }
        canvas.save(&std::env::var("KIT_SHEET").unwrap()).unwrap();
    }
}
