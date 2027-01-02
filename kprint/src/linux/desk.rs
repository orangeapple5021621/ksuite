//! Draws the pages for the window, and writes them down for a printer or as a file.

use crate::printer::{chosen, Choices};
use crate::work::{paper_of, Work};
use crate::worker::{smaller, Ask, Told, FINER};
use std::path::PathBuf;
use super::pages::{draw, Pages};
use super::pdf::Pdf;
use super::printer::Printer;

struct Set {
    choices: Choices,
    printer: Printer,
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
            say(Told::Failed(problem));
        }
    }

    fn sideways(&self, choices: &Choices) -> bool {
        choices.sideways.unwrap_or(self.is_wide)
    }

    /// Gets the printer ready, unless it is.
    fn prepare(&mut self, choices: &Choices, say: &dyn Fn(Told)) -> Result<(), String> {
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
        let pages = Pages::new(&self.work, printer.paper(choices, sideways), choices);
        say(Told::Ready { can: printer.can.clone(), sideways, count: pages.count });
        self.set = Some(Set { choices: alike, printer, pages });
        Ok(())
    }

    fn show(&mut self, choices: Choices, page: usize, room: (i32, i32), say: &dyn Fn(Told)) -> Result<(), String> {
        self.prepare(&choices, say)?;
        let set = self.set.as_ref().unwrap();
        let page = page.min(set.pages.count.saturating_sub(1));
        let (wide, high) = (set.pages.paper.whole.0 as f32, set.pages.paper.whole.1 as f32);
        let by = (room.0 as f32 / wide).min(room.1 as f32 / high);
        let (w, h) = (((wide * by) as i32).max(1), ((high * by) as i32).max(1));
        let marks = set.pages.marks(&self.work, page, &self.title, &choices, (w.max(h) * FINER) as u32)?;
        let large = draw(&marks, &set.pages.paper, ((w * FINER) as usize, (h * FINER) as usize));
        let is_grey = !choices.colour || !set.printer.can.colour;
        say(Told::Page { page, w, h, px: smaller(&large, w as usize, h as usize, is_grey) });
        Ok(())
    }

    fn print(&mut self, choices: Choices, file: Option<PathBuf>, say: &dyn Fn(Told)) -> Result<(), String> {
        self.prepare(&choices, say)?;
        let sideways = self.sideways(&choices);
        let set = self.set.as_ref().unwrap();
        let chosen = chosen(&choices.pages, set.pages.count).ok_or("There are no such pages")?;
        let mut pdf = Pdf::new(set.pages.paper, !choices.colour);
        for (at, page) in chosen.iter().enumerate() {
            say(Told::Printing(at, chosen.len()));
            pdf.add(&set.pages.marks(&self.work, *page, &self.title, &choices, u32::MAX)?);
        }
        let pdf = pdf.finish(&self.title);
        match file {
            Some(file) => std::fs::write(file, pdf).map_err(|error| kit::paper::why(&error))?,
            None if set.printer.is_file() => return Err("There is no place for the file".into()),
            None => set.printer.print(&pdf, &self.title, &choices, sideways)?,
        }
        say(Told::Done);
        Ok(())
    }
}
