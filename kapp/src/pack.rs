//! What an app package says about itself, without installing it.

use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Storage::Packaging::Appx::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, IStream, CLSCTX_INPROC_SERVER, STGM_READ, STGM_SHARE_DENY_WRITE};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Pack {
    pub name: String,
    pub maker: String,
    pub about: String,
    pub version: [u16; 4],
    /// Its name without a version, by which an older one is found.
    pub family: String,
    /// What starts it, if it is something to start.
    pub starts: String,
    /// What it may do, in the words of Windows.
    pub rights: Vec<String>,
    /// A picture of it, taken out of the package.
    pub icon: Option<PathBuf>,
    /// Where the app itself comes from, if this is only the way to it.
    pub from: String,
}

#[cfg(target_arch = "x86_64")]
const OWN: APPX_PACKAGE_ARCHITECTURE = APPX_PACKAGE_ARCHITECTURE_X64;
#[cfg(target_arch = "aarch64")]
const OWN: APPX_PACKAGE_ARCHITECTURE = APPX_PACKAGE_ARCHITECTURE_ARM64;
#[cfg(target_arch = "x86")]
const OWN: APPX_PACKAGE_ARCHITECTURE = APPX_PACKAGE_ARCHITECTURE_X86;

pub fn ending(file: &Path) -> String {
    file.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}

pub fn read(file: &Path) -> Result<Pack> {
    match ending(file).as_str() {
        "appinstaller" => std::fs::read_to_string(file).ok().and_then(|text| pointer(&text)).ok_or(E_FAIL.into()),
        "appxbundle" | "msixbundle" => unsafe { bundle(file) },
        _ => unsafe { single(&app_factory()?.CreatePackageReader(&stream(file)?)?) },
    }
}

/// A file with the address of an app, and with where newer ones will be.
fn pointer(text: &str) -> Option<Pack> {
    let at = ["<MainBundle", "<MainPackage"].iter().find_map(|name| text.find(name))?;
    let line = &text[at..at + text[at..].find('>')?];
    let read = |name: &str| kit::markup::attribute(line, name);
    let mut version = [0; 4];
    read("Version")?.split('.').zip(&mut version).for_each(|(part, number)| *number = part.parse().unwrap_or(0));
    Some(Pack { name: spoken(&read("Name")?), maker: common_name(&read("Publisher")?), version, from: read("Uri")?, ..Pack::default() })
}

unsafe fn app_factory() -> Result<IAppxFactory> {
    CoCreateInstance(&AppxFactory, None, CLSCTX_INPROC_SERVER)
}

unsafe fn stream(file: &Path) -> Result<IStream> {
    SHCreateStreamOnFileEx(&HSTRING::from(file), (STGM_READ | STGM_SHARE_DENY_WRITE).0, 0, false, None)
}

/// A text that whoever asked has to free.
unsafe fn text(given: Result<PWSTR>) -> String {
    let Ok(given) = given.and_then(|text| if text.is_null() { Err(E_FAIL.into()) } else { Ok(text) }) else { return String::new() };
    let words = given.to_string().unwrap_or_default();
    CoTaskMemFree(Some(given.0.cast()));
    words
}

/// Of the apps in a bundle, the one for this processor.
unsafe fn bundle(file: &Path) -> Result<Pack> {
    let factory: IAppxBundleFactory = CoCreateInstance(&AppxBundleFactory, None, CLSCTX_INPROC_SERVER)?;
    let reader = factory.CreateBundleReader(&stream(file)?)?;
    let all = reader.GetManifest()?.GetPackageInfoItems()?;
    let mut found: Option<(i32, String)> = None;
    while all.GetHasCurrent()?.as_bool() {
        let one = all.GetCurrent()?;
        if one.GetPackageType()? == APPX_BUNDLE_PAYLOAD_PACKAGE_TYPE_APPLICATION {
            let fits = match one.GetPackageId()?.GetArchitecture()? {
                own if own == OWN => 3,
                APPX_PACKAGE_ARCHITECTURE_NEUTRAL => 2,
                APPX_PACKAGE_ARCHITECTURE_X86 => 1,
                _ => 0,
            };
            if found.as_ref().is_none_or(|(before, _)| *before < fits) {
                found = Some((fits, text(one.GetFileName())));
            }
        }
        let _ = all.MoveNext()?;
    }
    let (_, name) = found.ok_or(Error::from(E_FAIL))?;
    let inside = reader.GetPayloadPackage(&HSTRING::from(name))?.GetStream()?;
    single(&app_factory()?.CreatePackageReader(&inside)?)
}

unsafe fn single(reader: &IAppxPackageReader) -> Result<Pack> {
    let manifest = reader.GetManifest()?;
    let (id, about) = (manifest.GetPackageId()?, manifest.GetProperties()?);
    let version = id.GetVersion()?;
    let told = |name: &str| text(about.GetStringValue(&HSTRING::from(name)));
    let mut pack = Pack {
        name: told("DisplayName"),
        maker: told("PublisherDisplayName"),
        about: told("Description"),
        version: [48, 32, 16, 0].map(|shift| (version >> shift) as u16),
        family: text(id.GetPackageFamilyName()),
        ..Pack::default()
    };
    // Those are kept apart for every language, and only a package that is installed gets them.
    if pack.name.is_empty() || is_elsewhere(&pack.name) {
        pack.name = spoken(&text(id.GetName()));
    }
    if pack.maker.is_empty() || is_elsewhere(&pack.maker) {
        pack.maker = common_name(&text(id.GetPublisher()));
    }
    if is_elsewhere(&pack.about) || pack.about == pack.name {
        pack.about.clear();
    }
    let apps = manifest.GetApplications()?;
    if apps.GetHasCurrent()?.as_bool() {
        pack.starts = text(apps.GetCurrent()?.GetStringValue(w!("Id")));
    }
    if let Ok(more) = manifest.cast::<IAppxManifestReader3>() {
        let all = more.GetCapabilitiesByCapabilityClass(APPX_CAPABILITY_CLASS_ALL)?;
        while all.GetHasCurrent()?.as_bool() {
            pack.rights.push(text(all.GetCurrent()));
            let _ = all.MoveNext()?;
        }
    }
    // Cameras and the like are in a list of their own.
    let devices = manifest.GetDeviceCapabilities()?;
    while devices.GetHasCurrent()?.as_bool() {
        pack.rights.push(text(devices.GetCurrent()));
        let _ = devices.MoveNext()?;
    }
    pack.icon = icon(reader, &told("Logo"), &pack.family);
    Ok(pack)
}

