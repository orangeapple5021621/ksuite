//! Printers: which one is used, what waits in front of it, and finding new ones in the network.

use super::nearby::{words, Finder, Question, Search};
use super::tools::{ask, List};
use crate::rows::{Group, Row};
use crate::wmi::Directory;
use crate::worker;
use windows::core::*;
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Foundation::IReference;
use windows::Win32::Graphics::Printing::*;

const GLYPH: &str = "\u{E749}";
/// Printers that tell the network about themselves, as those for phones do.
const NEARBY: &str = r#"System.Devices.AepService.ProtocolId:="{4526e8c1-8aac-4153-9b16-55e86ada0e54}" AND System.Devices.Dnssd.Domain:="local" AND System.Devices.Dnssd.ServiceName:="_ipp._tcp""#;
const ADDRESS: &str = "System.Devices.IpAddress";
const PORT: &str = "System.Devices.Dnssd.PortNumber";
const ABOUT: &str = "System.Devices.Dnssd.TextAttributes";

const CIM: &str = r"ROOT\StandardCimv2";
const DRIVER: &str = "driver";
const PORT_KIND: &str = "port";

static LIST: List = List::new();

/// How a printer is set up.
#[derive(Default)]
struct About {
    driver: String,
    port: String,
    is_shared: bool,
    is_paused: bool,
}

/// What each is called, and where it is.
static FINDER: Finder<(String, String)> = Finder::new();

pub fn read() -> Vec<Group> {
    let Some(names) = names() else {
        return vec![Group::new("Printers", vec![Row::button(GLYPH, "Printing is switched off", "Switch on", || {
            ask(&["service", "Spooler", "auto"]);
            ask(&["service", "Spooler", "start"]);
        }).note("Windows' service for it does not run")])];
    };
    let usual = usual().unwrap_or_default();
    let abouts: Vec<About> = names.iter().filter_map(|name| about(name)).collect();
    let mut own: Vec<Row> = names.into_iter().flat_map(|name| one(name, &usual)).collect();
    own.extend(behind(&abouts));
    vec![Group::new("Printers", own), Group::new("Add a printer", add())]
}

/// The drivers and ways to a printer that Windows has, also those that are left from printers of before.
fn behind(printers: &[About]) -> Vec<Row> {
    let list = |what: &'static str, used: fn(&About) -> &String, title: &str| {
        LIST.entry(what, "\u{E950}", title, "", || {
            // New printers need those of Windows itself.
            let row = |(name, is_windows): (String, bool)| match (is_windows, printers.iter().any(|printer| *used(printer) == name)) {
                (_, true) => Row::value("", name, "In use"),
                (true, _) => Row::value("", name, "Part of Windows"),
                _ => Row::careful("", name.clone(), "Remove", move || ask(&["printer needs no", what, &name])),
            };
            let names = parts(what);
            if names.is_empty() { vec![Row::value("", "There are none", "")] } else { names.into_iter().map(row).collect() }
        })
    };
    [list(DRIVER, |printer| &printer.driver, "Drivers of printers"), list(PORT_KIND, |printer| &printer.port, "Ways to printers in the network")].concat()
}

/// Their names, and whether they come with Windows. The ports that every PC has are not among them.
fn parts(what: &str) -> Vec<(String, bool)> {
    let kind = if what == DRIVER { "MSFT_PrinterDriver" } else { "MSFT_PrinterPort" };
    let all = Directory::open(CIM).and_then(|directory| directory.find(&format!("SELECT * FROM {kind}"))).unwrap_or_default();
    let mut names: Vec<_> = all.iter().filter(|one| one.text("PortMonitor") != "Local Monitor").map(|one| (one.text("Name"), one.text("Manufacturer") == "Microsoft")).collect();
    names.sort_by_key(|(name, _)| name.to_lowercase());
    names.dedup();
    names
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
        if let Some(about) = about(&name) {
            let set = |what: &'static str| {
                let name = name.clone();
                move |on: bool| ask(&["printer is", &name, what, if on { "on" } else { "off" }])
            };
            rows.push(Row::switch("", "Let it pause", about.is_paused, set("paused")).note("What you print waits until it goes on"));
            rows.push(Row::switch("", "Others in this network may use it", about.is_shared, set("shared")).note("Only while this PC is on, and if they may reach it"));
            let old = name.clone();
            rows.push(Row::field("", "Name", name.clone(), "A name", move |new| if !new.trim().is_empty() && new.trim() != old {
                ask(&["printer is", &old, "called", new.trim()]);
                LIST.open(new.trim());
            }));
            rows.push(Row::value("", "Driver", "").note(about.driver));
            rows.push(Row::value("", "Way to it", "").note(about.port));
        }
        rows.push(Row::careful("", "Remove it from this PC", "Remove", move || with(&gone, Some(PRINTER_ALL_ACCESS.0), |printer| _ = unsafe { DeletePrinter(printer) })));
        rows
    })
}

