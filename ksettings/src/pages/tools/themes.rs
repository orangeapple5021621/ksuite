//! Whole looks: background, colours, pointers, sounds and screen saver in one file, instead of Windows' "Themes".

mod pack;
pub mod words;

use super::{complain, sounds, List};
use crate::pages::{accent, look, pointers, saver, wallpaper};
use crate::picker;
use crate::rows::{Group, Row};
use kit::registry::{number, set_number, set_text, text, USER};
use kit::settings;
use kit::slides::{self, Slides};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::core::*;
use windows::Win32::UI::Shell::{FOLDERID_Documents, SHLoadIndirectString};
use words::{is_picture, Theme};

const GLYPH: &str = "\u{E793}";
/// Where Windows keeps those that somebody has saved or taken in, and what belongs to them.
const PICTURES: &str = "DesktopBackground";
/// Windows writes down the present look under this name again and again.
const PRESENT: &str = "custom.theme";
/// Its pictures come from Microsoft every day, and only Explorer fetches them.
const FETCHED: &str = "spotlight.theme";
/// More than this is no file to give to somebody.
const MOST: u64 = 500 << 20;

/// The parts of a theme, in the order in which a page lists them.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Background,
    Accent,
    Mode,
    Pointers,
    Sounds,
    Saver,
}

const PARTS: [Part; 6] = [Part::Background, Part::Accent, Part::Mode, Part::Pointers, Part::Sounds, Part::Saver];

/// One that was opened as a file.
#[derive(Clone)]
struct Opened {
    theme: Theme,
    left: Vec<Part>,
}

static OPENED: Mutex<Option<Opened>> = Mutex::new(None);
static LIST: List = List::new();

pub fn read() -> Vec<Group> {
    let mut groups: Vec<Group> = OPENED.lock().unwrap().iter().map(|opened| Group::new(name(&opened.theme), shown(opened))).collect();
    groups.push(Group::new("Something new", vec![
        Row::field("\u{E74E}", "Keep what you have now", "", "A name for it", |name| {
            let name = clean(name);
            if !name.is_empty() && keep(&name).is_err() {
                complain("The theme could not be written");
            }
        }).note("Background, colours, pointers, sounds and screen saver"),
        Row::button("\u{E8E5}", "Open a theme", "Choose\u{2026}", || if let Some(file) = picker::ask(picker::THEMES) {
            look_at(&file);
        }).note("A file that somebody gave to you"),
    ]));
    let own = all_in(&folder(), true);
    if !own.is_empty() {
        groups.push(Group::new("Yours", own.iter().flat_map(entry).collect()));
    }
    let windows = Path::new(&std::env::var_os("SystemRoot").unwrap_or_default()).join(r"Resources\Themes");
    let row = |theme: Theme| {
        let (title, note, picture) = (name(&theme), describe(&theme), picture(&theme));
        // Their pointers and sounds are the plain ones, and nobody wants to lose their own to those.
        let left = vec![Part::Pointers, Part::Sounds, Part::Saver];
        with_picture(Row::button(GLYPH, title, "Use", move || wear(&theme, &left)).note(note), picture)
    };
    groups.push(Group::new("From Windows", all_in(&windows, false).into_iter().map(row).collect()));
    groups
}

fn with_picture(row: Row, picture: Option<String>) -> Row {
    match picture {
        Some(picture) => row.icon(picture),
        None => row,
    }
}

fn entry(theme: &Theme) -> Vec<Row> {
    let mut rows = LIST.entry(&theme.file.to_string_lossy(), GLYPH, name(theme), describe(theme), || {
        let (used, given, gone) = (theme.clone(), theme.clone(), theme.file.clone());
        vec![
            Row::button("", "Make everything look like this", "Use", move || wear(&used, &[])),
            Row::button("", "Give it to somebody", "Make a file", move || match give(&given, &kit::folder::known(&FOLDERID_Documents).unwrap_or_default()) {
                Ok(file) => _ = kit::show_in_folder(&file),
                Err(_) => complain("That is too much for one file"),
            }).note("With its pictures, into your documents"),
            Row::careful("", "Remove it", "Remove", move || {
                // A theme with a folder of its own takes that along.
                let own = gone.parent().filter(|parent| *parent != folder());
                kit::folder::to_bin(None, own.unwrap_or(&gone));
            }),
        ]
    });
    let first = with_picture(rows.remove(0), picture(theme));
    rows.insert(0, first);
    rows
}

