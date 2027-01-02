//! What is on this PC, and what the catalogue has to say about it.

use super::catalogue::Catalogue;
use super::{names, portable};
use super::offer::{Kind, Place, Reach};
use kit::installed::{self, Installed};
use kit::registry::{number, text, MACHINE};
use windows::ApplicationModel::PackageSignatureKind;
use windows::core::{Result, HSTRING};
use windows::Management::Deployment::PackageManager;
use windows::Win32::Globalization::GetUserDefaultLocaleName;
use std::path::PathBuf;
use windows::Win32::System::SystemInformation::*;

/// Under this name the entry of a program that only had to be put somewhere says what it is.
pub const MARK: &str = "KSuitePackage";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct There {
    pub name: String,
    pub maker: String,
    pub version: String,
    /// For `Shelf`.
    pub icon: String,
    /// What it is called in the catalogue, if that knows it, and the newer version it has.
    pub id: Option<String>,
    pub newer: Option<String>,
    pub kind: Kind,
    pub reach: Reach,
    /// What its name says it is made for.
    processor: &'static str,
    /// The entry of a program, or the package of an app.
    pub entry: Installed,
    pub package: String,
}

impl There {
    fn from(all: &Catalogue, entry: Installed) -> Self {
        let own = text(kit::registry::USER, &format!(r"{}\{}", installed::LIST, entry.key), MARK).filter(|_| !entry.is_for_all);
        let is_put = own.is_some() || entry.remove.to_lowercase().contains("winget uninstall") || entry.remove.to_lowercase().contains("winget.exe\" uninstall");
        let found = own.as_ref().map_or_else(|| all.of_installed(&entry), |id| all.named(id));
        Self {
            name: entry.name.clone(),
            maker: entry.maker.clone(),
            version: entry.version.clone(),
            icon: entry.icon.clone(),
            id: found.map(|one| one.id.clone()),
            newer: found.filter(|one| one.is_newer_than(&entry.version)).map(|one| one.version.clone()),
            kind: if is_put { Kind::Portable } else if entry.is_msi { Kind::Msi } else { Kind::Exe },
            reach: if entry.is_for_all { Reach::Everyone } else { Reach::Mine },
            processor: match names::of_program(&entry.name).1 {
                Some(name) if name.ends_with("(X64)") => "x64",
                Some(name) if name.ends_with("(X86)") => "x86",
                Some(name) if name.ends_with("(Arm64)") => "arm64",
                _ => "",
            },
            entry,
            package: String::new(),
        }
    }

    /// Whether it is the same as this one, looked at again later.
    pub fn is(&self, other: &Self) -> bool {
        self.entry.key == other.entry.key && self.package == other.package && self.name == other.name
    }

    /// Everything that is found here is a program for people.
    pub fn is_program(&self) -> bool {
        true
    }

    /// Whether a newer version is listed with the others.
    pub fn is_outdated(&self) -> bool {
        self.newer.is_some()
    }

    /// From which version to which it would go.
    pub fn change(&self) -> String {
        format!("{} to {}", self.version, self.newer.as_deref().unwrap_or_default())
    }

    /// Why it must not be renewed, whatever the person wants.
    pub fn stays(&self) -> Option<&'static str> {
        let is_dressed = || kit::settings::folder().join("music").join("xpui.spa").exists();
        let is_kify = self.id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case("Spotify.Spotify")) && is_dressed();
        is_kify.then_some("Kify is made for the version you have")
    }

    /// Whether the person may say that it shall stay as it is.
    pub fn may_stay(&self) -> bool {
        self.stays().is_none()
    }

    pub fn may_go(&self) -> bool {
        true
    }

    /// What happens if it is removed.
    pub fn farewell(&self) -> String {
        if portable::name(&self.entry.key).is_some() { portable::GOES } else { "Its settings may stay on this PC." }.into()
    }

    /// Where it lies, if that is worth a word.
    pub fn place(&self) -> Option<&'static str> {
        (self.kind == Kind::Portable).then_some("A folder of its own, without an installer")
    }

    /// Start opens it.
    pub fn link(&self) -> Option<PathBuf> {
        None
    }
}

