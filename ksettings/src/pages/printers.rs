//! Printers: which one is used, what waits in front of it, and finding new ones in the network.

use super::tools::{ask, List};
use super::Page;
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use crate::worker;
use std::sync::Mutex;
use windows::core::*;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::{IPropertyValue, IReference};
use windows::Win32::Graphics::Printing::*;

const GLYPH: &str = "\u{E749}";
/// Printers that tell the network about themselves, as those for phones do.
const NEARBY: &str = r#"System.Devices.AepService.ProtocolId:="{4526e8c1-8aac-4153-9b16-55e86ada0e54}" AND System.Devices.Dnssd.Domain:="local" AND System.Devices.Dnssd.ServiceName:="_ipp._tcp""#;
const ADDRESS: &str = "System.Devices.IpAddress";
const PORT: &str = "System.Devices.Dnssd.PortNumber";
const ABOUT: &str = "System.Devices.Dnssd.TextAttributes";

static LIST: List = List::new();

enum Search {
    Quiet,
    Looking,
    /// What each is called, and where it is.
    Found(Vec<(String, String)>),
    /// What is happening with this one.
    Adding(String, &'static str),
}

static SEARCH: Mutex<Search> = Mutex::new(Search::Quiet);

pub fn read() -> Vec<Group> {
    let Some(names) = names() else {
        return vec![Group::new("Printers", vec![Row::button(GLYPH, "Printing is switched off", "Switch on", || {
            ask(&["service", "Spooler", "auto"]);
            ask(&["service", "Spooler", "start"]);
        }).note("Windows' service for it does not run")])];
    };
    let usual = usual().unwrap_or_default();
    let own = names.into_iter().flat_map(|name| one(name, &usual)).collect();
    vec![Group::new("Printers", own), Group::new("Add a printer", add())]
}

fn one(name: String, usual: &str) -> Vec<Row> {
    let (is_usual, jobs) = (name == usual, jobs(&name));
    let waiting = match jobs.len() {
        0 => String::new(),
        1 => "1 thing waits".into(),
        count => format!("{count} things wait"),
    };
    let note = [if is_usual { "Used unless you choose another" } else { "" }, &waiting].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("  \u{B7}  ");
    LIST.entry(&name, GLYPH, name.clone(), note, || {
        let mut rows: Vec<Row> = jobs.into_iter().map(|(id, what, state)| {
            let printer = name.clone();
            Row::careful("", what, "Cancel", move || with(&printer, None, |printer| _ = unsafe { SetJobW(printer, id, 0, None, JOB_CONTROL_DELETE) })).note(state)
        }).collect();
        if !is_usual {
            let name = name.clone();
            rows.push(Row::button("", "Use it unless you choose another", "Use", move || _ = unsafe { SetDefaultPrinterW(&HSTRING::from(&name)) }));
        }
        let (test, gone) = (name.clone(), name.clone());
        rows.push(Row::button("", "Does it print?", "Try a page", move || try_out(&test)));
        rows.push(Row::careful("", "Remove it from this PC", "Remove", move || with(&gone, Some(0x000F_000C), |printer| _ = unsafe { DeletePrinter(printer) })));
        rows
    })
}

fn add() -> Vec<Row> {
    let look = |label| Row::button("\u{E721}", "In this network", label, look_around).note("It has to be switched on");
    let mut rows = match &*SEARCH.lock().unwrap() {
        Search::Quiet => vec![look("Look around")],
        Search::Looking => vec![Row::value("\u{E721}", "In this network", "Looking around\u{2026}")],
        Search::Adding(name, what) => vec![Row::value(GLYPH, name.as_str(), *what)],
        Search::Found(found) => {
            let row = |(name, place): &(String, String)| {
                let (shown, to) = (name.clone(), place.clone());
                Row::button(GLYPH, name.as_str(), "Add", move || begin(shown.clone(), to.clone())).note(place_only(place))
            };
            let again = look("Look again");
            found.iter().map(row).chain([if found.is_empty() { again.note("Nothing was found. Is it switched on?") } else { again }]).collect()
        }
    };
    rows.push(Row::field("\u{E774}", "By its address", "", r"Such as 192.168.1.20 or \\PC\printer", |text| {
        let text = text.trim();
        if !text.is_empty() {
            begin(text.into(), address(text));
        }
    }).note("Of the printer itself, or of a PC that shares one"));
    rows
}

fn place_only(place: &str) -> &str {
    place.split("//").nth(1).unwrap_or(place).split(['/', ':']).next().unwrap_or_default()
}

/// What somebody typed, in the words that Windows wants.
fn address(text: &str) -> String {
    match text {
        shared if shared.starts_with(r"\\") => shared.into(),
        whole if whole.contains("://") => whole.into(),
        host if host.contains('/') => format!("ipp://{host}"),
        host if host.contains(':') => format!("ipp://{host}/ipp/print"),
        host => format!("ipp://{host}:631/ipp/print"),
    }
}

fn set(search: Search) {
    *SEARCH.lock().unwrap() = search;
    worker::load(Page::Devices);
}

fn look_around() {
    *SEARCH.lock().unwrap() = Search::Looking;
    std::thread::spawn(|| {
        worker::prepare();
        set(Search::Found(nearby().unwrap_or_default()));
    });
}

fn nearby() -> Result<Vec<(String, String)>> {
    let wanted: Vec<HSTRING> = [ADDRESS, PORT, ABOUT].map(HSTRING::from).into();
    let all = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(&HSTRING::from(NEARBY), &windows_collections::IIterable::from(wanted), DeviceInformationKind::AssociationEndpointService)?.join()?;
    let mut found: Vec<(String, String)> = Vec::new();
    for one in all {
        let about = one.Properties()?;
        let value = |name: &str| about.Lookup(&HSTRING::from(name)).and_then(|value| value.cast::<IPropertyValue>());
        let words = |name: &str| {
            let mut words = Array::new();
            value(name).and_then(|value| value.GetStringArray(&mut words)).map(|()| words.iter().map(HSTRING::to_string).collect::<Vec<_>>()).unwrap_or_default()
        };
        let Some(host) = words(ADDRESS).into_iter().find(|address| address.contains('.')) else { continue };
        let port = about.Lookup(&HSTRING::from(PORT)).and_then(|port| port.cast::<IReference<u16>>()?.Value()).unwrap_or(631);
        let path = words(ABOUT).iter().find_map(|line| line.strip_prefix("rp=").map(String::from)).unwrap_or("ipp/print".into());
        let place = format!("ipp://{host}:{port}/{path}");
        if !found.iter().any(|(_, known)| *known == place) {
            found.push((one.Name()?.to_string(), place));
        }
    }
    Ok(found)
}

fn begin(name: String, place: String) {
    *SEARCH.lock().unwrap() = Search::Adding(name.clone(), "Adding it\u{2026}");
    std::thread::spawn(move || {
        worker::prepare();
        let is_shared = place.starts_with(r"\\");
        // Windows lets users add what another PC shares. For the rest somebody has to agree.
        let worked = if is_shared { connect(&place).is_ok() } else { crate::admin::ask(&["printer", &name, &place]) };
        if !worked {
            set(Search::Adding(name, "It did not answer, or it was not allowed"));
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        set(Search::Quiet);
    });
}

fn connect(place: &str) -> Result<()> {
    let directory = Directory::open(r"ROOT\StandardCimv2")?;
    directory.have(&directory.kind("MSFT_Printer")?, "AddConnection", &[("ConnectionName", BSTR::from(place).into())]).map(|_| ())
}

/// Runs with administrator rights.
pub fn install(name: &str, place: &str) -> Result<()> {
    if !place.starts_with("ipp://") && !place.starts_with("ipps://") && !place.starts_with("http") {
        return Err(Error::empty());
    }
    let directory = Directory::open(r"ROOT\StandardCimv2")?;
    // Without a name of its own it gets the one that the printer tells.
    let named = [("IppURL", BSTR::from(place).into()), ("Name", BSTR::from(name).into())];
    directory.have(&directory.kind("MSFT_Printer")?, "AddByAdaptivePort", &named[..if name.contains(['.', ':', '/']) { 1 } else { 2 }]).map(|_| ())
}

fn try_out(printer: &str) {
    let folder = std::env::temp_dir().join("K Suite print");
    let page = folder.join("Test page.txt");
    let text = format!("This page came out of {printer}.\n\nIf you can read it, everything works.\n\nabcdefghijklmnopqrstuvwxyz\nABCDEFGHIJKLMNOPQRSTUVWXYZ\n0123456789\n");
    if std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&page, text)).is_ok() {
        if let Some(program) = kit::sibling("kprint.exe") {
            let _ = std::process::Command::new(program).args(["--once", "--printer", printer]).arg(page).spawn();
        }
    }
}

