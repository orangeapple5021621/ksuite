//! Puts pictures into files and on the clipboard.

pub use crate::native::save::{copy, copy_file, encoded, open, show, start};
use kit::folder::known;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::UI::Shell::{FOLDERID_Pictures, FOLDERID_Screenshots};

/// The folder where the system keeps such pictures too.
pub fn pictures() -> PathBuf {
    known(&FOLDERID_Screenshots).unwrap_or_else(|| known(&FOLDERID_Pictures).unwrap_or_default().join("Screenshots"))
}

/// Such as `Screenshot 2026-12-29 065012.png`, the way Windows names them. Never one that is there already.
pub fn name(folder: &Path, what: &str, kind: &str) -> PathBuf {
    let SYSTEMTIME { wYear, wMonth, wDay, wHour, wMinute, wSecond, .. } = kit::hours::local(kit::hours::now());
    let name = format!("{what} {wYear}-{wMonth:02}-{wDay:02} {wHour:02}{wMinute:02}{wSecond:02}");
    let free = |number: u32| folder.join(if number == 1 { format!("{name}.{kind}") } else { format!("{name} {number}.{kind}") });
    (1..).map(free).find(|path| !path.exists()).unwrap_or_default()
}

pub fn on_white(p: u32) -> u32 {
    let a = p >> 24;
    [0, 8, 16].iter().fold(0, |all, shift| all | (((p >> shift & 255) * a + 255 * (255 - a) + 127) / 255) << shift)
}

/// Hands a picture to the suite's own printing.
pub fn print(path: &Path, name: &str) -> bool {
    kit::sibling("kprint.exe").is_some_and(|program| kit::begin(std::process::Command::new(program).args(["--once", "--name", name]).arg(path)).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grab::Shot;

    #[test]
    fn files_say_what_they_are_told() {
        crate::with_com(said);
    }

    fn said() {
        let folder = std::env::temp_dir().join(format!("ksnip {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let first = name(&folder, "Screenshot", "png");
        assert!(first.file_name().unwrap().to_string_lossy().starts_with("Screenshot 20"));
        for see_through in [false, true] {
            let mut shot = Shot { w: 7, h: 3, px: (0..21).map(|i| 0xFF00_0000 | i * 0x0A_0B0C).collect() };
            if see_through {
                shot.px[4] = 0;
            }
            std::fs::write(&first, encoded(&shot, false).unwrap()).unwrap();
            assert_eq!(open(&first).unwrap(), shot);
        }
        assert_ne!(name(&folder, "Screenshot", "png"), first);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!((on_white(0), on_white(0xFF12_3456), on_white(0x8000_0000)), (0xFF_FFFF, 0x12_3456, 0x7F_7F7F));
    }

    /// `cargo test --profile fast -p ksnip cost -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement, not a check"]
    fn cost() {
        kit::window::init();
        crate::with_com(measure);
    }

    fn measure() {
        let begin = std::time::Instant::now();
        let desk = crate::native::grab::whole().unwrap();
        println!("taken in {:?}: {} x {}", begin.elapsed(), desk.shot.w, desk.shot.h);
        let begin = std::time::Instant::now();
        let bytes = encoded(&desk.shot, false).unwrap();
        println!("written in {:?}: {} KB", begin.elapsed(), bytes.len() / 1024);
        let begin = std::time::Instant::now();
        println!("{} windows in {:?}", crate::native::grab::windows().len(), begin.elapsed());
    }
}
