//! What the catalogue says about one version of a program, and which of its installers is the one for this PC.

use super::version;
use crate::yaml::Node;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// One that nobody knows how to handle without looking.
    #[default]
    Exe,
    Inno,
    Nullsoft,
    Burn,
    Msi,
    Msix,
    /// The program itself, which only has to be put somewhere.
    Portable,
    Zip,
    Other,
}

impl Kind {
    fn from(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "exe" | "" => Self::Exe,
            "inno" => Self::Inno,
            "nullsoft" => Self::Nullsoft,
            "burn" => Self::Burn,
            "msi" | "wix" => Self::Msi,
            "msix" | "appx" => Self::Msix,
            "portable" => Self::Portable,
            "zip" => Self::Zip,
            _ => Self::Other,
        }
    }

    /// What makes it do its work without questions.
    fn quiet(self) -> &'static str {
        match self {
            Self::Inno => "/SP- /VERYSILENT /SUPPRESSMSGBOXES /NORESTART",
            Self::Nullsoft => "/S",
            Self::Burn | Self::Msi => "/quiet /norestart",
            _ => "",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Unsaid,
    Mine,
    Everyone,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installer {
    pub processor: String,
    pub kind: Kind,
    /// What is in the archive, if it is one.
    pub inside: Kind,
    /// The files in the archive, and the commands they are called by.
    pub files: Vec<(String, String)>,
    pub address: String,
    pub sum: String,
    pub reach: Reach,
    pub language: String,
    pub windows: String,
    /// The words that make it quiet, and those that also belong to it.
    pub quiet: String,
    pub more: String,
    /// What is added when an older version is there.
    pub renews: String,
    pub needs_admin: bool,
    /// Whether it may not run as administrator.
    pub hates_admin: bool,
    pub good: Vec<i64>,
    /// What its other answers mean, in the words of the catalogue.
    pub answers: Vec<(i64, String)>,
    pub needs: Vec<String>,
    pub not_for: Vec<String>,
    pub families: Vec<String>,
    /// Whether an older version has to go first, or has to renew itself.
    pub removes_first: bool,
    pub denies: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub id: String,
    pub version: String,
    pub name: String,
    pub maker: String,
    pub about: String,
    pub site: String,
    pub licence: String,
    pub licence_site: String,
    pub news: String,
    pub hint: String,
    /// What has to be agreed to: its name, and its words or where they are.
    pub agreements: Vec<(String, String)>,
    pub installers: Vec<Installer>,
}

/// What matters about this PC and about what is there already.
#[derive(Clone, Debug, Default)]
pub struct Place {
    /// The processors whose programs run here, the best first.
    pub processors: Vec<&'static str>,
    pub windows: String,
    pub language: String,
    pub there: Option<(Reach, Kind)>,
}

impl Offer {
    pub fn from(node: &Node) -> Option<Self> {
        // The words of the maker are often in another language, with English ones beside them.
        let is_english = node.text("PackageLocale").to_lowercase().starts_with("en");
        let other = node.list("Localization").iter().find(|one| !is_english && one.text("PackageLocale").to_lowercase().starts_with("en"));
        let read = |key: &str| other.map(|one| one.text(key)).filter(|text| !text.is_empty()).unwrap_or_else(|| node.text(key));
        let first = |keys: &[&str]| keys.iter().map(|key| read(key)).find(|text| !text.is_empty()).unwrap_or_default();
        let agreements = node.list("Agreements").iter().map(|one| (one.text("AgreementLabel"), [one.text("AgreementUrl"), one.text("Agreement")].into_iter().find(|text| !text.is_empty()).unwrap_or_default()));
        Some(Self {
            id: node.text("PackageIdentifier"),
            version: node.text("PackageVersion"),
            name: Some(read("PackageName")).filter(|name| !name.is_empty())?,
            maker: read("Publisher"),
            about: first(&["Description", "ShortDescription"]),
            site: first(&["PackageUrl", "PublisherUrl"]),
            licence: read("License"),
            licence_site: read("LicenseUrl"),
            news: read("ReleaseNotesUrl"),
            hint: read("InstallationNotes"),
            agreements: agreements.collect(),
            installers: node.list("Installers").iter().map(|one| installer(node, one)).collect(),
        })
    }

    /// The installer for this PC, or why there is none.
    pub fn best(&self, place: &Place) -> Result<&Installer, &'static str> {
        let rank = |one: &Installer| place.processors.iter().position(|own| own.eq_ignore_ascii_case(&one.processor)).or(one.processor.eq_ignore_ascii_case("neutral").then_some(0));
        let handled: Vec<&Installer> = self.installers.iter().filter(|one| one.kind != Kind::Other && one.inside != Kind::Other && !one.address.is_empty()).collect();
        if handled.is_empty() {
            return Err("It comes in a form that only the website of its maker can help with");
        }
        let runs = |one: &&Installer| rank(one).is_some() && !one.not_for.iter().any(|own| place.processors.first().is_some_and(|first| first.eq_ignore_ascii_case(own)));
        let own: Vec<&Installer> = handled.into_iter().filter(runs).collect();
        if own.is_empty() {
            return Err("There is none for the processor of this PC");
        }
        let new_enough: Vec<&Installer> = own.into_iter().filter(|one| one.windows.is_empty() || version::compare(&place.windows, &one.windows).is_ge()).collect();
        if new_enough.is_empty() {
            return Err("It needs a newer Windows");
        }
        let fits_there = |one: &&Installer| place.there.is_none_or(|(reach, kind)| {
            let same_reach = one.reach == Reach::Unsaid || reach == Reach::Unsaid || one.reach == reach;
            same_reach && family(effective(one)) == family(kind)
        });
        let usual: Vec<&Installer> = new_enough.into_iter().filter(fits_there).collect();
        let speaks = |one: &Installer| {
            let (own, theirs) = (place.language.to_lowercase(), one.language.to_lowercase());
            let main = |name: &str| name.split('-').next().unwrap_or_default().to_string();
            match () {
                _ if theirs.is_empty() => 1,
                _ if theirs == own => 0,
                _ if main(&theirs) == main(&own) => 1,
                _ if main(&theirs) == "en" => 2,
                _ => 3,
            }
        };
        // One that puts itself into Start is what people mean by installing; the rest is for those who type commands.
        let order = |one: &&Installer| (rank(one), speaks(one), matches!(effective(one), Kind::Portable) as u8, (one.reach == Reach::Everyone) as u8);
        usual.into_iter().min_by_key(order).ok_or("The new version installs itself in another way. Remove the old one first, then install it.")
    }
}

