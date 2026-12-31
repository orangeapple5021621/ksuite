//! Scanners: those this PC knows, and finding new ones in the network.

use super::nearby::{words, Finder, Nearby, Question, Search};
use super::tools::List;
use super::Page;
use crate::rows::{Group, Row};
use crate::worker;
use std::sync::Mutex;
use std::time::Duration;
use windows::core::*;
use windows::Devices::Enumeration::*;
use windows::Foundation::{IPropertyValue, TypedEventHandler};

const GLYPH: &str = "\u{E8FE}";
/// The two languages that scanners in a network speak, eSCL and WSD.
const LANGUAGES: [&str; 2] = ["{9c81228c-d354-40b0-bac3-d8af2fd8ce5a}", "{782232aa-a2f9-4993-971b-aedc551346b0}"];
/// The ids of the first kind begin with this.
const ESCL: &str = "Escl#";
const KIND: &str = "System.Devices.Aep.Category";
const PLACE: &str = "System.Devices.DeviceInstanceId";

static LIST: List = List::new();

/// A scanner in the network, as Windows sees it before it belongs to this PC.
#[derive(Clone, Debug, PartialEq)]
struct Endpoint {
    id: String,
    name: String,
    /// Kept, because asking for it by its id takes half a minute again.
    device: Option<DeviceInformation>,
}

static FINDER: Finder<Endpoint> = Finder::new();
/// The one that is being removed.
static LEAVING: Mutex<Option<String>> = Mutex::new(None);

pub fn read() -> Vec<Group> {
    let own = own().unwrap_or_default().into_iter().flat_map(one).collect();
    vec![Group::new("Scanners", own), Group::new("Add a scanner", add())]
}

struct Known {
    name: String,
    /// One with a cable goes when it is unplugged.
    is_far: bool,
}

fn one(Known { name, is_far }: Known) -> Vec<Row> {
    if matches!(&*LEAVING.lock().unwrap(), Some(leaving) if *leaving == name) {
        return vec![Row::value(GLYPH, name, "Removing it\u{2026}")];
    }
    let id = name.clone();
    LIST.entry(&id, GLYPH, name.clone(), if is_far { "In the network" } else { "With a cable" }, move || {
        let scan = Row::button("", "Scan something with it", "Scan", || {
            if let Some(program) = kit::sibling("kpage.exe") {
                let _ = std::process::Command::new(program).spawn();
            }
        });
        let gone = is_far.then(|| Row::careful("", "Remove it from this PC", "Remove", move || remove(name.clone())));
        std::iter::once(scan).chain(gone).collect()
    })
}

fn add() -> Vec<Row> {
    let look = |label| Row::button("\u{E721}", "In this network", label, look_around);
    let offers = |found: &[Endpoint]| {
        let row = |found: &Endpoint| {
            let one = found.clone();
            Row::button(GLYPH, found.name.as_str(), "Add", move || begin(one.clone()))
        };
        found.iter().map(row).collect::<Vec<_>>()
    };
    match &*FINDER.search() {
        Search::Quiet => vec![look("Look around").note("It has to be switched on. One with a cable comes by itself")],
        Search::Busy(name, what) => vec![Row::value(GLYPH, name.as_str(), what.as_str())],
        Search::Looking(found) => {
            let looking = Row::value("\u{E721}", "In this network", "Looking around\u{2026}").note("Takes about half a minute");
            offers(found).into_iter().chain([looking]).collect()
        }
        Search::Found(found) => {
            let again = look("Look again").note(if found.is_empty() { "Nothing new was found. Is it switched on?" } else { "It has to be switched on" });
            offers(found).into_iter().chain([again]).collect()
        }
    }
}

fn look_around() {
    FINDER.look(questions(false), scanner, note);
}

/// Many speak both languages, and are to be in the list once. The first language needs less.
fn note(found: &mut Vec<Endpoint>, one: Endpoint) -> bool {
    match found.iter_mut().find(|known| known.name == one.name) {
        Some(known) if one.id.starts_with(ESCL) => *known = one,
        Some(_) => {}
        None => {
            found.push(one);
            return true;
        }
    }
    false
}

fn begin(one: Endpoint) {
    FINDER.busy(&one.name, "Adding it\u{2026}");
    std::thread::spawn(move || {
        worker::prepare();
        if join(&one).is_ok_and(|worked| worked) {
            wait_until(|| is_own(&one.name));
        } else {
            FINDER.busy(&one.name, "It did not answer");
            std::thread::sleep(Duration::from_secs(4));
        }
        FINDER.set(Search::Quiet);
    });
}

fn remove(name: String) {
    *LEAVING.lock().unwrap() = Some(name.clone());
    std::thread::spawn(move || {
        worker::prepare();
        if known(true).find(|one| one.name == name).is_some_and(|one| forget(&one).is_ok()) {
            wait_until(|| !is_own(&name));
        }
        *LEAVING.lock().unwrap() = None;
        worker::load(Page::Devices);
    });
}

