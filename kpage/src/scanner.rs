//! Scanners, as Windows' Image Acquisition shows them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use windows::core::{implement, Error, Interface, Result, BSTR, HRESULT, HSTRING};
use windows::Win32::Devices::ImageAcquisition::*;
use windows::Win32::Foundation::{ERROR_NOT_READY, S_FALSE, S_OK};
use windows::Win32::System::Com::StructuredStorage::{InitPropVariantFromCLSID, PROPSPEC, PROPSPEC_0, PROPVARIANT, PRSPEC_PROPID};
use windows::Win32::System::Com::{CoCreateInstance, IStream, CLSCTX_LOCAL_SERVER, STGM_CREATE, STGM_READWRITE};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

/// What lies under the numbers of a device, such as "scanner".
const SCANNER: i32 = 1;
const USUAL_DOTS: [i32; 8] = [75, 100, 150, 200, 300, 400, 600, 1200];
/// Windows' name for "as many pages as there are".
const EVERY_PAGE: i32 = 0;
const WHOLE_SHEET_IN_THE_MIDDLE: i32 = 1;
const WHOLE_SHEET_AT_THE_RIGHT: i32 = 2;
const SHEET_REGISTRATION: u32 = 3078;

#[derive(Clone, PartialEq, Debug)]
pub struct Known {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Source {
    #[default]
    Glass,
    Feeder,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Colour {
    #[default]
    Colour,
    Grey,
    Black,
}

/// One place that pages are read from. Sizes are in inches.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Bed {
    pub size: (f32, f32),
    pub dots: Vec<i32>,
    pub colours: Vec<Colour>,
    pub both_sides: bool,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Abilities {
    pub glass: Option<Bed>,
    pub feeder: Option<Bed>,
}

impl Abilities {
    pub fn bed(&self, source: Source) -> Option<&Bed> {
        match source {
            Source::Glass => self.glass.as_ref(),
            Source::Feeder => self.feeder.as_ref(),
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Choices {
    pub source: Source,
    pub both_sides: bool,
    pub colour: Colour,
    pub dots: i32,
    /// Left, top, width and height in inches. All of it without this.
    pub area: Option<[f32; 4]>,
}

pub struct Scanner {
    glass: Option<IWiaItem2>,
    feeder: Option<IWiaItem2>,
    pub can: Abilities,
}

unsafe fn manager() -> Result<IWiaDevMgr2> {
    CoCreateInstance(&WiaDevMgr2, None, CLSCTX_LOCAL_SERVER)
}

fn spec(which: u32) -> PROPSPEC {
    PROPSPEC { ulKind: PRSPEC_PROPID, Anonymous: PROPSPEC_0 { propid: which } }
}

unsafe fn told(store: &IWiaPropertyStorage, which: u32) -> Option<PROPVARIANT> {
    let mut value = PROPVARIANT::default();
    store.ReadMultiple(1, &spec(which), &mut value).ok()?;
    Some(value)
}

unsafe fn number(store: &IWiaPropertyStorage, which: u32) -> Option<i32> {
    i32::try_from(&told(store, which)?).ok()
}

unsafe fn text(store: &IWiaPropertyStorage, which: u32) -> Option<String> {
    Some(BSTR::try_from(&told(store, which)?).ok()?.to_string())
}

/// Several numbers belong together, and are only right with each other.
unsafe fn set(store: &IWiaPropertyStorage, numbers: &[(u32, i32)]) -> Result<()> {
    let specs: Vec<PROPSPEC> = numbers.iter().map(|(which, _)| spec(*which)).collect();
    let values: Vec<PROPVARIANT> = numbers.iter().map(|(_, value)| PROPVARIANT::from(*value)).collect();
    store.WriteMultiple(numbers.len() as u32, specs.as_ptr(), values.as_ptr(), WIA_IPA_FIRST)
}

/// What a number may be: each of these, or everything from the first to the second.
#[derive(Clone, PartialEq, Debug)]
enum Allowed {
    These(Vec<i32>),
    Between(i32, i32),
    /// Any of these bits.
    Bits(i32),
}

unsafe fn allowed(store: &IWiaPropertyStorage, which: u32) -> Option<Allowed> {
    let (mut flags, mut value) = (0u32, PROPVARIANT::default());
    store.GetPropertyAttributes(1, &spec(which), &mut flags, &mut value).ok()?;
    let list = value.Anonymous.Anonymous.Anonymous.cal;
    let numbers = if list.pElems.is_null() { &[][..] } else { std::slice::from_raw_parts(list.pElems, list.cElems as usize) };
    read_allowed(flags, numbers)
}

fn read_allowed(flags: u32, numbers: &[i32]) -> Option<Allowed> {
    let at = |place: u32| numbers.get(place as usize).copied();
    match () {
        _ if flags & WIA_PROP_LIST != 0 => Some(Allowed::These(numbers.get(WIA_LIST_VALUES as usize..)?.to_vec())),
        _ if flags & WIA_PROP_RANGE != 0 => Some(Allowed::Between(at(WIA_RANGE_MIN)?, at(WIA_RANGE_MAX)?)),
        // First the usual value, then all that are possible.
        _ if flags & WIA_PROP_FLAG != 0 => Some(Allowed::Bits(at(1)?)),
        _ => None,
    }
}

fn usual_dots(allowed: Option<Allowed>, now: Option<i32>) -> Vec<i32> {
    let found: Vec<i32> = match &allowed {
        Some(Allowed::These(all)) if USUAL_DOTS.iter().any(|dots| all.contains(dots)) => USUAL_DOTS.into_iter().filter(|dots| all.contains(dots)).collect(),
        Some(Allowed::These(all)) => all.clone(),
        Some(Allowed::Between(least, most)) => USUAL_DOTS.into_iter().filter(|dots| (*least..=*most).contains(dots)).collect(),
        _ => Vec::new(),
    };
    if found.is_empty() { vec![now.unwrap_or(300)] } else { found }
}

fn colours(allowed: Option<Allowed>) -> Vec<Colour> {
    const ALL: [(Colour, u32); 3] = [(Colour::Colour, WIA_DATA_COLOR), (Colour::Grey, WIA_DATA_GRAYSCALE), (Colour::Black, WIA_DATA_THRESHOLD)];
    let is_there = |data: u32| match &allowed {
        Some(Allowed::These(all)) => all.contains(&(data as i32)),
        _ => true,
    };
    ALL.into_iter().filter(|(_, data)| is_there(*data)).map(|(colour, _)| colour).collect()
}

pub fn all() -> Result<Vec<Known>> {
    unsafe {
        let devices = manager()?.EnumDeviceInfo(WIA_DEVINFO_ENUM_LOCAL as i32)?;
        let mut found = Vec::new();
        loop {
            let (mut device, mut count) = (None, 0);
            if devices.Next(1, &mut device, &mut count).is_err() || count == 0 {
                return Ok(found);
            }
            let Some(device) = device else { return Ok(found) };
            let is_scanner = number(&device, WIA_DIP_DEV_TYPE).is_some_and(|kind| kind >> 16 & 0xFFFF == SCANNER);
            if let (true, Some(id)) = (is_scanner, text(&device, WIA_DIP_DEV_ID)) {
                let name = text(&device, WIA_DIP_DEV_NAME).filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Scanner".into());
                found.push(Known { id, name });
            }
        }
    }
}

impl Bed {
    unsafe fn of(item: &IWiaItem2) -> Result<Self> {
        let store: IWiaPropertyStorage = item.cast()?;
        let inches = |which| number(&store, which).map_or(0.0, |size| size as f32 / 1000.0);
        let size = (inches(WIA_IPS_MAX_HORIZONTAL_SIZE), inches(WIA_IPS_MAX_VERTICAL_SIZE));
        let sides = match allowed(&store, WIA_IPS_DOCUMENT_HANDLING_SELECT) {
            Some(Allowed::Bits(bits)) => bits as u32,
            _ => 0,
        };
        Ok(Self {
            size: (if size.0 > 0.5 { size.0 } else { 8.5 }, if size.1 > 0.5 { size.1 } else { 11.7 }),
            dots: usual_dots(allowed(&store, WIA_IPS_XRES), number(&store, WIA_IPS_XRES)),
            colours: colours(allowed(&store, WIA_IPA_DATATYPE)),
            both_sides: sides & DUPLEX != 0,
        })
    }
}

impl Scanner {
    pub fn open(id: &str) -> Result<Self> {
        unsafe {
            let root = manager()?.CreateDevice(0, &BSTR::from(id))?;
            let children = root.EnumChildItems(None)?;
            let mut scanner = Self { glass: None, feeder: None, can: Abilities::default() };
            loop {
                let (mut item, mut count) = (None, 0);
                if children.Next(1, &mut item, &mut count).is_err() || count == 0 {
                    break;
                }
                let Some(item) = item else { break };
                let kind = item.GetItemCategory()?;
                if kind == WIA_CATEGORY_FLATBED && scanner.glass.is_none() {
                    scanner.can.glass = Some(Bed::of(&item)?);
                    scanner.glass = Some(item);
                } else if kind == WIA_CATEGORY_FEEDER && scanner.feeder.is_none() {
                    scanner.can.feeder = Some(Bed::of(&item)?);
                    scanner.feeder = Some(item);
                }
            }
            if scanner.glass.is_none() && scanner.feeder.is_none() {
                return Err(WIA_ERROR_INVALID_COMMAND.into());
            }
            Ok(scanner)
        }
    }

    /// Reads what lies there into files, one for each page. `tell` hears how far it is, and of each page that is done.
    pub fn read(&self, choices: &Choices, folder: &Path, is_look: bool, stop: Arc<AtomicBool>, tell: impl Fn(Heard) + Send + Sync + 'static) -> Result<()> {
        let (item, bed) = match choices.source {
            Source::Glass => (&self.glass, &self.can.glass),
            Source::Feeder => (&self.feeder, &self.can.feeder),
        };
        let (Some(item), Some(bed)) = (item, bed) else { return Err(WIA_ERROR_INVALID_COMMAND.into()) };
        unsafe {
            let store: IWiaPropertyStorage = item.cast()?;
            let format = InitPropVariantFromCLSID(&WiaImgFmt_BMP)?;
            store.WriteMultiple(1, &spec(WIA_IPA_FORMAT), &format, WIA_IPA_FIRST)?;
            // Not every scanner has a quicker way to look.
            let _ = set(&store, &[(WIA_IPS_PREVIEW, is_look as i32)]);
            if choices.source == Source::Feeder {
                let sides = if choices.both_sides && bed.both_sides { DUPLEX } else { FRONT_ONLY };
                let _ = set(&store, &[(WIA_IPS_DOCUMENT_HANDLING_SELECT, sides as i32)]);
                let _ = set(&store, &[(WIA_IPS_PAGES, EVERY_PAGE)]);
            }
            let (intent, data) = match choices.colour {
                Colour::Colour => (WIA_INTENT_IMAGE_TYPE_COLOR, WIA_DATA_COLOR),
                Colour::Grey => (WIA_INTENT_IMAGE_TYPE_GRAYSCALE, WIA_DATA_GRAYSCALE),
                Colour::Black => (WIA_INTENT_IMAGE_TYPE_TEXT, WIA_DATA_THRESHOLD),
            };
            set(&store, &[(WIA_IPS_CUR_INTENT, intent as i32)]).or_else(|_| set(&store, &[(WIA_IPA_DATATYPE, data as i32)]))?;
            set(&store, &[(WIA_IPS_XRES, choices.dots), (WIA_IPS_YRES, choices.dots)])?;
            let hangs = if choices.source == Source::Feeder { number(&store, SHEET_REGISTRATION).unwrap_or(0) } else { 0 };
            let [x, y, w, h] = in_dots(choices.area, bed.size, choices.dots, hangs);
            set(&store, &[(WIA_IPS_XPOS, x), (WIA_IPS_YPOS, y), (WIA_IPS_XEXTENT, w), (WIA_IPS_YEXTENT, h)])?;

            let problem = Arc::new(Mutex::new(S_OK));
            let sink: IWiaTransferCallback = Sink { folder: folder.into(), pages: Mutex::default(), stop: stop.clone(), problem: problem.clone(), tell: Box::new(tell) }.into();
            let result = item.cast::<IWiaTransfer>()?.Download(0, &sink);
            let problem = *problem.lock().unwrap();
            match result {
                _ if stop.load(Relaxed) => Ok(()),
                Err(error) => Err(error),
                Ok(()) if problem.is_err() => Err(problem.into()),
                Ok(()) => Ok(()),
            }
        }
    }
}

/// Where a part lies on a bed, in the dots of the scan. A feeder may hold narrow sheets in the middle or at the right.
fn in_dots(area: Option<[f32; 4]>, bed: (f32, f32), dots: i32, hangs: i32) -> [i32; 4] {
    let whole = ((bed.0 * dots as f32) as i32, (bed.1 * dots as f32) as i32);
    let Some([x, y, w, h]) = area else { return [0, 0, whole.0, whole.1] };
    let (w, h) = (((w * dots as f32).round() as i32).clamp(1, whole.0), ((h * dots as f32).round() as i32).clamp(1, whole.1));
    let x = match hangs {
        WHOLE_SHEET_IN_THE_MIDDLE => (whole.0 - w) / 2,
        WHOLE_SHEET_AT_THE_RIGHT => whole.0 - w,
        _ => (x * dots as f32).round() as i32,
    };
    [x.clamp(0, whole.0 - w), ((y * dots as f32).round() as i32).clamp(0, whole.1 - h), w, h]
}

pub enum Heard {
    /// The page that is being read, and how much of it is there.
    Part(usize, f32),
    Page(PathBuf),
}

#[implement(IWiaTransferCallback)]
struct Sink {
    folder: PathBuf,
    /// The file of each page, and whether all of it is there.
    pages: Mutex<Vec<(PathBuf, bool)>>,
    stop: Arc<AtomicBool>,
    problem: Arc<Mutex<HRESULT>>,
    tell: Box<dyn Fn(Heard) + Send + Sync>,
}

impl Sink {
    /// Another page begins, or it is over, so the one before is whole.
    fn finish(&self) {
        let ready: Vec<PathBuf> = self.pages.lock().unwrap().iter_mut().filter(|(_, is_told)| !is_told).map(|(file, is_told)| {
            *is_told = true;
            file.clone()
        }).collect();
        ready.into_iter().for_each(|file| (self.tell)(Heard::Page(file)));
    }
}

impl IWiaTransferCallback_Impl for Sink_Impl {
    fn TransferCallback(&self, _: i32, about: *const WiaTransferParams) -> Result<()> {
        if self.stop.load(Relaxed) {
            // Windows takes this as the wish to end.
            return Err(Error::from_hresult(S_FALSE));
        }
        let Some(about) = (unsafe { about.as_ref() }) else { return Ok(()) };
        if about.hrErrorStatus.is_err() {
            *self.problem.lock().unwrap() = about.hrErrorStatus;
        }
        match about.lMessage as u32 {
            WIA_TRANSFER_MSG_STATUS => {
                let page = self.pages.lock().unwrap().len().max(1) - 1;
                (self.tell)(Heard::Part(page, about.lPercentComplete.clamp(0, 100) as f32 / 100.0));
            }
            WIA_TRANSFER_MSG_END_OF_STREAM => self.finish(),
            _ => {}
        }
        Ok(())
    }

    fn GetNextStream(&self, _: i32, _: &BSTR, _: &BSTR) -> Result<IStream> {
        let mut pages = self.pages.lock().unwrap();
        let file = self.folder.join(format!("{}.bmp", pages.len() + 1));
        let stream = unsafe { SHCreateStreamOnFileEx(&HSTRING::from(file.as_path()), (STGM_CREATE | STGM_READWRITE).0, 0, true, None)? };
        pages.push((file, false));
        Ok(stream)
    }
}

/// Whether that only means that the feeder is empty.
pub fn is_end(problem: &Error) -> bool {
    problem.code() == WIA_ERROR_PAPER_EMPTY
}

pub fn in_words(problem: &Error) -> String {
    const WORDS: [(HRESULT, &str); 15] = [
        (WIA_ERROR_PAPER_EMPTY, "There is no paper in the feeder"),
        (WIA_ERROR_PAPER_JAM, "Paper is stuck in the scanner"),
        (WIA_ERROR_PAPER_PROBLEM, "Something is wrong with the paper"),
        (WIA_ERROR_MULTI_FEED, "The scanner took several sheets at once"),
        (ERROR_NOT_READY.to_hresult(), "The scanner does not answer. Is it switched on?"),
        (WIA_ERROR_OFFLINE, "The scanner is switched off or not connected"),
        (WIA_ERROR_BUSY, "The scanner is busy"),
        (WIA_ERROR_WARMING_UP, "The scanner is still warming up"),
        (WIA_ERROR_USER_INTERVENTION, "The scanner needs your help. Its display may say why"),
        (WIA_ERROR_COVER_OPEN, "The scanner is open"),
        (WIA_ERROR_LAMP_OFF, "The lamp of the scanner is off"),
        (WIA_ERROR_DEVICE_COMMUNICATION, "The scanner does not answer"),
        (WIA_ERROR_DEVICE_LOCKED, "The scanner is locked"),
        (WIA_ERROR_NETWORK_RESERVATION_FAILED, "Somebody else is using the scanner"),
        (WIA_ERROR_INCORRECT_HARDWARE_SETTING, "The scanner can't do that"),
    ];
    /// The service is disabled.
    const IS_OFF: [i32; 2] = [0x8007_0422_u32 as i32, 0x8008_0005_u32 as i32];
    let code = problem.code();
    match WORDS.iter().find(|(own, _)| *own == code) {
        Some((_, words)) => (*words).into(),
        None if IS_OFF.contains(&code.0) => "Windows' scanning is switched off. Start \u{201C}Windows Image Acquisition\u{201D} in Settings > Tools > Services".into(),
        None if problem.message().is_empty() => format!("The scanner did not do it ({:X})", code.0),
        None => problem.message().trim_end_matches('.').into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_scanner_allows_is_read() {
        assert_eq!(read_allowed(WIA_PROP_LIST | WIA_PROP_READ, &[3, 300, 100, 300, 600]), Some(Allowed::These(vec![100, 300, 600])));
        assert_eq!(read_allowed(WIA_PROP_RANGE, &[50, 300, 1200, 1]), Some(Allowed::Between(50, 1200)));
        assert_eq!(read_allowed(WIA_PROP_FLAG, &[1, 5]), Some(Allowed::Bits(5)));
        assert_eq!(read_allowed(WIA_PROP_NONE, &[]), None);
        assert_eq!(read_allowed(WIA_PROP_LIST, &[]), None);
    }

    #[test]
    fn only_usual_dots_are_offered() {
        assert_eq!(usual_dots(Some(Allowed::Between(50, 400)), None), [75, 100, 150, 200, 300, 400]);
        assert_eq!(usual_dots(Some(Allowed::These(vec![300, 301, 600])), None), [300, 600]);
        assert_eq!(usual_dots(Some(Allowed::These(vec![240])), None), [240]);
        assert_eq!(usual_dots(None, Some(200)), [200]);
        assert_eq!(colours(Some(Allowed::These(vec![3, 2]))), [Colour::Colour, Colour::Grey]);
        assert_eq!(colours(None).len(), 3);
    }

    #[test]
    fn parts_stay_on_the_bed() {
        let bed = (8.5, 11.7);
        assert_eq!(in_dots(None, bed, 100, 0), [0, 0, 850, 1170]);
        assert_eq!(in_dots(Some([1.0, 2.0, 3.0, 4.0]), bed, 100, 0), [100, 200, 300, 400]);
        assert_eq!(in_dots(Some([7.0, 11.0, 3.0, 4.0]), bed, 100, 0), [550, 770, 300, 400], "pushed back onto it");
        assert_eq!(in_dots(Some([0.0, 0.0, 6.5, 11.0]), bed, 100, WHOLE_SHEET_IN_THE_MIDDLE), [100, 0, 650, 1100]);
        assert_eq!(in_dots(Some([0.0, 0.0, 9.0, 14.0]), bed, 100, WHOLE_SHEET_AT_THE_RIGHT), [0, 0, 850, 1170]);
    }
}