fn usual() -> Option<String> {
    let (mut name, mut length) = ([0u16; 512], 512);
    let found = unsafe { GetDefaultPrinterW(Some(PWSTR(name.as_mut_ptr())), &mut length) }.as_bool();
    found.then(|| String::from_utf16_lossy(name.split(|unit| *unit == 0).next().unwrap_or_default()))
}

/// None if the service for printing does not run.
fn names() -> Option<Vec<String>> {
    let which = PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS;
    let list = unsafe { list(|into, size, count| EnumPrintersW(which, None, 4, into, size, count)) }?;
    let mut names: Vec<String> = list.each::<PRINTER_INFO_4W>().iter().map(|printer| unsafe { printer.pPrinterName.to_string() }.unwrap_or_default()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    Some(names)
}

/// The numbers, names and states of what waits.
fn jobs(printer: &str) -> Vec<(u32, String, String)> {
    let mut all = Vec::new();
    with(printer, None, |printer| {
        let Some(list) = (unsafe { list(|into, size, count| EnumJobsW(printer, 0, 200, 1, into, size, count)) }) else { return };
        let words = |text: PWSTR| if text.is_null() { String::new() } else { unsafe { text.to_string() }.unwrap_or_default() };
        all.extend(list.each::<JOB_INFO_1W>().iter().map(|job| (job.JobId, words(job.pDocument), state(job.Status, job.PagesPrinted, job.TotalPages))));
    });
    all
}

fn state(state: u32, printed: u32, pages: u32) -> String {
    let is = |what: u32| state & what != 0;
    let words = if is(JOB_STATUS_ERROR) {
        "Something went wrong"
    } else if is(JOB_STATUS_PAPEROUT) {
        "There is no paper"
    } else if is(JOB_STATUS_OFFLINE) {
        "The printer is switched off or far away"
    } else if is(JOB_STATUS_USER_INTERVENTION) {
        "The printer needs you"
    } else if is(JOB_STATUS_DELETING) {
        "Going away"
    } else if is(JOB_STATUS_PRINTING) {
        return if pages > 1 { format!("Printing, {printed} of {pages} pages") } else { "Printing".into() };
    } else {
        "Waits for its turn"
    };
    words.into()
}

struct Answer {
    /// It holds pointers, so it needs their alignment.
    buffer: Vec<u64>,
    count: usize,
}

impl Answer {
    fn each<T>(&self) -> &[T] {
        unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast(), self.count) }
    }
}