fn shown(opened: &Opened) -> Vec<Row> {
    let theme = &opened.theme;
    let row = |part: Part| {
        let (glyph, title, note) = match part {
            Part::Background => ("\u{E91B}", "Background", theme.slides.as_ref().map_or(theme.background.clone().map(|background| if background.starts_with('#') { "One colour".into() } else { "A picture".to_string() }), |slides| Some(pictures(slides)))?),
            Part::Accent => ("\u{E790}", "Highlight colour", format!("#{:06X}", theme.accent?)),
            Part::Mode => ("\u{E708}", "Light or dark", mode(theme)?.into()),
            Part::Pointers => ("\u{E8B0}", "Mouse pointers", theme.pointers.as_ref()?.name.clone()),
            Part::Sounds => ("\u{E767}", "Sounds", said(&theme.sounds.as_ref()?.scheme)),
            Part::Saver => ("\u{E7F4}", "Screen saver", saver::known(theme.saver.as_ref()?)?.file_stem()?.to_string_lossy().into_owned()),
        };
        Some(Row::switch(glyph, title, !opened.left.contains(&part), move |on| {
            if let Some(opened) = &mut *OPENED.lock().unwrap() {
                opened.left.retain(|left| *left != part);
                opened.left.extend((!on).then_some(part));
            }
        }).note(note))
    };
    let mut rows: Vec<Row> = PARTS.into_iter().filter_map(row).collect();
    rows.push(Row::button("", "Make everything look like this", "Use", || {
        let Some(Opened { theme, left }) = OPENED.lock().unwrap().take() else { return };
        // A pack was only opened up to be looked at.
        match stay(&theme) {
            Ok(theme) => wear(&theme, &left),
            Err(_) => complain("Its pictures could not be copied"),
        }
    }));
    rows.push(Row::button("", "Leave everything as it is", "Close", || *OPENED.lock().unwrap() = None));
    rows
}

pub fn look_at(file: &str) {
    match opened(Path::new(file)) {
        Some(theme) => {
            let left = PARTS.into_iter().filter(|part| is_plain(&theme, *part)).collect();
            *OPENED.lock().unwrap() = Some(Opened { theme, left });
        }
        None => complain("That is no theme"),
    }
}

fn opened(file: &Path) -> Option<Theme> {
    if file.extension()?.eq_ignore_ascii_case("theme") {
        return one(file);
    }
    let to = unpacked();
    let _ = std::fs::remove_dir_all(&to);
    std::fs::create_dir_all(&to).ok()?;
    pack::unpack(file, &to).ok()?;
    let mut theme = all_in(&to, false).into_iter().next()?;
    if theme.name.is_empty() {
        theme.name = file.file_stem()?.to_string_lossy().into_owned();
    }
    Some(theme)
}

fn unpacked() -> PathBuf {
    settings::folder().join("theme")
}

/// Whether this part is what Windows has anyway.
fn is_plain(theme: &Theme, part: Part) -> bool {
    match part {
        Part::Pointers => theme.pointers.as_ref().is_some_and(|set| {
            let last = |file: &String| file.rsplit('\\').next().unwrap_or_default().to_lowercase();
            set.files.iter().all(|file| file.is_empty() || last(file).starts_with("aero_"))
        }),
        Part::Sounds => theme.sounds.as_ref().is_some_and(|sounds| sounds.events.is_empty() && sounds.scheme.ends_with("mmres.dll,-800")),
        _ => false,
    }
}

fn one(file: &Path) -> Option<Theme> {
    let bytes = std::fs::read(file).ok()?;
    let text = match bytes.as_slice() {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&rest.chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect::<Vec<_>>()),
        bytes => String::from_utf8_lossy(bytes).into_owned(),
    };
    words::read(&text, file)
}

