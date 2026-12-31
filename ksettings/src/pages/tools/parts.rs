//! Parts of programs that other programs use, instead of "Component Services".

use super::{ask, complain, List};
use crate::rows::{Group, Row};
use kit::registry::{subkeys, text, MACHINE};
use windows::core::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::ComponentServices::*;
use windows::Win32::System::Variant::VARIANT;

const OLE: &str = r"SOFTWARE\Microsoft\Ole";
const OFFERS: &str = r"SOFTWARE\Classes\AppID";
/// Runs as a program of its own, not inside the one that uses it.
const ON_ITS_OWN: i32 = 1;

static LIST: List = List::new();

/// A package of parts that Windows runs together.
struct Package {
    id: String,
    name: String,
    about: String,
    is_on: bool,
    is_own: bool,
    is_windows: bool,
}

pub fn read() -> Vec<Group> {
    let is_open = text(MACHINE, OLE, "EnableDCOM").is_none_or(|word| word.eq_ignore_ascii_case("y"));
    let mut groups = vec![Group::new("", vec![
        Row::switch("\u{E774}", "Other PCs may use parts of programs here", is_open, |on| ask(&["parts for others", if on { "on" } else { "off" }]))
            .note("Hardly anybody needs it at home. Counts from the next start"),
        LIST.search("Name of a program or a part"),
    ])];
    match packages() {
        Ok(all) => groups.push(Group::new("Packages", all.iter().filter(|package| LIST.fits(&package.name)).flat_map(rows).collect())),
        Err(_) => complain("Windows' service for packages (COMSysApp) does not answer"),
    }
    let offers = offers();
    groups.push(Group::new(format!("Offered by programs, {}", offers.len()), offers.into_iter().flatten().collect()));
    groups
}

fn rows(package: &Package) -> Vec<Row> {
    let note = match (package.is_on, package.is_windows) {
        (false, _) => "Switched off",
        (true, true) => "Part of Windows",
        (true, false) => "",
    };
    LIST.entry(&package.id, "\u{E7B8}", package.name.clone(), note, || {
        let act = |what: &'static str| {
            let id = package.id.clone();
            move || ask(&["package", &id, what])
        };
        let mut rows = Vec::new();
        if !package.about.is_empty() {
            rows.push(Row::value("", "What it does", "").note(package.about.clone()));
        }
        if package.is_own {
            rows.push(Row::button("", "Start it", "Start", act("start")));
            rows.push(Row::button("", "Stop it", "Stop", act("stop")).note("It starts again when a program needs it"));
        } else {
            rows.push(Row::value("", "Runs inside the program that uses it", ""));
        }
        rows
    })
}

fn packages() -> Result<Vec<Package>> {
    unsafe {
        let all: ICatalogCollection = catalog()?.GetCollection(&"Applications".into())?.cast()?;
        all.Populate()?;
        let mut packages = (0..all.Count()?).map(|at| {
            let one: ICatalogObject = all.get_Item(at)?.cast()?;
            let is = |name: &str| one.get_Value(&name.into()).is_ok_and(|value| bool::try_from(&value).unwrap_or(false));
            Ok(Package {
                id: words(&one.Key()?),
                name: words(&one.Name()?),
                about: one.get_Value(&"Description".into()).map(|value| words(&value)).unwrap_or_default(),
                is_on: is("IsEnabled"),
                is_own: one.get_Value(&"Activation".into()).is_ok_and(|value| i32::try_from(&value).is_ok_and(|how| how == ON_ITS_OWN)),
                is_windows: is("IsSystem"),
            })
        }).collect::<Result<Vec<_>>>()?;
        packages.sort_by_key(|package| (package.is_windows, package.name.to_lowercase()));
        Ok(packages)
    }
}

fn catalog() -> Result<ICOMAdminCatalog> {
    unsafe { CoCreateInstance(&COMAdminCatalog, None, CLSCTX_INPROC_SERVER) }
}

fn words(value: &VARIANT) -> String {
    BSTR::try_from(value).map(|text| text.to_string()).unwrap_or_default()
}

fn offers() -> Vec<Vec<Row>> {
    let mut all: Vec<(String, String)> = subkeys(MACHINE, OFFERS).into_iter().filter(|id| id.starts_with('{')).filter_map(|id| {
        let name = text(MACHINE, &format!(r"{OFFERS}\{id}"), "").filter(|name| !name.trim().is_empty())?;
        LIST.fits(&format!("{name} {id}")).then_some((name, id))
    }).collect();
    all.sort_by_key(|(name, _)| name.to_lowercase());
    all.into_iter().map(|(name, id)| LIST.entry(&id, "\u{E943}", name, "", || {
        let known = |value: &str| text(MACHINE, &format!(r"{OFFERS}\{id}"), value).filter(|text| !text.is_empty());
        let mut rows = Vec::new();
        if let Some(service) = known("LocalService") {
            rows.push(Row::value("", "Runs as a service", service));
        }
        if let Some(account) = known("RunAs") {
            rows.push(Row::value("", "Runs as", match account.as_str() {
                "Interactive User" => "Whoever is signed in".into(),
                _ => account,
            }));
        }
        if let Some(pc) = known("RemoteServerName") {
            rows.push(Row::value("", "Runs on another PC", pc));
        }
        rows.push(Row::value("", "Number", id.clone()));
        rows
    })).collect()
}

/// This runs with administrator rights.
pub fn set_for_others(on: bool) -> bool {
    crate::admin::write_text(OLE, "EnableDCOM", if on { "Y" } else { "N" })
}

/// This runs with administrator rights.
pub fn set(id: &str, what: &str) -> bool {
    let id = &BSTR::from(id);
    catalog().and_then(|catalog| unsafe {
        match what {
            "start" => catalog.StartApplication(id),
            "stop" => catalog.ShutdownApplication(id),
            _ => Err(Error::empty()),
        }
    }).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_own_packages_are_listed() {
        crate::worker::prepare();
        let all = packages().unwrap();
        assert!(all.iter().any(|package| package.name == "System Application" && package.is_windows && package.is_own && package.is_on));
        assert!(all.iter().all(|package| package.id.starts_with('{') && !package.name.is_empty()));
        assert!(offers().len() > 50 && !set("{00000000-0000-0000-0000-000000000000}", "start"));
    }
}