/// Everything that is installed, by name.
pub fn all(all: &Catalogue) -> Vec<There> {
    let mut found: Vec<There> = installed::all().into_iter().map(|entry| There::from(all, entry)).collect();
    found.extend(packages(all).unwrap_or_default());
    found.sort_by_key(|one| one.name.to_lowercase());
    found
}

/// Apps in packages, without the parts of Windows and what other apps are built on.
fn packages(all: &Catalogue) -> Result<Vec<There>> {
    let own = PackageManager::new()?.FindPackagesByUserSecurityId(&HSTRING::new())?;
    Ok(own.into_iter().filter_map(|package| {
        // Windows can do without this one, but nobody can look after its virus protection then.
        let is_needed = package.Id().ok()?.Name().ok()? == "Microsoft.SecHealthUI";
        let is_app = !is_needed && package.SignatureKind().ok()? != PackageSignatureKind::System && !package.IsFramework().ok()? && !package.IsResourcePackage().ok()?;
        let entries = package.GetAppListEntries().ok().filter(|entries| is_app && entries.Size().is_ok_and(|count| count > 0))?;
        let (id, app) = (package.Id().ok()?, entries.GetAt(0).ok()?.AppUserModelId().ok()?);
        let (name, version) = (package.DisplayName().ok()?.to_string(), id.Version().ok()?);
        let version = format!("{}.{}.{}.{}", version.Major, version.Minor, version.Build, version.Revision);
        let found = all.of_family(&id.FamilyName().ok()?.to_string());
        // The Store keeps its own apps new.
        let is_from_the_store = package.SignatureKind().ok()? == PackageSignatureKind::Store;
        (!name.is_empty()).then(|| There {
            maker: package.PublisherDisplayName().map_or(String::new(), |maker| maker.to_string()),
            icon: format!(r"shell:AppsFolder\{app}"),
            id: found.map(|one| one.id.clone()),
            newer: found.filter(|one| !is_from_the_store && one.is_newer_than(&version)).map(|one| one.version.clone()),
            kind: Kind::Msix,
            reach: Reach::Mine,
            package: id.FullName().map_or(String::new(), |name| name.to_string()),
            name,
            version,
            ..There::default()
        })
    }).collect())
}

/// This PC, for the choice of an installer.
pub fn place(there: Option<&There>) -> Place {
    let mut about = SYSTEM_INFO::default();
    unsafe { GetNativeSystemInfo(&mut about) };
    let build = |name: &str| text(MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", name);
    let number_of = |name: &str| number(MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", name).unwrap_or(0);
    let mut processors = match unsafe { about.Anonymous.Anonymous.wProcessorArchitecture } {
        PROCESSOR_ARCHITECTURE_ARM64 => vec!["arm64", "x64", "x86"],
        PROCESSOR_ARCHITECTURE_INTEL => vec!["x86"],
        _ => vec!["x64", "x86"],
    };
    // Whoever has the version for other programs of 32 bits has it for a reason.
    if let Some(at) = there.and_then(|there| processors.iter().position(|own| *own == there.processor)) {
        processors[..=at].rotate_right(1);
    }
    let mut language = [0u16; 85];
    let long = unsafe { GetUserDefaultLocaleName(&mut language) }.max(1) as usize;
    Place {
        processors,
        windows: format!("10.0.{}.{}", build("CurrentBuildNumber").unwrap_or_default(), number_of("UBR")),
        language: String::from_utf16_lossy(&language[..long - 1]),
        there: there.map(|there| (there.reach, there.kind)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_pc_is_known() {
        let place = place(None);
        assert!(!place.processors.is_empty() && place.windows.len() > 9 && place.language.len() >= 2, "{place:?}");
        let there = There { processor: "x86", reach: Reach::Mine, ..There::default() };
        assert_eq!(super::place(Some(&there)).processors[0], "x86");
        assert_eq!(super::place(Some(&there)).there, Some((Reach::Mine, Kind::Exe)));
    }
}
