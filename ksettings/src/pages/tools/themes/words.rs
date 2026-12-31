//! The words of a `.theme` file.

use crate::pages::pointers::{Set, PARTS};
use kit::slides::Slides;
use std::fmt::Write;
use std::path::{Path, PathBuf};

const DESKTOP: &str = r"control panel\desktop";
const COLOURS: &str = r"control panel\colors";
const POINTERS: &str = r"control panel\cursors";
const STYLE: &str = "visualstyles";
const SLIDES: &str = "slideshow";
const SOUNDS: &str = "sounds";
const EVENTS: &str = r"appevents\schemes\apps\";
const PICTURES: [&str; 8] = ["jpg", "jpeg", "png", "bmp", "webp", "gif", "tif", "jfif"];

/// How the PC looks, or one of those parts that a file says something about.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Theme {
    /// May be an address of words in a file of Windows.
    pub name: String,
    pub file: PathBuf,
    /// A picture, or a colour such as `#204060`.
    pub background: Option<String>,
    /// The two values in which Windows keeps how a picture fills the screen.
    pub fit: Option<(String, String)>,
    pub slides: Option<Slides>,
    pub accent: Option<u32>,
    pub has_dark_apps: Option<bool>,
    pub has_dark_windows: Option<bool>,
    pub pointers: Option<Set>,
    pub sounds: Option<Sounds>,
    pub saver: Option<String>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Sounds {
    /// May be an address of words, too.
    pub scheme: String,
    /// `program\event` and its file.
    pub events: Vec<(String, String)>,
}

/// The lines of a file, with the places in it made whole.
struct Lines<'a> {
    all: Vec<(String, String, String)>,
    folder: &'a Path,
}

impl<'a> Lines<'a> {
    fn new(text: &str, folder: &'a Path) -> Self {
        let mut part = String::new();
        let mut all = Vec::new();
        for line in text.trim_start_matches('\u{FEFF}').lines().map(str::trim).filter(|line| !line.starts_with(';')) {
            if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                part = name.trim().to_lowercase();
            } else if let Some((name, value)) = line.split_once('=') {
                all.push((part.clone(), name.trim().to_lowercase(), value.trim().to_string()));
            }
        }
        Self { all, folder }
    }

    fn has(&self, part: &str) -> bool {
        self.all.iter().any(|(own, ..)| own == part)
    }

    fn get(&self, part: &str, name: &str) -> Option<&str> {
        self.all.iter().find(|(own, key, _)| own == part && key == name).map(|(.., value)| value.as_str())
    }

    /// Without what lies on another PC: only asking for it would tell that one who is signed in here.
    fn place(&self, part: &str, name: &str) -> Option<String> {
        place(self.get(part, name)?, self.folder)
    }
}

fn place(text: &str, folder: &Path) -> Option<String> {
    let whole = whole(text, folder);
    let whole = if whole.is_empty() || whole.contains(':') || whole.starts_with(['\\', '/']) { whole } else { folder.join(whole).to_string_lossy().into_owned() };
    let is_here = !whole.starts_with(r"\\") && !whole.starts_with("//") && !whole.contains("://") && !Path::new(&whole).components().any(|part| part.as_os_str() == "..");
    is_here.then_some(whole)
}

fn whole(text: &str, folder: &Path) -> String {
    let mut text = text.to_string();
    let windows = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into());
    let resources = format!(r"{windows}\Resources");
    let folder = folder.to_string_lossy();
    let own = ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "ProgramFiles", "ProgramData"].map(|name| (name, std::env::var(name).unwrap_or_default()));
    let own = own.iter().map(|(name, value)| (*name, value.as_str()));
    for (name, value) in [("SystemRoot", windows.as_str()), ("WinDir", &windows), ("ResourceDir", &resources), ("ThemeDir", &folder)].into_iter().chain(own) {
        let sign = format!("%{name}%");
        while let Some(at) = text.to_ascii_lowercase().find(&sign.to_ascii_lowercase()) {
            // Old themes write no line between the folder and the name in it.
            let line = if text[at + sign.len()..].starts_with(['\\', '/']) { "" } else { "\\" };
            text.replace_range(at..at + sign.len(), &format!("{}{line}", value.trim_end_matches('\\')));
        }
    }
    text
}