fn is_elsewhere(name: &str) -> bool {
    name.starts_with("ms-resource:")
}

/// `Contoso.PhotoTools` is not what anybody calls it.
fn spoken(name: &str) -> String {
    let last = name.rsplit('.').next().unwrap_or(name);
    let mut words = String::new();
    for (i, letter) in last.char_indices() {
        if letter.is_uppercase() && last[..i].ends_with(char::is_lowercase) {
            words.push(' ');
        }
        words.push(letter);
    }
    words
}

/// The name in `CN=Contoso, O=Contoso Ltd, C=US`.
fn common_name(publisher: &str) -> String {
    let part = |name: &str| publisher.split(',').find_map(|part| part.trim().strip_prefix(name)).map(|name| name.trim_matches('"').to_string());
    part("CN=").or_else(|| part("O=")).unwrap_or_else(|| publisher.into())
}

/// Takes the picture out. There is one for each size, and only one of them may have the name that was told.
unsafe fn icon(reader: &IAppxPackageReader, logo: &str, family: &str) -> Option<PathBuf> {
    let logo = logo.replace('/', "\\");
    let (stem, kind) = logo.rsplit_once('.')?;
    let files = reader.GetPayloadFiles().ok()?;
    let mut best: Option<(u32, IAppxFile)> = None;
    while files.GetHasCurrent().ok()?.as_bool() {
        let file = files.GetCurrent().ok()?;
        let name = text(file.GetName());
        if let Some(size) = size_of(&name, stem, kind) {
            if best.as_ref().is_none_or(|(before, _)| *before < size) {
                best = Some((size, file));
            }
        }
        let _ = files.MoveNext().ok()?;
    }
    let from = best?.1.GetStream().ok()?;
    let mut bytes = Vec::new();
    let mut piece = vec![0u8; 1 << 16];
    loop {
        let mut got = 0;
        from.Read(piece.as_mut_ptr().cast(), piece.len() as u32, Some(&mut got)).ok().ok()?;
        if got == 0 || bytes.len() > 8 << 20 {
            break;
        }
        bytes.extend(&piece[..got as usize]);
    }
    let kept = std::env::temp_dir().join(format!("ksuite app {}.png", family.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>()));
    std::fs::write(&kept, bytes).ok()?;
    Some(kept)
}

/// `Assets\Logo.scale-200.png` is twice as large as `Assets\Logo.png`. Those for special cases do not count.
fn size_of(name: &str, stem: &str, kind: &str) -> Option<u32> {
    let rest = name.get(stem.len()..).filter(|_| name[..stem.len()].eq_ignore_ascii_case(stem))?;
    let rest = rest.strip_suffix(kind)?.trim_matches('.');
    if rest.is_empty() {
        return Some(100);
    }
    rest.strip_prefix("scale-")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_words() {
        assert_eq!(spoken("Contoso.PhotoTools"), "Photo Tools");
        assert_eq!((spoken("App"), spoken("Microsoft.VCLibs")), ("App".into(), "VCLibs".into()));
        assert_eq!(common_name("CN=Contoso, O=Contoso Ltd, C=US"), "Contoso");
        assert_eq!(common_name("O=\"Contoso\", C=US"), "Contoso");
    }

    #[test]
    fn the_largest_picture_counts() {
        let size = |name: &str| size_of(name, r"Assets\Logo", "png");
        assert_eq!((size(r"Assets\Logo.png"), size(r"assets\logo.scale-200.png")), (Some(100), Some(200)));
        assert_eq!((size(r"Assets\Logo.contrast-black.png"), size(r"Assets\Other.png"), size("Lo")), (None, None, None));
    }

    #[test]
    fn a_pointer_tells_where_the_app_is() {
        let text = "<?xml version=\"1.0\"?><AppInstaller Uri=\"https://a.example/a.appinstaller\" Version=\"1.0.0.0\">\n<MainBundle Name=\"Contoso.PhotoTools\" Publisher=\"CN=Contoso\"\n Version=\"2.10.0.4\" Uri=\"https://a.example/a.msixbundle?x=1&amp;y=2\" />\n</AppInstaller>";
        let pack = pointer(text).unwrap();
        assert_eq!((pack.name.as_str(), pack.maker.as_str(), pack.version), ("Photo Tools", "Contoso", [2, 10, 0, 4]));
        assert_eq!(pack.from, "https://a.example/a.msixbundle?x=1&y=2");
        assert!(pointer("<AppInstaller/>").is_none());
    }

    #[test]
    #[ignore = "needs a package in PACK"]
    fn a_package_can_be_read() {
        let file = PathBuf::from(std::env::var("PACK").unwrap());
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED) };
        println!("{:#?}", read(&file).unwrap());
    }
}