fn add() -> Vec<Row> {
    let look = |label| Row::button("\u{E721}", "In this network", label, look_around).note("It has to be switched on");
    let mut rows = match &*FINDER.search() {
        Search::Quiet => vec![look("Look around")],
        Search::Busy(name, what) => vec![Row::value(GLYPH, name.as_str(), what.as_str())],
        Search::Looking(found) => offers(found).chain([Row::value("\u{E721}", "In this network", "Looking around\u{2026}")]).collect(),
        Search::Found(found) if found.is_empty() => vec![look("Look again").note("Nothing was found. Is it switched on?")],
        Search::Found(found) => offers(found).chain([look("Look again")]).collect(),
    };
    rows.push(Row::field("\u{E774}", "By its address", "", r"Such as 192.168.1.20 or \\PC\printer", |text| {
        let text = text.trim();
        if !text.is_empty() {
            begin(text.into(), address(text));
        }
    }).note("Of the printer itself, or of a PC that shares one"));
    rows
}

fn offers(found: &[(String, String)]) -> impl Iterator<Item = Row> + '_ {
    found.iter().map(|(name, place)| {
        let (shown, to) = (name.clone(), place.clone());
        Row::button(GLYPH, name.as_str(), "Add", move || begin(shown.clone(), to.clone())).note(place_only(place))
    })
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

fn look_around() {
    FINDER.look(vec![question()], place, |found, one| {
        let is_new = !found.iter().any(|(_, place)| *place == one.1);
        if is_new {
            found.push(one);
        }
        is_new
    });
}

fn question() -> Question {
    Question { which: NEARBY.into(), wanted: &[ADDRESS, PORT, ABOUT], kind: DeviceInformationKind::AssociationEndpointService }
}

/// What it is called, and where it is, once it has told both.
fn place(one: &DeviceInformation) -> Option<(String, String)> {
    let host = words(one, ADDRESS).into_iter().find(|address| address.contains('.'))?;
    let port = one.Properties().and_then(|about| about.Lookup(&HSTRING::from(PORT))?.cast::<IReference<u16>>()?.Value()).unwrap_or(631);
    let path = words(one, ABOUT).iter().find_map(|line| line.strip_prefix("rp=").map(String::from)).unwrap_or("ipp/print".into());
    Some((one.Name().ok()?.to_string(), format!("ipp://{host}:{port}/{path}")))
}

fn begin(name: String, place: String) {
    FINDER.busy(&name, "Adding it\u{2026}");
    std::thread::spawn(move || {
        worker::prepare();
        let is_shared = place.starts_with(r"\\");
        // Windows lets users add what another PC shares. For the rest somebody has to agree.
        let worked = if is_shared { connect(&place).is_ok() } else { crate::admin::ask(&["printer", &name, &place]) };
        if !worked {
            FINDER.busy(&name, "It did not answer, or it was not allowed");
            std::thread::sleep(std::time::Duration::from_secs(4));
        }
        FINDER.set(Search::Quiet);
    });
}

fn connect(place: &str) -> Result<()> {
    let directory = Directory::open(CIM)?;
    directory.have(&directory.kind("MSFT_Printer")?, "AddConnection", &[("ConnectionName", BSTR::from(place).into())]).map(|_| ())
}