pub fn is_picture(file: &Path) -> bool {
    file.extension().is_some_and(|ending| PICTURES.iter().any(|known| ending.eq_ignore_ascii_case(known)))
}

pub fn read(text: &str, file: &Path) -> Option<Theme> {
    let lines = Lines::new(text, file.parent()?);
    if !lines.has("theme") && !lines.has(STYLE) && !lines.has(DESKTOP) {
        return None;
    }
    let stem = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let picture = lines.place(DESKTOP, "wallpaper").filter(|picture| picture.is_empty() || is_picture(Path::new(picture)));
    let colour = lines.get(COLOURS, "background").map(|parts| parts.split(' ').filter_map(|part| part.parse::<u8>().ok()).fold(0, |all, part| all << 8 | part as u32));
    let background = match picture {
        Some(picture) if picture.is_empty() => colour.map(|colour| format!("#{colour:06X}")),
        picture => picture,
    };
    let is_dark = |name| lines.get(STYLE, name).map(|mode| mode.eq_ignore_ascii_case("dark"));
    let accent = lines.get(STYLE, "colorizationcolor").and_then(|colour| u32::from_str_radix(colour.to_lowercase().trim_start_matches("0x"), 16).ok()).map(|colour| colour & 0xFF_FFFF);
    let takes_its_own = lines.get(STYLE, "autocolorization") == Some("1");
    Some(Theme {
        name: lines.get("theme", "displayname").map_or(stem.clone(), |name| if name.starts_with('@') { whole(name, Path::new("")) } else { name.into() }),
        file: file.into(),
        fit: background.as_ref().and_then(|_| Some((lines.get(DESKTOP, "wallpaperstyle")?.into(), lines.get(DESKTOP, "tilewallpaper").unwrap_or("0").into()))),
        background,
        slides: slides(&lines),
        accent: accent.filter(|_| !takes_its_own),
        has_dark_apps: is_dark("appmode"),
        has_dark_windows: is_dark("systemmode"),
        pointers: pointers(&lines),
        sounds: sounds(&lines),
        saver: lines.place("boot", "scrnsave.exe").filter(|saver| !saver.is_empty()),
    })
}

fn slides(lines: &Lines) -> Option<Slides> {
    let first = lines.place(SLIDES, "item0path");
    lines.get(SLIDES, "item1path").or(lines.get(SLIDES, "imagesrootpath").filter(|_| first.is_none()))?;
    // The list may be shorter than the folder, but whoever makes a theme puts its pictures into one of their own.
    let folder = first.and_then(|first| Some(Path::new(&first).parent()?.to_path_buf())).or(lines.place(SLIDES, "imagesrootpath").map(PathBuf::from))?;
    let every = lines.get(SLIDES, "interval").and_then(|every| every.parse::<u32>().ok()).unwrap_or(1_800_000);
    Some(Slides { folder, every: (every / 60_000).max(1), is_shuffled: lines.get(SLIDES, "shuffle") == Some("1") })
}

fn pointers(lines: &Lines) -> Option<Set> {
    lines.has(POINTERS).then(|| Set {
        name: lines.get(POINTERS, "defaultvalue").filter(|name| !name.is_empty() && !name.starts_with('@')).unwrap_or("From a theme").into(),
        files: PARTS.iter().map(|(part, _)| lines.place(POINTERS, &part.to_lowercase()).unwrap_or_default()).collect(),
    })
}

fn sounds(lines: &Lines) -> Option<Sounds> {
    let event = |(part, name, file): &(String, String, String)| {
        let event = part.strip_prefix(EVENTS).filter(|_| name == "defaultvalue")?;
        Some((event.trim_end_matches(r"\.current").to_string(), place(file, lines.folder)?))
    };
    let events: Vec<(String, String)> = lines.all.iter().filter_map(event).collect();
    let scheme = lines.get(SOUNDS, "schemename").map(|name| whole(name, Path::new("")));
    (scheme.is_some() || !events.is_empty()).then(|| Sounds { scheme: scheme.unwrap_or_default(), events })
}

