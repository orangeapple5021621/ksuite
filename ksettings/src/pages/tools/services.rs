//! Programs that Windows runs in the background, instead of `services.msc`.

use super::{ask, List};
use crate::rows::{Group, Row};
use kit::registry::{number, text, MACHINE};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::Services::*;

/// Windows ends or never starts again without these.
const NEEDED: [&str; 18] = [
    "rpcss", "rpceptmapper", "dcomlaunch", "lsm", "samss", "profsvc", "power", "plugplay", "brokerinfrastructure", "systemeventsbroker", "coremessagingregistrar",
    "usermanager", "staterepository", "schedule", "gpsvc", "keyiso", "winmgmt", "bfe",
];
const STARTS: [(&str, &str); 4] = [("By itself", "auto"), ("By itself, a little later", "later"), ("When something needs it", "manual"), ("Never", "never")];
const SERVICES: &str = r"SYSTEM\CurrentControlSet\Services";
const PATIENCE: Duration = Duration::from_secs(20);

static LIST: List = List::new();

struct Service {
    name: String,
    title: String,
    state: SERVICE_STATUS_CURRENT_STATE,
    start: usize,
}

pub fn read() -> Vec<Group> {
    let mut all = listed(SERVICE_WIN32, SERVICE_STATE_ALL).unwrap_or_default();
    all.sort_by_key(|service| service.title.to_lowercase());
    all.retain(|service| LIST.fits(&format!("{} {}", service.title, service.name)));
    let (on, off): (Vec<Service>, Vec<Service>) = all.into_iter().partition(|service| service.state != SERVICE_STOPPED);
    vec![
        Group::new("", vec![LIST.search("Name of a service")]),
        Group::new(format!("Running, {}", on.len()), on.iter().flat_map(rows).collect()),
        Group::new(format!("Not running, {}", off.len()), off.iter().flat_map(rows).collect()),
    ]
}

fn rows(service: &Service) -> Vec<Row> {
    let state = match service.state {
        SERVICE_RUNNING => "",
        SERVICE_STOPPED => "",
        SERVICE_PAUSED => "Paused  \u{B7}  ",
        _ => "Changing\u{2026}  \u{B7}  ",
    };
    let glyph = if service.start == 3 { "\u{E8D8}" } else { "\u{E912}" };
    LIST.entry(&service.name, glyph, service.title.clone(), format!("{state}Starts {}", STARTS[service.start].0.to_lowercase()), || {
        let about = about(&service.name).unwrap_or_default();
        let mut rows = Vec::new();
        if !about.is_empty() {
            rows.push(Row::value("", "What it does", "").note(about));
        }
        if is_needed(&service.name) {
            rows.push(Row::value("", "Windows cannot do without it", ""));
        } else {
            let own = service.name.clone();
            rows.push(Row::switch("", "Running", service.state == SERVICE_RUNNING, move |on| ask(&["service", &own, if on { "start" } else { "stop" }])));
            let own = service.name.clone();
            // Windows starts groups in their order and lets none of their services wait.
            let can_wait = service.start == 1 || !text(MACHINE, &format!(r"{SERVICES}\{own}"), "Group").is_some_and(|group| !group.is_empty());
            let starts: Vec<_> = STARTS.into_iter().filter(|(_, what)| can_wait || *what != "later").collect();
            let now = starts.iter().position(|(_, what)| *what == STARTS[service.start].1).unwrap_or(0);
            rows.push(Row::pick("", "Starts", starts.iter().map(|(words, _)| words.to_string()).collect(), now, move |i| ask(&["service", &own, starts[i].1])));
            if service.state == SERVICE_RUNNING {
                let own = service.name.clone();
                rows.push(Row::button("", "Stop and start it", "Do it", move || ask(&["service", &own, "again"])));
            }
        }
        rows.push(Row::value("", "Short name", service.name.clone()));
        rows
    })
}

fn is_needed(name: &str) -> bool {
    NEEDED.contains(&name.to_lowercase().as_str())
}

fn start_of(name: &str) -> usize {
    let key = format!(r"{SERVICES}\{name}");
    match (number(MACHINE, &key, "Start"), number(MACHINE, &key, "DelayedAutostart")) {
        (Some(2), Some(1)) => 1,
        (Some(4), _) => 3,
        (Some(3), _) => 2,
        _ => 0,
    }
}

/// The short and the full name of every driver that runs.
pub fn running_drivers() -> Vec<(String, String)> {
    listed(SERVICE_DRIVER, SERVICE_ACTIVE).unwrap_or_default().into_iter().map(|driver| (driver.name, driver.title)).collect()
}

fn listed(kind: ENUM_SERVICE_TYPE, state: ENUM_SERVICE_STATE) -> Result<Vec<Service>> {
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE)?);
        let (mut size, mut count) = (0, 0);
        let _ = EnumServicesStatusExW(*manager, SC_ENUM_PROCESS_INFO, kind, state, None, &mut size, &mut count, None, None);
        // The names lie behind the entries, which need their alignment.
        let mut buffer = vec![0u64; size as usize / 8 + 512];
        let bytes = std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), buffer.len() * 8);
        EnumServicesStatusExW(*manager, SC_ENUM_PROCESS_INFO, kind, state, Some(bytes), &mut size, &mut count, None, None)?;
        let all = std::slice::from_raw_parts(buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
        // Every user has their own copy of some, called like the first one with a number at its end.
        Ok(all.iter().map(|entry| {
            let name = entry.lpServiceName.to_string().unwrap_or_default();
            Service { title: entry.lpDisplayName.to_string().unwrap_or_default(), state: entry.ServiceStatusProcess.dwCurrentState, start: start_of(&name), name }
        }).collect())
    }
}

