//! The printers of this PC, what they can do, and how they are told to do it.

use crate::printer::{Abilities, Choices};
use windows::core::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Printing::*;
use windows::Win32::Storage::Xps::*;

/// The names of all printers. Fails if Windows' print service is off.
pub fn all() -> Result<Vec<String>> {
    let (mut size, mut count) = (0, 0);
    unsafe {
        let which = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
        let asked = EnumPrintersW(which, None, 4, None, &mut size, &mut count);
        if size == 0 {
            return asked.map(|()| Vec::new());
        }
        let mut buffer = vec![0u64; size as usize / 8 + 1];
        let bytes = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), size as usize);
        EnumPrintersW(which, None, 4, Some(bytes), &mut size, &mut count)?;
        let all = std::slice::from_raw_parts(buffer.as_ptr().cast::<PRINTER_INFO_4W>(), count as usize);
        let mut names: Vec<String> = all.iter().filter_map(|printer| printer.pPrinterName.to_string().ok()).collect();
        names.sort_by_key(|name| name.to_lowercase());
        Ok(names)
    }
}

fn usual() -> Option<String> {
    let mut name = [0u16; 512];
    let mut length = name.len() as u32;
    let found = unsafe { GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut length) }.as_bool();
    found.then(|| until_the_end(&name))
}

fn until_the_end(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

pub struct Printer {
    handle: PRINTER_HANDLE,
    name: HSTRING,
    /// How it is set up, in Windows' own words and with secrets of its driver behind them.
    mode: Vec<u64>,
    pub can: Abilities,
}

impl Drop for Printer {
    fn drop(&mut self) {
        let _ = unsafe { ClosePrinter(self.handle) };
    }
}

impl Printer {
    pub fn open(name: &str) -> Result<Self> {
        let name = if name.is_empty() { usual().or_else(|| all().ok()?.into_iter().next()).ok_or_else(Error::empty)? } else { name.into() };
        let mut this = Self { handle: PRINTER_HANDLE::default(), name: HSTRING::from(&name), mode: Vec::new(), can: Abilities { name, ..Default::default() } };
        unsafe {
            OpenPrinterW(&this.name, &mut this.handle, None)?;
            let size = DocumentPropertiesW(None, this.handle, &this.name, None, None, 0);
            this.mode = vec![0; usize::try_from(size).map_err(|_| Error::from_thread())?.max(size_of::<DEVMODEW>()) / 8 + 1];
            let mode = this.mode.as_mut_ptr().cast();
            if DocumentPropertiesW(None, this.handle, &this.name, Some(mode), None, DM_OUT_BUFFER.0) < 0 {
                return Err(Error::from_thread());
            }
            let port = this.port();
            let ask = |what, output| DeviceCapabilitiesW(&this.name, &HSTRING::from(&port), what, output, None);
            this.can.colour = ask(DC_COLORDEVICE, None) == 1;
            this.can.both_sides = ask(DC_DUPLEX, None) == 1;
            this.can.makes = match port.as_str() {
                "PORTPROMPT:" if this.can.name.contains("XPS") => Some("oxps"),
                "PORTPROMPT:" => Some("pdf"),
                _ => None,
            };
            let count = ask(DC_PAPERS, None).max(0) as usize;
            // Room for a few more, in case both answers differ.
            let (mut numbers, mut names) = (vec![0u16; count + 16], vec![0u16; (count + 16) * 64]);
            ask(DC_PAPERS, Some(PWSTR(numbers.as_mut_ptr())));
            ask(DC_PAPERNAMES, Some(PWSTR(names.as_mut_ptr())));
            this.can.papers = numbers[..count].iter().zip(names.chunks(64)).map(|(number, name)| (*number as i16, until_the_end(name))).filter(|(_, name)| !name.is_empty()).collect();
            this.can.paper = (*this.mode()).Anonymous1.Anonymous1.dmPaperSize;
        }
        Ok(this)
    }

    fn mode(&self) -> *const DEVMODEW {
        self.mode.as_ptr().cast()
    }

    unsafe fn port(&self) -> String {
        let mut size = 0;
        let _ = GetPrinterW(self.handle, 5, None, &mut size);
        let mut buffer = vec![0u64; size as usize / 8 + 1];
        let bytes = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), size as usize);
        if size == 0 || GetPrinterW(self.handle, 5, Some(bytes), &mut size).is_err() {
            return String::new();
        }
        (*buffer.as_ptr().cast::<PRINTER_INFO_5W>()).pPortName.to_string().unwrap_or_default()
    }

    /// Takes over what was chosen, as far as this printer can. Its driver has the last word.
    pub fn set(&mut self, choices: &Choices, sideways: bool) {
        let mut wanted = self.mode.clone();
        unsafe {
            let mode = &mut *wanted.as_mut_ptr().cast::<DEVMODEW>();
            let page = &mut mode.Anonymous1.Anonymous1;
            page.dmOrientation = if sideways { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
            page.dmPaperSize = choices.paper.filter(|paper| self.can.papers.iter().any(|(known, _)| known == paper)).unwrap_or(self.can.paper);
            page.dmCopies = choices.copies.clamp(1, 999) as i16;
            mode.dmCollate = DMCOLLATE_TRUE;
            mode.dmFields |= DM_ORIENTATION | DM_PAPERSIZE | DM_COPIES | DM_COLLATE;
            if self.can.colour {
                mode.dmColor = if choices.colour { DMCOLOR_COLOR } else { DMCOLOR_MONOCHROME };
                mode.dmFields |= DM_COLOR;
            }
            if self.can.both_sides {
                mode.dmDuplex = match (choices.both_sides, sideways) {
                    (false, _) => DMDUP_SIMPLEX,
                    (true, false) => DMDUP_VERTICAL,
                    (true, true) => DMDUP_HORIZONTAL,
                };
                mode.dmFields |= DM_DUPLEX;
            }
            let (out, input) = (self.mode.as_mut_ptr().cast(), wanted.as_ptr().cast());
            DocumentPropertiesW(None, self.handle, &self.name, Some(out), Some(input), DM_IN_BUFFER.0 | DM_OUT_BUFFER.0);
        }
    }

    /// Many drivers only make one copy, whatever they are told.
    pub fn copies_itself(&self) -> u32 {
        unsafe { DeviceCapabilitiesW(&self.name, &HSTRING::from(self.port()), DC_COPIES, None, None) }.max(1) as u32
    }

    /// Something to draw on, or only to measure with.
    pub fn paper(&self, only_measure: bool) -> Result<Sheet> {
        let mode = Some(self.mode());
        let dc = unsafe { if only_measure { CreateICW(w!("WINSPOOL"), &self.name, None, mode) } else { CreateDCW(w!("WINSPOOL"), &self.name, None, mode) } };
        if dc.is_invalid() { Err(Error::from_thread()) } else { Ok(Sheet(dc)) }
    }
}

pub struct Sheet(pub HDC);

impl Drop for Sheet {
    fn drop(&mut self) {
        let _ = unsafe { DeleteDC(self.0) };
    }
}