/// `shorten` turns places into what is to be in the file.
pub fn write(theme: &Theme, shorten: impl Fn(&str) -> String) -> String {
    let mut text = format!("[Theme]\r\nDisplayName={}\r\n", theme.name);
    if let Some(background) = &theme.background {
        let (style, tile) = theme.fit.clone().unwrap_or(("10".into(), "0".into()));
        let picture = if background.starts_with('#') { String::new() } else { shorten(background) };
        let _ = write!(text, "\r\n[Control Panel\\Desktop]\r\nWallpaper={picture}\r\nWallpaperStyle={style}\r\nTileWallpaper={tile}\r\nPattern=\r\n");
        if let Some(colour) = background.strip_prefix('#').and_then(|colour| u32::from_str_radix(colour, 16).ok()) {
            let _ = write!(text, "\r\n[Control Panel\\Colors]\r\nBackground={} {} {}\r\n", colour >> 16 & 0xFF, colour >> 8 & 0xFF, colour & 0xFF);
        }
    }
    if let Some(slides) = &theme.slides {
        let _ = write!(text, "\r\n[Slideshow]\r\nInterval={}\r\nShuffle={}\r\nImagesRootPath={}\r\n", slides.every * 60_000, slides.is_shuffled as u8, shorten(&slides.folder.to_string_lossy()));
    }
    // Windows takes no file without these.
    text += "\r\n[VisualStyles]\r\nPath=%ResourceDir%\\Themes\\Aero\\Aero.msstyles\r\nColorStyle=NormalColor\r\nSize=NormalSize\r\nAutoColorization=0\r\n";
    if let Some(accent) = theme.accent {
        let _ = write!(text, "ColorizationColor=0XC4{accent:06X}\r\n");
    }
    for (name, mode) in [("SystemMode", theme.has_dark_windows), ("AppMode", theme.has_dark_apps)] {
        if let Some(is_dark) = mode {
            let _ = write!(text, "{name}={}\r\n", if is_dark { "Dark" } else { "Light" });
        }
    }
    if let Some(set) = &theme.pointers {
        text += "\r\n[Control Panel\\Cursors]\r\n";
        for ((part, _), file) in PARTS.iter().zip(&set.files) {
            let _ = write!(text, "{part}={}\r\n", shorten(file));
        }
        let _ = write!(text, "DefaultValue={}\r\n", set.name);
    }
    if let Some(sounds) = &theme.sounds {
        let _ = write!(text, "\r\n[Sounds]\r\nSchemeName={}\r\n", sounds.scheme);
        for (event, file) in &sounds.events {
            let _ = write!(text, "\r\n[AppEvents\\Schemes\\Apps\\{event}]\r\nDefaultValue={}\r\n", shorten(file));
        }
    }
    if let Some(saver) = &theme.saver {
        let _ = write!(text, "\r\n[boot]\r\nSCRNSAVE.EXE={saver}\r\n");
    }
    text + "\r\n[MasterThemeSelector]\r\nMTSM=RJSPBS\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: &str = "; Copyright\r\n[Theme]\r\nDisplayName=@%SystemRoot%\\System32\\themeui.dll,-2116\r\n[Control Panel\\Cursors]\r\nArrow=%SystemRoot%\\cursors\\aero_arrow.cur\r\nCrosshair=\r\nDefaultValue=Windows Default\r\n[Control Panel\\Desktop]\r\nWallpaper=%SystemRoot%\\Web\\Wallpaper\\ThemeC\\img28.jpg\r\nTileWallpaper=0\r\nWallpaperStyle=10\r\n[VisualStyles]\r\nAutoColorization=0\r\nColorizationColor=0XC4459BAC\r\nSystemMode=Dark\r\nAppMode=Light\r\n[boot]\r\nSCRNSAVE.EXE=\r\n[Sounds]\r\nSchemeName=@%SystemRoot%\\System32\\mmres.dll,-800\r\n[Slideshow]\r\nInterval=1800000\r\nShuffle=0\r\nImagesRootPath=%SystemRoot%\\Web\\Wallpaper\r\nItem0Path=%SystemRoot%\\Web\\Wallpaper\\ThemeC\\img28.jpg\r\nItem1Path=%SystemRoot%\\Web\\Wallpaper\\ThemeC\\img29.jpg\r\n";

    #[test]
    fn a_theme_of_windows_is_read() {
        let windows = std::env::var("SystemRoot").unwrap();
        let theme = read(WINDOWS, Path::new(r"C:\a\themeC.theme")).unwrap();
        assert_eq!(theme.name, format!(r"@{windows}\System32\themeui.dll,-2116"));
        assert_eq!(theme.background, Some(format!(r"{windows}\Web\Wallpaper\ThemeC\img28.jpg")));
        assert_eq!((theme.accent, theme.has_dark_windows, theme.has_dark_apps, theme.saver), (Some(0x459BAC), Some(true), Some(false), None));
        assert_eq!(theme.slides, Some(Slides { folder: format!(r"{windows}\Web\Wallpaper\ThemeC").into(), every: 30, is_shuffled: false }));
        let set = theme.pointers.unwrap();
        assert_eq!((set.name.as_str(), set.files.len(), set.files[4].as_str()), ("Windows Default", PARTS.len(), ""));
        assert!(set.files[0].ends_with(r"cursors\aero_arrow.cur") && theme.sounds.unwrap().scheme.ends_with("mmres.dll,-800"));
    }

    #[test]
    fn what_is_written_is_read_again() {
        let theme = Theme {
            name: "Evening".into(),
            file: r"C:\looks\Evening.theme".into(),
            background: Some(r"C:\looks\DesktopBackground\sea.jpg".into()),
            fit: Some(("6".into(), "0".into())),
            slides: Some(Slides { folder: r"C:\looks\DesktopBackground".into(), every: 60, is_shuffled: true }),
            accent: Some(0x12A5B8),
            has_dark_apps: Some(true),
            has_dark_windows: Some(false),
            pointers: Some(Set { name: "Mine".into(), files: PARTS.iter().map(|(part, _)| format!(r"C:\looks\{part}.cur")).collect() }),
            sounds: Some(Sounds { scheme: "Quiet".into(), events: vec![(r".default\mailbeep".into(), r"C:\looks\ping.wav".into())] }),
            saver: Some(r"C:\Windows\System32\Bubbles.scr".into()),
        };
        let inside = |place: &str| place.strip_prefix(r"C:\looks\").unwrap_or(place).to_string();
        assert_eq!(read(&write(&theme, inside), &theme.file), Some(theme.clone()));
        let plain = Theme { background: Some("#204060".into()), slides: None, ..theme };
        assert_eq!(read(&write(&plain, str::to_string), &plain.file).unwrap().background.as_deref(), Some("#204060"));
    }

    #[test]
    fn a_theme_reaches_for_nothing_elsewhere() {
        let text = "[Theme]\nDisplayName=Bad\n[Control Panel\\Desktop]\nWallpaper=\\\\server\\share\\a.jpg\n[Control Panel\\Cursors]\nArrow=..\\..\\a.cur\nHand=http://a/b.cur\nHelp=%ThemeDir%help.cur\n[boot]\nSCRNSAVE.EXE=\\\\server\\a.scr";
        let theme = read(text, Path::new(r"C:\looks\bad.theme")).unwrap();
        let set = theme.pointers.unwrap();
        assert_eq!((theme.background, theme.saver, set.files[0].as_str(), set.files[14].as_str(), set.files[1].as_str()), (None, None, "", "", r"C:\looks\help.cur"));
        assert!(read("[Something]\nelse=1", Path::new(r"C:\a.theme")).is_none());
    }
}