/// Windows changes its list a moment after it has said that all is done.
fn wait_until(is_so: impl Fn() -> bool) {
    (0..40).take_while(|_| !is_so()).for_each(|_| std::thread::sleep(Duration::from_millis(500)));
}

fn is_own(name: &str) -> bool {
    own().unwrap_or_default().iter().any(|own| own.name == name)
}

fn known(is_paired: bool) -> impl Iterator<Item = Endpoint> {
    Nearby::new(&questions(is_paired)).filter_map(|one| scanner(&one))
}

fn own() -> Result<Vec<Known>> {
    let which = DeviceInformation::GetAqsFilterFromDeviceClass(DeviceClass::ImageScanner)?;
    let wanted = windows_collections::IIterable::from(vec![HSTRING::from(PLACE)]);
    let mut all: Vec<Known> = Vec::new();
    for one in DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&which, &wanted)?.join()? {
        let name = one.Name()?.to_string();
        let place = one.Properties()?.Lookup(&HSTRING::from(PLACE)).and_then(|place| place.cast::<IPropertyValue>()?.GetString()).unwrap_or_default();
        if !all.iter().any(|known| known.name == name) {
            all.push(Known { name, is_far: place.to_string().to_uppercase().starts_with("SWD\\") });
        }
    }
    Ok(all)
}

/// Whether what a device says about itself has to do with paper.
fn scans(kinds: &[String]) -> bool {
    kinds.iter().any(|kind| ["scan", "multifunction", "imaging"].iter().any(|word| kind.to_lowercase().contains(word)))
}

fn questions(is_paired: bool) -> Vec<Question> {
    let pair = if is_paired { "True" } else { "False" };
    let question = |language: &str| Question {
        which: format!("System.Devices.Aep.ProtocolId:=\"{language}\" AND System.Devices.Aep.IsPaired:=System.StructuredQueryType.Boolean#{pair}"),
        wanted: &[KIND],
        kind: DeviceInformationKind::AssociationEndpoint,
    };
    LANGUAGES.map(question).into()
}

/// Printers and televisions speak the second language too.
fn scanner(one: &DeviceInformation) -> Option<Endpoint> {
    let id = one.Id().ok()?.to_string();
    (id.starts_with(ESCL) || scans(&words(one, KIND))).then(|| Some(Endpoint { name: one.Name().ok()?.to_string(), id, device: Some(one.clone()) }))?
}

fn join(one: &Endpoint) -> Result<bool> {
    let pairing = one.device.as_ref().ok_or_else(Error::empty)?.Pairing()?.Custom()?;
    pairing.PairingRequested(&TypedEventHandler::new(|_, request: Ref<DevicePairingRequestedEventArgs>| request.ok()?.Accept()))?;
    let status = pairing.PairAsync(DevicePairingKinds::ConfirmOnly)?.join()?.Status()?;
    Ok([DevicePairingResultStatus::Paired, DevicePairingResultStatus::AlreadyPaired].contains(&status))
}

fn forget(one: &Endpoint) -> Result<()> {
    one.device.as_ref().ok_or_else(Error::empty)?.Pairing()?.UnpairAsync()?.join()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_reads_paper_is_a_scanner() {
        let kinds = |all: &[&str]| scans(&all.iter().map(|kind| kind.to_string()).collect::<Vec<_>>());
        assert!(kinds(&["Computer.Printer", "MultiFunctionPrinter"]) && kinds(&["Imaging.Scanner"]));
        assert!(!kinds(&["Computer.Desktop"]) && !kinds(&[]));
    }

    #[test]
    fn who_speaks_both_languages_is_there_once() {
        let one = |id: &str, name: &str| Endpoint { id: id.into(), name: name.into(), device: None };
        let mut found = Vec::new();
        [one("Wsd#1", "Office"), one("Escl#1", "Office"), one("Wsd#2", "Hall"), one("Wsd#1", "Office")].into_iter().for_each(|one| _ = note(&mut found, one));
        assert_eq!(found, [one("Escl#1", "Office"), one("Wsd#2", "Hall")]);
    }

    /// Needs `pretend`, the scanner of kpage's examples, in the same virtual machine.
    #[test]
    #[ignore = "changes the devices of this PC"]
    fn a_scanner_comes_and_goes() {
        worker::prepare();
        let find = |is_paired| {
            let begin = std::time::Instant::now();
            let one = known(is_paired).find(|one| one.name.contains("Pretend"));
            println!("{:?} {one:?}", begin.elapsed());
            one
        };
        let is_ours = || own().unwrap().iter().any(|own| own.name.contains("Pretend") && own.is_far);
        if is_ours() {
            forget(&find(true).unwrap()).unwrap();
        }
        let one = find(false).expect("it is not in the network");
        assert!(join(&one).unwrap());
        std::thread::sleep(Duration::from_secs(8));
        assert!(is_ours());
        forget(&find(true).unwrap()).unwrap();
        std::thread::sleep(Duration::from_secs(5));
        assert!(!is_ours());
        assert!(join(&find(false).unwrap()).unwrap());
    }
}
