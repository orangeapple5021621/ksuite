//! Puts the text on paper.

use crate::document::Document;
use kit::Win;
use windows::core::*;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::*;
use windows::Win32::UI::Controls::Dialogs::*;

/// Asks for a printer and prints. Returns what went wrong, if anything did.
pub fn print(win: Win, document: &Document, name: &str, font: &str) -> Option<&'static str> {
    let mut ask = PRINTDLGW {
        lStructSize: size_of::<PRINTDLGW>() as u32,
        hwndOwner: win.hwnd,
        Flags: PD_RETURNDC | PD_NOPAGENUMS | PD_NOSELECTION | PD_USEDEVMODECOPIESANDCOLLATE,
        ..Default::default()
    };
    if !kit::window::modal(|| unsafe { PrintDlgW(&mut ask) }).as_bool() {
        return None;
    }
    let done = unsafe { put_on_paper(ask.hDC, document, name, font, None) };
    let _ = unsafe { DeleteDC(ask.hDC) };
    if done { None } else { Some("The printer did not take it") }
}

unsafe fn put_on_paper(paper: HDC, document: &Document, name: &str, font: &str, file: Option<&HSTRING>) -> bool {
    const POINTS: i32 = 10;
    let (name, font) = (HSTRING::from(name), HSTRING::from(font));
    let info = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(name.as_ptr()),
        lpszOutput: file.map_or(PCWSTR::null(), |file| PCWSTR(file.as_ptr())),
        ..Default::default()
    };
    let dots = GetDeviceCaps(Some(paper), LOGPIXELSY);
    let high = POINTS * dots / 72;
    let letters = CreateFontW(-high, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, DEFAULT_QUALITY, 0, &font);
    if StartDocW(paper, &info) <= 0 {
        let _ = DeleteObject(letters.into());
        return false;
    }
    let margin = dots * 3 / 4;
    let (wide, tall) = (GetDeviceCaps(Some(paper), HORZRES) - margin * 2, GetDeviceCaps(Some(paper), VERTRES) - margin * 2);
    let row = high * 3 / 2;
    let mut y = i32::MAX;
    let mut fine = true;
    for line in &document.lines {
        let letters_of: Vec<u16> = line.text.replace('\t', "        ").encode_utf16().collect();
        let mut rest = &letters_of[..];
        loop {
            if y > tall - row {
                fine &= (y == i32::MAX || EndPage(paper) > 0) && StartPage(paper) > 0;
                // A new page forgets the font.
                SelectObject(paper, letters.into());
                y = 0;
            }
            let part = &rest[..fitting(paper, rest, wide)];
            let _ = TextOutW(paper, margin, margin + y, part);
            y += row;
            rest = &rest[part.len()..];
            if rest.is_empty() || !fine {
                break;
            }
        }
    }
    fine &= EndPage(paper) > 0 && EndDoc(paper) > 0;
    let _ = DeleteObject(letters.into());
    fine
}

/// How many letters fit into a row, broken after a space where there is one.
unsafe fn fitting(paper: HDC, text: &[u16], wide: i32) -> usize {
    let text = &text[..text.len().min(1000)];
    let (mut count, mut size) = (0, SIZE::default());
    let _ = GetTextExtentExPointW(paper, PCWSTR(text.as_ptr()), text.len() as i32, wide, Some(&mut count), None, &mut size);
    let count = count as usize;
    if count >= text.len() {
        return text.len();
    }
    let space = text[..count].iter().rposition(|unit| *unit == ' ' as u16);
    space.map_or(count, |at| at + 1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test -p knote paper -- --ignored`: prints into a PDF, with Windows' own PDF printer.
    #[test]
    #[ignore = "needs the PDF printer"]
    fn paper() {
        let text: String = (1..=130).map(|i| format!("{i}\t{}\r\n", "some words that have to be broken ".repeat(i % 7))).collect();
        let file = std::env::temp_dir().join("knote paper.pdf");
        let _ = std::fs::remove_file(&file);
        unsafe {
            let paper = CreateDCW(w!("WINSPOOL"), w!("Microsoft Print to PDF"), None, None);
            assert!(put_on_paper(paper, &Document::new(&text), "Test", "Consolas", Some(&HSTRING::from(file.as_os_str()))));
            let _ = DeleteDC(paper);
        }
        for _ in 0..50 {
            if std::fs::metadata(&file).is_ok_and(|about| about.len() > 10_000) {
                return println!("{}", file.display());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("no PDF");
    }
}
