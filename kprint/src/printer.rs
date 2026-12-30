//! The printers of this PC, what they can do, and how they are told to do it.

use windows::core::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::Printing::*;
use windows::Win32::Storage::Xps::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Choices {
    /// Empty for the usual one.
    pub printer: String,
    pub copies: u32,
    /// Empty for all of them.
    pub pages: String,
    pub paper: Option<i16>,
    /// Nobody has said, so it follows what is printed.
    pub sideways: Option<bool>,
    pub colour: bool,
    pub both_sides: bool,
    pub size: Size,
    pub numbers: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Fit,
    Fill,
    Real,
}

impl Default for Choices {
    fn default() -> Self {
        Self { printer: String::new(), copies: 1, pages: String::new(), paper: None, sideways: None, colour: true, both_sides: false, size: Size::Fit, numbers: true }
    }
}

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Abilities {
    pub name: String,
    /// Numbers and names of its papers, and the one it takes by itself.
    pub papers: Vec<(i16, String)>,
    pub paper: i16,
    pub colour: bool,
    pub both_sides: bool,
    /// It makes a file of this kind instead of using paper.
    pub makes: Option<&'static str>,
}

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

/// Which pages somebody means by `1-3, 5`, counted from 0. Nothing if it makes no sense.
pub fn chosen(text: &str, count: usize) -> Option<Vec<usize>> {
    let text = text.trim().trim_end_matches(',');
    if text.is_empty() {
        return Some((0..count).collect());
    }
    let mut pages = Vec::new();
    for part in text.split([',', ';']).map(str::trim) {
        let (from, to) = match part.split_once(['-', '\u{2013}']) {
            Some((from, "")) => (from.trim(), None),
            Some((from, to)) => (from.trim(), Some(to.trim())),
            None => (part, Some(part)),
        };
        let from: usize = if from.is_empty() { 1 } else { from.parse().ok()? };
        let to: usize = to.map_or(Some(count), |to| to.parse().ok())?.min(count);
        if from == 0 || from > to {
            return None;
        }
        pages.extend(from - 1..to);
    }
    Some(pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_understood() {
        assert_eq!(chosen("", 3), Some(vec![0, 1, 2]));
        assert_eq!(chosen("1-2, 4", 5), Some(vec![0, 1, 3]));
        assert_eq!(chosen("3-", 4), Some(vec![2, 3]));
        assert_eq!((chosen("-2", 4), chosen("2,", 4)), (Some(vec![0, 1]), Some(vec![1])));
        assert_eq!(chosen("4-99", 5), Some(vec![3, 4]));
        assert!([chosen("0", 5), chosen("6", 5), chosen("3-2", 5), chosen("a", 5), chosen("1,,2", 5)].iter().all(Option::is_none));
    }
}
