//! Names that want to be taken for something else.

use crate::kind::ending;
use crate::report::Report;

const RUNS: [&str; 15] = ["exe", "scr", "com", "pif", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "hta", "ps1", "msi", "lnk"];
const HARMLESS: [&str; 24] = ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "rtf", "jpg", "jpeg", "png", "gif", "webp", "bmp", "mp3", "mp4", "mkv", "avi", "mov", "zip", "rar", "csv", "html"];
/// Turns around the direction of writing, so that `gpj.exe` reads as `exe.jpg`.
const TURNS: [char; 4] = ['\u{202E}', '\u{202D}', '\u{2066}', '\u{2067}'];

pub fn look(name: &str, report: &mut Report) {
    let name = name.rsplit(['\\', '/']).next().unwrap_or_default();
    if !RUNS.contains(&ending(name).as_str()) {
        return;
    }
    if name.contains(TURNS) {
        report.suspect(75, "Its name is written backwards to hide that it is a program");
    }
    let Some((rest, _)) = name.rsplit_once('.') else { return };
    if rest.contains("      ") {
        report.suspect(60, "Blanks in its name push out of sight that it is a program");
    }
    if HARMLESS.contains(&ending(rest).as_str()) {
        report.suspect(55, format!("Pretends to be a {} file", ending(rest).to_uppercase()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn points(name: &str) -> u32 {
        let mut report = Report::default();
        look(name, &mut report);
        report.points()
    }

    #[test]
    fn disguises_are_seen() {
        assert!(points("invoice.pdf.exe") >= 50);
        assert!(points("photo\u{202E}gpj.exe") >= 70);
        assert!(points("holiday.mp4                        .scr") >= 60);
        assert_eq!(points("setup-1.2.3.exe") + points("report.final.pdf") + points("vlc.exe"), 0);
    }
}
