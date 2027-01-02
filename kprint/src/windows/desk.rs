//! Has Windows draw the pages, for the window and for the printer.

use crate::printer::{chosen, Choices};
use crate::work::Work;
use crate::worker::{smaller, Ask, Told, FINER};
use std::path::PathBuf;
use super::pages::Pages;
use super::printer::{Printer, Sheet};
use super::work::paper_of;
use windows::core::{Result, HSTRING, PCWSTR};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{AbortDoc, EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};

struct Set {
    choices: Choices,
    printer: Printer,
    ruler: Sheet,
    pages: Pages,
}

pub struct Desk {
    work: Work,
    is_wide: bool,
    title: String,
    set: Option<Set>,
}

impl Desk {
    pub fn new(work: Work, title: String) -> Self {
        Self { is_wide: work.is_wide(), work, title, set: None }
    }

    pub fn answer(&mut self, ask: Ask, say: &dyn Fn(Told)) {
        let result = match ask {
            Ask::Show { choices, page, room } => self.show(choices, page, room, say),
            Ask::Print { choices, file } => self.print(choices, file, say),
        };
        if let Err(problem) = result {
            say(Told::Failed(problem.message()));
        }
    }

    fn sideways(&self, choices: &Choices) -> bool {
        choices.sideways.unwrap_or(self.is_wide)
    }

    /// Gets the printer ready, unless it is.
    fn prepare(&mut self, choices: &Choices, say: &dyn Fn(Told)) -> Result<()> {
        // The pages to print don't change how they look.
        let alike = Choices { pages: String::new(), copies: 1, ..choices.clone() };
        if self.set.as_ref().is_some_and(|set| set.choices == alike) {
            return Ok(());
        }
        let known = self.set.take().filter(|set| set.choices.printer == alike.printer).map(|set| set.printer);
        let mut printer = known.map_or_else(|| Printer::open(&choices.printer), Ok)?;
        if let Some(own) = paper_of(&self.work).filter(|own| printer.can.papers.iter().any(|(number, _)| number == own)) {
            printer.can.paper = own;
        }
        let sideways = self.sideways(choices);
        printer.set(&alike, sideways);
        let ruler = printer.paper(true)?;
        let pages = Pages::new(&self.work, ruler.0, choices);
        say(Told::Ready { can: printer.can.clone(), sideways, count: pages.count });
        self.set = Some(Set { choices: alike, printer, ruler, pages });
        Ok(())
    }

    fn show(&mut self, choices: Choices, page: usize, room: (i32, i32), say: &dyn Fn(Told)) -> Result<()> {
        self.prepare(&choices, say)?;
        let set = self.set.as_ref().unwrap();
        let page = page.min(set.pages.count.saturating_sub(1));
        let paper = set.pages.paper;
        // A dot of a printer may be wider than it is high.
        let shape = (paper.whole.0 as f32 / paper.dots.0 as f32, paper.whole.1 as f32 / paper.dots.1 as f32);
        let by = (room.0 as f32 / shape.0).min(room.1 as f32 / shape.1);
        let (w, h) = (((shape.0 * by) as i32).max(1), ((shape.1 * by) as i32).max(1));
        let px = unsafe {
            let screen = Sheet(CreateCompatibleDC(None));
            let (wide, high) = (w * FINER, h * FINER);
            let about = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(screen.0), &about, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let before = SelectObject(screen.0, bitmap.into());
            let large = std::slice::from_raw_parts_mut(bits.cast::<u32>(), wide as usize * high as usize);
            large.fill(0xFF_FFFF);
            SetMapMode(screen.0, MM_ANISOTROPIC);
            let _ = SetWindowExtEx(screen.0, paper.whole.0, paper.whole.1, None);
            let _ = SetViewportExtEx(screen.0, wide, high, None);
            let drawn = set.pages.draw(screen.0, set.ruler.0, &self.work, page, &self.title, &choices, wide.max(high) as u32);
            let _ = GdiFlush();
            let is_grey = !choices.colour || !set.printer.can.colour;
            let px = smaller(large, w as usize, h as usize, is_grey);
            SelectObject(screen.0, before);
            let _ = DeleteObject(bitmap.into());
            drawn.map(|()| px)?
        };
        say(Told::Page { page, w, h, px });
        Ok(())
    }