/// The themes in a folder, and with `also_inside` those in the folders of it.
fn all_in(folder: &Path, also_inside: bool) -> Vec<Theme> {
    let (mut all, mut folders) = (Vec::new(), Vec::new());
    for path in std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()) {
        if path.is_dir() {
            folders.push(path);
        } else if path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("theme")) && ![PRESENT, FETCHED].iter().any(|other| path.file_name().is_some_and(|name| name.eq_ignore_ascii_case(other))) {
            all.extend(one(&path));
        }
    }
    if also_inside {
        all.extend(folders.iter().flat_map(|folder| all_in(folder, false)));
    }
    all.sort_by_key(|theme| name(theme).to_lowercase());
    all
}

fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Themes")
}

fn name(theme: &Theme) -> String {
    said(&theme.name)
}

/// The words behind an address such as `@themeui.dll,-2116`.
fn said(name: &str) -> String {
    let mut words = [0u16; 256];
    let is_found = name.starts_with('@') && unsafe { SHLoadIndirectString(&HSTRING::from(name), &mut words, None) }.is_ok();
    if is_found { String::from_utf16_lossy(&words).trim_end_matches('\0').to_string() } else { name.into() }
}

fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| c.is_alphanumeric() || " -_.()&'".contains(*c)).take(60).collect();
    name.trim().trim_end_matches('.').into()
}

fn pictures(slides: &Slides) -> String {
    match files(&slides.folder).len() {
        1 => "1 picture".into(),
        count => format!("{count} pictures that change"),
    }
}

fn mode(theme: &Theme) -> Option<&'static str> {
    Some(match (theme.has_dark_windows?, theme.has_dark_apps?) {
        (true, true) => "Dark",
        (false, false) => "Light",
        (true, false) => "Dark, with light apps",
        (false, true) => "Light, with dark apps",
    })
}

fn describe(theme: &Theme) -> String {
    let is_plain = theme.background.as_ref().is_some_and(|background| background.starts_with('#'));
    let background = theme.slides.as_ref().map(pictures).or(is_plain.then(|| "One colour".into()));
    background.into_iter().chain(mode(theme).map(String::from)).collect::<Vec<_>>().join("  \u{B7}  ")
}

fn picture(theme: &Theme) -> Option<String> {
    theme.background.clone().filter(|picture| Path::new(picture).is_file())
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| is_picture(path)).collect();
    all.sort();
    all
}

fn wear(theme: &Theme, left: &[Part]) {
    for part in PARTS.into_iter().filter(|part| !left.contains(part)) {
        put_on(theme, part);
    }
}

fn put_on(theme: &Theme, part: Part) -> Option<()> {
    match part {
        Part::Background => {
            let background = theme.background.as_ref().filter(|background| background.starts_with('#') || Path::new(background).is_file()).cloned();
            let background = background.or_else(|| Some(files(&theme.slides.as_ref()?.folder).first()?.to_string_lossy().into_owned()))?;
            if let Some((style, tile)) = &theme.fit {
                set_text(wallpaper::DESKTOP, "WallpaperStyle", style);
                set_text(wallpaper::DESKTOP, "TileWallpaper", tile);
            }
            wallpaper::set_background(&background);
            slides::keep(theme.slides.as_ref()?);
            slides::has_changed();
        }
        Part::Accent => {
            settings::change("accent", &format!("{:06X}", theme.accent?));
            accent::set(theme.accent?);
        }
        Part::Mode => {
            for (name, is_dark) in [("AppsUseLightTheme", theme.has_dark_apps), ("SystemUsesLightTheme", theme.has_dark_windows)] {
                set_number(look::THEME, name, !is_dark? as u32);
            }
            settings::change("mode", if theme.has_dark_apps? { "dark" } else { "light" });
            crate::announce(w!("ImmersiveColorSet"));
        }
        Part::Pointers => pointers::wear(theme.pointers.as_ref()?),
        Part::Sounds => sounds::take(theme.sounds.as_ref()?),
        Part::Saver => saver::choose(Some(&saver::known(theme.saver.as_ref()?)?)),
    }
    Some(())
}