fn about(name: &str) -> Result<String> {
    unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let service = Owned::new(OpenServiceW(*manager, &HSTRING::from(name), SERVICE_QUERY_CONFIG)?);
        let mut buffer = [0u64; 1024];
        let (size, mut needed) = (size_of_val(&buffer), 0);
        QueryServiceConfig2W(*service, SERVICE_CONFIG_DESCRIPTION, Some(std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast(), size)), &mut needed)?;
        let words = (*buffer.as_ptr().cast::<SERVICE_DESCRIPTIONW>()).lpDescription;
        Ok(if words.is_null() { String::new() } else { words.to_string()? })
    }
}

pub fn is_running(name: &str) -> bool {
    let state = || unsafe {
        let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
        let service = Owned::new(OpenServiceW(*manager, &HSTRING::from(name), SERVICE_QUERY_STATUS)?);
        let mut status = SERVICE_STATUS::default();
        QueryServiceStatus(*service, &mut status)?;
        Result::Ok(status.dwCurrentState)
    };
    state().is_ok_and(|state| state == SERVICE_RUNNING)
}

/// Whether Windows may not even start it when it is needed.
pub fn is_off(name: &str) -> bool {
    start_of(name) == 3
}

/// Starts it, also if it runs already. This runs with administrator rights.
pub fn restart(name: &str) -> bool {
    set(name, "stop");
    set(name, "start") || is_running(name)
}

/// This runs with administrator rights.
pub fn set(name: &str, what: &str) -> bool {
    !is_needed(name) && unsafe { change(name, what) }.is_ok()
}

unsafe fn change(name: &str, what: &str) -> Result<()> {
    let manager = Owned::new(OpenSCManagerW(None, None, SC_MANAGER_CONNECT)?);
    let name = HSTRING::from(name);
    let rights = SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP | SERVICE_ENUMERATE_DEPENDENTS;
    match what {
        "start" => StartServiceW(*Owned::new(OpenServiceW(*manager, &name, SERVICE_START)?), None),
        "on" => {
            change(name.to_string_lossy().as_ref(), "auto")?;
            StartServiceW(*Owned::new(OpenServiceW(*manager, &name, SERVICE_START)?), None)
        }
        "off" => {
            change(name.to_string_lossy().as_ref(), "never")?;
            stop(*manager, *Owned::new(OpenServiceW(*manager, &name, rights)?))
        }
        "stop" => stop(*manager, *Owned::new(OpenServiceW(*manager, &name, rights)?)),
        "again" => {
            let service = Owned::new(OpenServiceW(*manager, &name, rights)?);
            stop(*manager, *service)?;
            StartServiceW(*service, None)
        }
        _ => {
            let start = match what {
                "auto" | "later" => SERVICE_AUTO_START,
                "manual" => SERVICE_DEMAND_START,
                "never" => SERVICE_DISABLED,
                _ => return Err(Error::empty()),
            };
            let service = Owned::new(OpenServiceW(*manager, &name, SERVICE_CHANGE_CONFIG)?);
            let same = SERVICE_NO_CHANGE;
            ChangeServiceConfigW(*service, ENUM_SERVICE_TYPE(same), start, SERVICE_ERROR(same), None, None, None, None, None, None, None)?;
            let later = SERVICE_DELAYED_AUTO_START_INFO { fDelayedAutostart: (what == "later").into() };
            // Windows only takes this for services that start by themselves.
            let done = ChangeServiceConfig2W(*service, SERVICE_CONFIG_DELAYED_AUTO_START_INFO, Some((&raw const later).cast()));
            if what == "later" { done } else { Ok(()) }
        }
    }
}

/// Ends a service, and before it those that need it.
unsafe fn stop(manager: SC_HANDLE, service: SC_HANDLE) -> Result<()> {
    let (mut buffer, mut size, mut count) = (vec![0u64; 8192], 0, 0);
    let entries = buffer.as_mut_ptr().cast::<ENUM_SERVICE_STATUSW>();
    if EnumDependentServicesW(service, SERVICE_ACTIVE, Some(entries), buffer.len() as u32 * 8, &mut size, &mut count).is_ok() {
        for entry in std::slice::from_raw_parts(entries, count as usize) {
            if is_needed(&entry.lpServiceName.to_string()?) {
                return Err(Error::empty());
            }
            let other = Owned::new(OpenServiceW(manager, entry.lpServiceName, SERVICE_STOP | SERVICE_QUERY_STATUS)?);
            end(*other)?;
        }
    }
    end(service)
}

unsafe fn end(service: SC_HANDLE) -> Result<()> {
    let (mut status, start) = (SERVICE_STATUS::default(), Instant::now());
    ControlService(service, SERVICE_CONTROL_STOP, &mut status)?;
    while status.dwCurrentState != SERVICE_STOPPED {
        if start.elapsed() > PATIENCE {
            return Err(Error::empty());
        }
        std::thread::sleep(Duration::from_millis(50));
        QueryServiceStatus(service, &mut status)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn services_are_found_and_the_needed_ones_are_safe() {
        let all = listed(SERVICE_WIN32, SERVICE_STATE_ALL).unwrap();
        let system = all.iter().find(|service| service.name == "RpcSs").unwrap();
        assert!(all.len() > 80 && system.state == SERVICE_RUNNING && system.start == 0 && !about("RpcSs").unwrap().is_empty());
        assert!(!set("RpcSs", "stop") && !set("rpcss", "never"));
    }
}
