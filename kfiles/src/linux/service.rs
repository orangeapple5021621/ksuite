//! What other programs ask for when they say "Show in folder": a service that every desktop has under the same name.

use kit::bus::{Bus, Sort, Value};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const SWITCH: &str = "--service";
const NAME: &str = "org.freedesktop.FileManager1";

/// Answers until nobody has asked for a while. The desktop starts it again when it is needed.
pub fn run() {
    const STAYS: Duration = Duration::from_secs(30);
    let Ok(mut bus) = Bus::session() else { return };
    if !bus.own(NAME).unwrap_or(false) {
        return;
    }
    while let Ok(Some(call)) = bus.next(STAYS) {
        if call.sort != Sort::Call {
            continue;
        }
        let paths = || call.values.first().map(Value::items).unwrap_or_default().iter().filter_map(|link| kit::uri::to_path(link.as_text()?)).collect::<Vec<PathBuf>>();
        let pass = call.values.get(1).and_then(Value::as_text).unwrap_or_default();
        let _ = match &*call.name {
            "ShowItems" | "ShowItemProperties" | "ShowFolders" => {
                let switch = match &*call.name {
                    "ShowItems" => Some("--select"),
                    "ShowItemProperties" => Some(super::shell::ABOUT),
                    _ => None,
                };
                paths().iter().for_each(|path| show(switch, path, pass));
                bus.answer(&call, &[])
            }
            "Introspect" => bus.answer(&call, &[DESCRIPTION.into()]),
            _ => bus.refuse(&call, "Files does not know that"),
        };
    }
}

fn show(switch: Option<&str>, path: &Path, pass: &str) {
    let Ok(own) = std::env::current_exe() else { return };
    let mut start = Command::new(own);
    start.args(switch).arg(path);
    if !pass.is_empty() {
        start.env("XDG_ACTIVATION_TOKEN", pass).env("DESKTOP_STARTUP_ID", pass);
    }
    if let Ok(mut window) = start.spawn() {
        std::thread::spawn(move || window.wait());
    }
}

const DESCRIPTION: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.freedesktop.FileManager1">
<method name="ShowFolders"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItems"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
<method name="ShowItemProperties"><arg type="as" name="URIs" direction="in"/><arg type="s" name="StartupId" direction="in"/></method>
</interface></node>"#;