unsafe fn list(ask: impl Fn(Option<&mut [u8]>, &mut u32, &mut u32) -> Result<()>) -> Option<Answer> {
    let (mut size, mut count) = (0, 0);
    if ask(None, &mut size, &mut count).is_ok() {
        return Some(Answer { buffer: vec![0], count: 0 });
    }
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
    let bytes = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), size as usize);
    ask(Some(bytes), &mut size, &mut count).ok()?;
    Some(Answer { buffer, count: count as usize })
}

fn with(name: &str, rights: Option<u32>, act: impl FnOnce(PRINTER_HANDLE)) {
    let mut printer = PRINTER_HANDLE::default();
    let rights = rights.map(|rights| PRINTER_DEFAULTSW { DesiredAccess: PRINTER_ACCESS_RIGHTS(rights), ..Default::default() });
    unsafe {
        if OpenPrinterW(&HSTRING::from(name), &mut printer, rights.as_ref().map(|rights| rights as *const _)).is_ok() {
            act(printer);
            let _ = ClosePrinter(printer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_completed() {
        assert_eq!(
            ["192.168.1.20", "printer.local:8631", "nas/printers/home", "ipp://a/b", r"\\PC\printer"].map(address),
            ["ipp://192.168.1.20:631/ipp/print", "ipp://printer.local:8631/ipp/print", "ipp://nas/printers/home", "ipp://a/b", r"\\PC\printer"]
        );
        assert_eq!(place_only("ipp://192.168.1.20:631/ipp/print"), "192.168.1.20");
        assert!(install("x", "file:///c:/windows").is_err());
    }

    #[test]
    fn states_say_the_worst_first() {
        assert_eq!(state(JOB_STATUS_PRINTING, 2, 5), "Printing, 2 of 5 pages");
        assert_eq!(state(JOB_STATUS_PRINTING | JOB_STATUS_PAPEROUT, 2, 5), "There is no paper");
        assert_eq!(state(0, 0, 0), "Waits for its turn");
    }
}