    fn print(&mut self, choices: Choices, file: Option<PathBuf>, say: &dyn Fn(Told)) -> Result<()> {
        self.prepare(&choices, say)?;
        let sideways = self.sideways(&choices);
        let set = self.set.as_mut().unwrap();
        let Some(pages) = chosen(&choices.pages, set.pages.count) else { return Ok(say(Told::Failed("There are no such pages".into()))) };
        // Whoever can't copy gets everything several times.
        let itself = if choices.copies <= set.printer.copies_itself() { choices.copies } else { 1 };
        set.printer.set(&Choices { copies: itself, ..choices.clone() }, sideways);
        let result = unsafe { put_on_paper(set, &self.work, &self.title, &choices, &pages, choices.copies / itself, file, say) };
        self.set = None;
        result?;
        say(Told::Done);
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn put_on_paper(set: &Set, work: &Work, title: &str, choices: &Choices, chosen: &[usize], times: u32, file: Option<PathBuf>, say: &dyn Fn(Told)) -> Result<()> {
    let refused = |answer: i32| if answer > 0 { Ok(()) } else { Err(windows::core::Error::from_thread()) };
    let sheet = set.printer.paper(false)?;
    let (name, file) = (HSTRING::from(title), file.map(|file| HSTRING::from(file.as_path())));
    let about = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: PCWSTR(name.as_ptr()), lpszOutput: file.as_ref().map_or(PCWSTR::null(), |file| PCWSTR(file.as_ptr())), ..Default::default() };
    refused(StartDocW(sheet.0, &about))?;
    let all = chosen.len() * times as usize;
    for (at, page) in std::iter::repeat_n(chosen, times as usize).flatten().enumerate() {
        say(Told::Printing(at, all));
        let draw = || {
            refused(StartPage(sheet.0))?;
            // Everything here counts from the edge of the paper, and a printer from where it can reach.
            let corner = set.pages.paper.reach;
            let _ = SetViewportOrgEx(sheet.0, -corner.left, -corner.top, None);
            set.pages.draw(sheet.0, set.ruler.0, work, *page, title, choices, u32::MAX)?;
            refused(EndPage(sheet.0))
        };
        if let Err(problem) = draw() {
            AbortDoc(sheet.0);
            return Err(problem);
        }
    }
    refused(EndDoc(sheet.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::{start, Job};

    /// `cargo test -p kprint into_a_file -- --ignored`: prints with Windows' own PDF printer.
    #[test]
    #[ignore = "needs the PDF printer"]
    fn into_a_file() {
        let folder = std::env::temp_dir().join(format!("kprint test {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (text, pdf) = (folder.join("text.txt"), folder.join("text.pdf"));
        std::fs::write(&text, (1..=130).map(|i| format!("{i}\t{}\r\n", "some words that have to be broken ".repeat(i % 7))).collect::<String>()).unwrap();
        let (ask, told) = start(Job { files: vec![text], title: "Test".into(), font: "Consolas".into() }, || ());
        let choices = Choices { printer: "Microsoft Print to PDF".into(), pages: "2-3".into(), ..Default::default() };
        ask.send(Ask::Show { choices: choices.clone(), page: 1, room: (400, 600) }).unwrap();
        ask.send(Ask::Print { choices, file: Some(pdf.clone()) }).unwrap();
        let mut seen = String::new();
        while let Ok(word) = told.recv() {
            match word {
                Told::Printers(_) => seen.push('a'),
                Told::Ready { can, sideways, count } => {
                    assert!(can.makes == Some("pdf") && can.colour && can.papers.iter().any(|(number, _)| *number == 9) && !sideways && count > 3, "{can:?} {count}");
                    seen.push('r');
                }
                Told::Page { page, w, h, px } => {
                    assert!(page == 1 && w <= 400 && h == 600 && px.len() == (w * h) as usize);
                    assert!((500..60_000).contains(&px.iter().filter(|p| **p != 0xFFFF_FFFF).count()));
                    seen.push('p');
                }
                Told::Printing(at, all) => {
                    assert_eq!(all, 2);
                    seen.push_str(&at.to_string());
                }
                Told::Done => break,
                Told::Failed(problem) => panic!("{problem}"),
            }
        }
        assert_eq!(seen, "arp01");
        let is_there = || std::fs::metadata(&pdf).is_ok_and(|about| about.len() > 10_000);
        assert!((0..100).any(|_| is_there() || { std::thread::sleep(std::time::Duration::from_millis(100)); false }));
        println!("{}", pdf.display());
    }
}