/// Runs with administrator rights.
pub fn install(name: &str, place: &str) -> Result<()> {
    if !place.starts_with("ipp://") && !place.starts_with("ipps://") && !place.starts_with("http") {
        return Err(Error::empty());
    }
    let directory = Directory::open(CIM)?;
    // Without a name of its own it gets the one that the printer tells.
    let named = [("IppURL", BSTR::from(place).into()), ("Name", BSTR::from(name).into())];
    directory.have(&directory.kind("MSFT_Printer")?, "AddByAdaptivePort", &named[..if name.contains(['.', ':', '/']) { 1 } else { 2 }]).map(|_| ())
}

fn text(text: PWSTR) -> String {
    if text.is_null() { String::new() } else { unsafe { text.to_string() }.unwrap_or_default() }
}

fn about(name: &str) -> Option<About> {
    let mut found = None;
    with(name, None, |printer| {
        let answer = unsafe { list(|into, size, count| GetPrinterW(printer, 2, into, size).inspect(|()| *count = 1)) };
        found = answer.and_then(|answer| answer.each::<PRINTER_INFO_2W>().first().map(|about| About {
            driver: text(about.pDriverName),
            port: text(about.pPortName),
            is_shared: about.Attributes & PRINTER_ATTRIBUTE_SHARED != 0,
            is_paused: about.Status & PRINTER_STATUS_PAUSED != 0,
        }));
    });
    found
}

/// Runs with administrator rights.
pub fn set(name: &str, what: &str, to: &str) -> Result<()> {
    let mut worked = Err(Error::empty());
    with(name, Some(PRINTER_ALL_ACCESS.0), |printer| worked = unsafe {
        match what {
            "paused" => SetPrinterW(printer, 0, None, if to == "on" { PRINTER_CONTROL_PAUSE } else { PRINTER_CONTROL_RESUME }),
            _ => change(printer, what, to),
        }
    });
    worked
}

unsafe fn change(printer: PRINTER_HANDLE, what: &str, to: &str) -> Result<()> {
    let answer = list(|into, size, count| GetPrinterW(printer, 2, into, size).inspect(|()| *count = 1)).ok_or_else(Error::empty)?;
    let mut about = *answer.each::<PRINTER_INFO_2W>().first().ok_or_else(Error::empty)?;
    // Who may use it stays as it is.
    (about.pSecurityDescriptor, about.pDevMode) = (Default::default(), std::ptr::null_mut());
    let mut new: Vec<u16> = to.encode_utf16().chain([0]).collect();
    match (what, to) {
        ("called", _) => about.pPrinterName = PWSTR(new.as_mut_ptr()),
        ("shared", "on") => {
            about.Attributes |= PRINTER_ATTRIBUTE_SHARED;
            if text(about.pShareName).is_empty() {
                about.pShareName = about.pPrinterName;
            }
        }
        ("shared", _) => about.Attributes &= !PRINTER_ATTRIBUTE_SHARED,
        _ => return Err(Error::empty()),
    }
    SetPrinterW(printer, 2, Some((&raw const about).cast()), 0)
}

/// Takes away a driver, or a way to a printer that is gone. Runs with administrator rights.
pub fn let_go(what: &str, name: &str) -> Result<()> {
    if what == DRIVER {
        const WITH_UNUSED_FILES: u32 = 1;
        return unsafe { DeletePrinterDriverExW(None, None, &HSTRING::from(name), WITH_UNUSED_FILES, 0) }.ok();
    }
    let directory = Directory::open(CIM)?;
    let all = directory.find("SELECT * FROM MSFT_PrinterPort")?;
    directory.remove(all.iter().find(|port| port.text("Name") == name).ok_or_else(Error::empty)?)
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
        all.extend(list.each::<JOB_INFO_1W>().iter().map(|job| (job.JobId, text(job.pDocument), state(job.Status, job.PagesPrinted, job.TotalPages))));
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
    use super::super::nearby::Nearby;
    use super::*;

    /// Needs `pretend` of kpage's examples in the network.
    #[test]
    #[ignore = "needs a printer that listens"]
    fn a_printer_tells_where_it_is() {
        worker::prepare();
        let begin = std::time::Instant::now();
        let found = Nearby::new(&[question()]).filter_map(|one| place(&one)).find(|(name, _)| name.contains("Pretend"));
        println!("{:?} {found:?}", begin.elapsed());
        assert!(found.unwrap().1.ends_with(":8090/ipp/print"));
    }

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