/// How this PC looks. A moving wallpaper is not part of it, as nobody else could show that.
fn now(name: &str) -> Theme {
    let value = |name: &str| text(USER, wallpaper::DESKTOP, name).unwrap_or_default();
    let is_dark = |name: &str| Some(number(USER, look::THEME, name) == Some(0));
    let picture = Some(value("WallPaper")).filter(|file| !file.is_empty() && wallpaper::chosen().is_none());
    let background = picture.or_else(|| Some(format!("#{:06X}", wallpaper::plain()?)));
    Theme {
        name: name.into(),
        file: PathBuf::new(),
        fit: background.is_some().then(|| (value("WallpaperStyle"), value("TileWallpaper"))),
        background,
        slides: slides::wish(),
        accent: Some(look::own_accent()),
        has_dark_apps: is_dark("AppsUseLightTheme"),
        has_dark_windows: is_dark("SystemUsesLightTheme"),
        pointers: Some(pointers::now()),
        sounds: Some(sounds::now()),
        saver: saver::chosen().map(|saver| saver.to_string_lossy().into_owned()),
    }
}

/// Keeps how this PC looks under a name.
fn keep(name: &str) -> std::io::Result<()> {
    let mut theme = now(name);
    let home = folder().join(name);
    std::fs::create_dir_all(&home)?;
    // The picture may be moved or deleted later. A folder of many is left where it is.
    if let Some(picture) = picture(&theme).filter(|_| theme.slides.is_none()).map(PathBuf::from) {
        let copy = home.join(PICTURES).join(picture.file_name().unwrap_or_default());
        if copy != picture {
            std::fs::create_dir_all(home.join(PICTURES))?;
            std::fs::copy(&picture, &copy)?;
        }
        theme.background = Some(copy.to_string_lossy().into_owned());
    }
    write_down(&home.join(format!("{name}.theme")), &words::write(&theme, str::to_string))
}

/// Windows reads other letters only as UTF-16.
fn write_down(file: &Path, text: &str) -> std::io::Result<()> {
    std::fs::write(file, encoded(text))
}

fn encoded(text: &str) -> Vec<u8> {
    if text.is_ascii() { text.into() } else { std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect() }
}

/// Takes a theme that came in a pack in among the others. Any other stays where it is.
fn stay(theme: &Theme) -> std::io::Result<Theme> {
    let from = unpacked();
    let Ok(inside) = theme.file.strip_prefix(&from) else { return Ok(theme.clone()) };
    let name = Some(clean(&name(theme))).filter(|name| !name.is_empty()).unwrap_or("Theme".into());
    let to = (1..).map(|i| folder().join(if i == 1 { name.clone() } else { format!("{name} {i}") })).find(|to| !to.exists()).unwrap_or_default();
    std::fs::create_dir_all(folder())?;
    std::fs::rename(&from, &to)?;
    one(&to.join(inside)).ok_or(std::io::ErrorKind::InvalidData.into())
}

/// Makes one file of a theme and all it needs.
fn give(theme: &Theme, to: &Path) -> std::io::Result<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or_default();
    let mut files_of: Vec<(PathBuf, String)> = Vec::new();
    let mut take = |file: &str, folder: &str| {
        let path = Path::new(file);
        // What Windows has everywhere need not be sent along.
        if !path.is_file() || file.to_lowercase().starts_with(&windows.to_lowercase()) || files_of.iter().any(|(known, _)| known == path) {
            return;
        }
        // In a cabinet, Windows only reads plain letters. The numbers also keep files of the same name apart.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = without_number(&name);
        let name = if name.is_ascii() { name.to_string() } else { format!("file.{}", path.extension().unwrap_or_default().to_string_lossy()) };
        files_of.push((path.into(), format!(r"{folder}\{:03} {name}", files_of.len() + 1)));
    };
    theme.background.iter().for_each(|picture| take(picture, PICTURES));
    theme.slides.iter().flat_map(|slides| files(&slides.folder)).for_each(|picture| take(&picture.to_string_lossy(), PICTURES));
    theme.pointers.iter().flat_map(|set| &set.files).for_each(|file| take(file, "Cursors"));
    theme.sounds.iter().flat_map(|sounds| &sounds.events).for_each(|(_, file)| take(file, "Sounds"));
    let size: u64 = files_of.iter().filter_map(|(file, _)| Some(file.metadata().ok()?.len())).sum();
    if size > MOST {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let shorten = |place: &str| {
        if let Some((_, inside)) = files_of.iter().find(|(file, _)| file.as_os_str() == place) {
            // Windows only knows by itself where the pictures are.
            return if inside.starts_with(PICTURES) { inside.clone() } else { format!(r"%ThemeDir%\{inside}") };
        }
        let is_folder = theme.slides.as_ref().is_some_and(|slides| slides.folder.as_os_str() == place && files_of.iter().any(|(file, _)| file.parent() == Some(&slides.folder)));
        match place.get(..windows.len()) {
            _ if is_folder => PICTURES.into(),
            Some(start) if start.eq_ignore_ascii_case(&windows) => format!("%SystemRoot%{}", &place[windows.len()..]),
            _ => place.into(),
        }
    };
    let name = Some(clean(&name(theme))).filter(|name| !name.is_empty()).unwrap_or("Theme".into());
    let mut all = vec![("look.theme".to_string(), encoded(&words::write(theme, shorten)))];
    for (file, inside) in &files_of {
        all.push((inside.clone(), std::fs::read(file)?));
    }
    let file = kit::folder::free(to, &name, "deskthemepack");
    pack::pack(&file, &all)?;
    Ok(file)
}