/// What ends up being run.
fn effective(one: &Installer) -> Kind {
    if one.kind == Kind::Zip { one.inside } else { one.kind }
}

/// Installers of one family know what the others have put there.
fn family(kind: Kind) -> u8 {
    match kind {
        Kind::Msi => 0,
        Kind::Msix => 1,
        Kind::Portable => 2,
        _ => 3,
    }
}

/// An installer has its own words, and those that count for all of them.
fn installer(all: &Node, own: &Node) -> Installer {
    let of = |key: &str| if own.has(key) { own } else { all };
    let text = |key: &str| of(key).text(key);
    let kind = Kind::from(&text("InstallerType"));
    let inside = if kind == Kind::Zip { Kind::from(&text("NestedInstallerType")) } else { Kind::default() };
    let switches = |key: &str| [own, all].iter().map(|node| node.get("InstallerSwitches").text(key)).find(|text| !text.is_empty());
    let running = if kind == Kind::Zip { inside } else { kind };
    let is = |key: &str, value: &str| text(key).eq_ignore_ascii_case(value);
    let number = |text: String| text.parse::<i64>().ok();
    // Windows gives answers as numbers without a sign, the catalogue sometimes with one.
    let answers = of("ExpectedReturnCodes").list("ExpectedReturnCodes").iter().filter_map(|one| Some((number(one.text("InstallerReturnCode"))?, one.text("ReturnResponse"))));
    Installer {
        processor: text("Architecture"),
        kind,
        inside,
        files: of("NestedInstallerFiles").list("NestedInstallerFiles").iter().map(|one| (one.text("RelativeFilePath"), one.text("PortableCommandAlias"))).collect(),
        address: text("InstallerUrl"),
        sum: text("InstallerSha256").to_lowercase(),
        reach: match text("Scope").to_ascii_lowercase().as_str() {
            "user" => Reach::Mine,
            "machine" => Reach::Everyone,
            _ => Reach::Unsaid,
        },
        language: text("InstallerLocale"),
        windows: text("MinimumOSVersion"),
        quiet: switches("Silent").or_else(|| switches("SilentWithProgress")).unwrap_or(running.quiet().into()),
        more: switches("Custom").unwrap_or_default(),
        renews: switches("Upgrade").unwrap_or_default(),
        needs_admin: is("ElevationRequirement", "elevationRequired"),
        hates_admin: is("ElevationRequirement", "elevationProhibited"),
        good: of("InstallerSuccessCodes").words("InstallerSuccessCodes").into_iter().filter_map(number).collect(),
        answers: answers.collect(),
        needs: of("Dependencies").get("Dependencies").list("PackageDependencies").iter().map(|one| one.text("PackageIdentifier")).filter(|id| !id.is_empty()).collect(),
        not_for: of("UnsupportedOSArchitectures").words("UnsupportedOSArchitectures"),
        families: Some(text("PackageFamilyName")).filter(|name| !name.is_empty()).into_iter().collect(),
        removes_first: is("UpgradeBehavior", "uninstallPrevious"),
        denies: is("UpgradeBehavior", "deny"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yaml;

    fn place() -> Place {
        Place { processors: vec!["x64", "x86"], windows: "10.0.22631.0".into(), language: "en-US".into(), there: None }
    }

    const TWO: &str = "PackageIdentifier: A.B\nPackageVersion: '1.10'\nPackageName: Tool\nPublisher: Acme\nShortDescription: Does things\nInstallerType: inno\nInstallerSwitches:\n  Custom: /NOICONS\nInstallers:\n- Architecture: x86\n  InstallerUrl: https://a.example/x86.exe\n  Scope: user\n- Architecture: x64\n  InstallerUrl: https://a.example/all.exe\n  Scope: machine\n- Architecture: x64\n  InstallerUrl: https://a.example/mine.exe\n  Scope: user\n  InstallerSwitches:\n    Silent: /quietly\n- Architecture: arm64\n  InstallerUrl: https://a.example/arm.exe\n- Architecture: x64\n  InstallerType: wix\n  InstallerUrl: https://a.example/a.msi\n  Scope: machine\n  MinimumOSVersion: 10.0.99999.0\n";

    #[test]
    fn the_right_installer_is_chosen() {
        let offer = Offer::from(&yaml::read(TWO).unwrap()).unwrap();
        assert_eq!((offer.version.as_str(), offer.about.as_str()), ("1.10", "Does things"));
        let mine = offer.best(&place()).unwrap();
        assert_eq!((mine.address.as_str(), mine.quiet.as_str(), mine.more.as_str()), ("https://a.example/mine.exe", "/quietly", "/NOICONS"));
        let for_all = offer.best(&Place { there: Some((Reach::Everyone, Kind::Exe)), ..place() }).unwrap();
        assert_eq!((for_all.address.as_str(), for_all.quiet.starts_with("/SP-")), ("https://a.example/all.exe", true));
        assert_eq!(offer.best(&Place { processors: vec!["arm64", "x64"], ..place() }).unwrap().processor, "arm64");
        assert!(offer.best(&Place { there: Some((Reach::Everyone, Kind::Msi)), ..place() }).unwrap_err().contains("another way"));
        assert!(offer.best(&Place { processors: vec!["x128"], ..place() }).unwrap_err().contains("processor"));
        assert_eq!(offer.best(&Place { windows: "10.0.100000".into(), there: Some((Reach::Everyone, Kind::Msi)), ..place() }).unwrap().kind, Kind::Msi);
    }

    #[test]
    fn english_words_are_preferred() {
        let text = "PackageName: W\u{61}\nPackageLocale: de-DE\nPublisher: Acme\nDescription: Tut was\nLocalization:\n- PackageLocale: fr-FR\n  Description: Fait\n- PackageLocale: en-US\n  Description: Does\nInstallers: []\n";
        let offer = Offer::from(&yaml::read(text).unwrap()).unwrap();
        assert_eq!((offer.about.as_str(), offer.maker.as_str()), ("Does", "Acme"));
        assert!(offer.best(&place()).is_err());
    }
}