/// A name without the number that it got when it was sent the last time.
fn without_number(name: &str) -> &str {
    match name.split_once(' ') {
        Some((number, rest)) if number.len() == 3 && number.bytes().all(|byte| byte.is_ascii_digit()) => rest,
        _ => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::pointers::Set;

    #[test]
    fn windows_brings_themes() {
        let all = all_in(&Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"Resources\Themes"), false);
        assert!(all.len() > 2 && all.iter().all(|theme| !name(theme).is_empty() && !name(theme).starts_with('@')), "{:?}", all.iter().map(name).collect::<Vec<_>>());
        assert!(all.iter().any(|theme| theme.has_dark_apps == Some(true)) && all.iter().all(|theme| is_plain(theme, Part::Pointers)));
        assert_eq!(clean(r"..\a:b? c."), "..ab c");
        assert_eq!(["001 sea.jpg", "2024 trip.jpg", "sea.jpg"].map(without_number), ["sea.jpg", "2024 trip.jpg", "sea.jpg"]);
    }

    #[test]
    fn a_theme_travels_in_one_file() {
        let folder = std::env::temp_dir().join(format!("ksuite themes {}", std::process::id()));
        let pictures = folder.join("from");
        std::fs::create_dir_all(&pictures).unwrap();
        ["\u{e9}.jpg", "b.jpg", "note.txt"].iter().for_each(|name| std::fs::write(pictures.join(name), name).unwrap());
        std::fs::write(folder.join("arrow.cur"), "arrow").unwrap();
        let mut set = Set { name: "Mine".into(), files: vec![String::new(); pointers::PARTS.len()] };
        set.files[0] = folder.join("arrow.cur").to_string_lossy().into_owned();
        set.files[1] = format!(r"{}\cursors\aero_helpsel.cur", std::env::var("SystemRoot").unwrap());
        let theme = Theme {
            name: "S\u{e9}a".into(),
            background: Some(pictures.join("b.jpg").to_string_lossy().into_owned()),
            slides: Some(Slides { folder: pictures.clone(), every: 10, is_shuffled: true }),
            pointers: Some(set.clone()),
            ..Default::default()
        };
        let file = give(&theme, &folder).unwrap();
        assert!(file.ends_with("S\u{e9}a.deskthemepack"));
        let to = folder.join("out");
        pack::unpack(&file, &to).unwrap();
        let came = all_in(&to, false).remove(0);
        let place = |inside: &str| to.join(inside).to_string_lossy().into_owned();
        assert_eq!((name(&came), came.background, came.slides.map(|slides| slides.folder)), ("S\u{e9}a".into(), Some(place(r"DesktopBackground\001 b.jpg")), Some(to.join("DesktopBackground"))));
        let came = came.pointers.unwrap();
        assert_eq!((&came.files[0], &came.files[1]), (&place(r"Cursors\003 arrow.cur"), &set.files[1]));
        assert_eq!(files(&to.join("DesktopBackground")).len(), 2);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
