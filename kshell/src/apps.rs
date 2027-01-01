//! The app list: reading the index, searching it and opening what was chosen.

use kit::art::Art;
use kit::pages::{GUARD, OURS};
use kit::panel::To;
use kit::Sprite;
use std::collections::HashMap;
use std::fs::{self, File};
use std::os::windows::fs::FileExt;
use std::path::PathBuf;
use windows::core::HSTRING;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL};

pub const MAGIC: &[u8; 4] = b"KSI1";
/// Stored icon size; big enough for a fully magnified icon.
pub const ICON: usize = 96;

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub path: String,
    pub runs: u32,
}

/// Name, action, its Segoe Fluent glyph and Windows' own picture of it.
pub const POWER: [(&str, &str, &str, Art); 5] = [
    ("Shut down", "power:off", "\u{E7E8}", ("shell32.dll", 28)),
    ("Restart", "power:restart", "\u{E777}", ("shell32.dll", 16739)),
    ("Sleep", "power:sleep", "\u{E708}", ("imageres.dll", 101)),
    ("Lock", "power:lock", "\u{E72E}", ("imageres.dll", 59)),
    ("Sign out", "power:signout", "\u{F3B1}", ("shell32.dll", 45)),
];

/// The sign and the picture of a page that only the suite has. Most are also in the Control Panel.
fn looks(own: &str) -> (&'static str, Art) {
    let leads_there = |item: &&kit::panel::Item| matches!(item.to, To::Page(page, _) if page == own);
    let others = || if OURS[..GUARD].iter().any(|(page, ..)| *page == own) { ("\u{EA18}", ("imageres.dll", 78)) } else { ("\u{E713}", ("shell32.dll", 16826)) };
    items().find(leads_there).map_or_else(others, |item| (item.glyph, item.art))
}

pub fn file(name: &str) -> PathBuf {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("ksuite");
    let _ = fs::create_dir_all(&folder);
    folder.join(name)
}

/// Pinned apps as (path, name). The name finds the app again when an update moves it.
pub fn pins() -> Vec<(String, String)> {
    let text = fs::read_to_string(file("pins.txt")).unwrap_or_default();
    let split = |line: &str| line.split_once('\t').map_or((line.into(), String::new()), |(p, n)| (p.into(), n.into()));
    text.lines().filter(|l| !l.trim().is_empty()).map(split).collect()
}

pub fn save_pins<'a>(pins: impl Iterator<Item = &'a App>) {
    let lines: Vec<String> = pins.map(|app| format!("{}\t{}", app.path, app.name)).collect();
    let _ = fs::write(file("pins.txt"), lines.join("\n"));
}

/// Launches made through this menu, stored as `count path` lines.
pub fn own_runs() -> HashMap<String, u32> {
    let text = fs::read_to_string(file("runs.txt")).unwrap_or_default();
    text.lines().filter_map(|l| l.split_once(' ')).filter_map(|(n, path)| Some((path.to_string(), n.parse().ok()?))).collect()
}

fn count_run(path: &str) {
    let mut runs = own_runs();
    *runs.entry(path.to_string()).or_default() += 1;
    let lines: Vec<String> = runs.iter().map(|(path, n)| format!("{n} {path}")).collect();
    let _ = fs::write(file("runs.txt"), lines.join("\n"));
}

/// What Windows' own pictures show, and a few things people call it by.
struct Extra {
    words: &'static str,
    glyph: &'static str,
    art: Art,
    /// Where it belongs, for the list of what was found.
    place: &'static str,
}

/// The app list as read from disk. Icons stay in the file until they are shown.
#[derive(Default)]
pub struct Library {
    /// The installed ones, and then one for each of `extras`.
    pub apps: Vec<App>,
    extras: Vec<Extra>,
    icons: Option<(File, u64)>,
}

/// The items of the Control Panel that no page of Settings has the name of.
fn items() -> impl Iterator<Item = &'static kit::panel::Item> {
    let is_a_page = |name: &str| kit::pages::PAGES.iter().any(|page| page.name.eq_ignore_ascii_case(name));
    kit::panel::items().filter(move |item| matches!(item.to, To::Page(..)) && !is_a_page(item.name))
}

impl Library {
    pub fn load() -> Self {
        let mut library = Self::read().unwrap_or_default();
        let mut add = |name: &str, path: String, words, glyph, art, place| {
            library.apps.push(App { name: name.into(), path, runs: 0 });
            library.extras.push(Extra { words, glyph, art, place });
        };
        for page in kit::pages::PAGES {
            add(page.name, format!("ms-settings:{}", page.windows), "", page.glyph, page.art, "Settings");
        }
        items().for_each(|item| add(item.name, format!("{ITEM}{}", item.name), item.words, item.glyph, item.art, "Control Panel"));
        for (at, (own, name, words)) in OURS.iter().enumerate() {
            let place = match at {
                0 => "Settings",
                at if at < GUARD => "Guard",
                _ => "Tools",
            };
            let (glyph, art) = looks(own);
            add(name, format!("{PAGE}{own}"), words, glyph, art, place);
        }
        POWER.iter().for_each(|(name, path, glyph, art)| add(name, path.to_string(), "", glyph, *art, ""));
        for (title, words, page) in kit::pages::ROWS {
            let windows = kit::pages::PAGES.iter().find(|known| known.own == *page);
            let ours = || OURS.iter().find(|(own, ..)| own == page).map_or("Settings", |(_, name, _)| name);
            let ((glyph, art), place) = windows.map_or_else(|| (looks(page), ours()), |page| ((page.glyph, page.art), page.name));
            if !place.eq_ignore_ascii_case(title) {
                add(title, format!("{ROW}{title}"), words, glyph, art, place);
            }
        }
        library
    }

    fn read() -> Option<Self> {
        let file = File::open(file("apps.idx")).ok()?;
        let mut start = [0u8; 12];
        file.seek_read(&mut start, 0).ok()?;
        if &start[..4] != MAGIC {
            return None;
        }
        let number = |at: usize| u32::from_le_bytes(start[at..at + 4].try_into().unwrap());
        let (count, length) = (number(4), number(8));
        let mut header = vec![0u8; length as usize];
        file.seek_read(&mut header, 12).ok()?;
        let mut rest = header.as_slice();
        let mut apps = Vec::with_capacity(count as usize + 50);
        for _ in 0..count {
            let name = take_text(&mut rest)?;
            let path = take_text(&mut rest)?;
            let runs = u32::from_le_bytes(take(&mut rest, 4)?.try_into().ok()?);
            apps.push(App { name, path, runs });
        }
        Some(Self { apps, extras: Vec::new(), icons: Some((file, 12 + length as u64)) })
    }

    pub fn pinned(&self) -> Vec<usize> {
        let find = |(path, name): &(String, String)| {
            let same_path = self.apps.iter().position(|a| a.path.eq_ignore_ascii_case(path));
            same_path.or_else(|| self.apps.iter().position(|a| a.name == *name))
        };
        pins().iter().filter_map(find).collect()
    }

    fn installed(&self) -> usize {
        self.apps.len() - self.extras.len()
    }

    fn extra(&self, app: usize) -> Option<&Extra> {
        self.extras.get(app.checked_sub(self.installed())?)
    }

    /// Stands for what has Windows' own picture, if that one is not there.
    pub fn sign(&self, app: usize) -> Option<&'static str> {
        self.extra(app).map(|extra| extra.glyph)
    }

    /// Settings, the items of the Control Panel and what turns the PC off have Windows' own pictures.
    pub fn art(&self, app: usize) -> Option<Sprite> {
        kit::art::load(&kit::art::name(self.extra(app)?.art, ICON as f32 / kit::scale::largest()))
    }

    /// Where something belongs that is not a program.
    pub fn place(&self, app: usize) -> &'static str {
        self.extra(app).map_or("", |extra| extra.place)
    }

    pub fn icon(&self, app: usize) -> Option<Sprite> {
        let (file, start) = self.icons.as_ref().filter(|_| app < self.installed())?;
        let mut bytes = vec![0u8; ICON * ICON * 4];
        let offset = start + (app * bytes.len()) as u64;
        file.seek_read(&mut bytes, offset).ok()?;
        let px = bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
        Some(Sprite::new(ICON, px).with_shadow())
    }

    /// The best first, each with how well it fits.
    pub fn search(&self, query: &str, limit: usize) -> Vec<(i32, usize)> {
        let query = query.trim().to_lowercase();
        let fits = |(i, app): (usize, &App)| Some((score(&query, app).or_else(|| by_other_words(&query, self.extra(i)?))?, i));
        let mut hits: Vec<(i32, usize)> = self.apps.iter().enumerate().filter_map(fits).collect();
        hits.sort_by_key(|(score, i)| (-score, *i));
        // Some pages have a setting of the same name.
        let mut seen = std::collections::HashSet::new();
        hits.retain(|(_, i)| seen.insert((self.apps[*i].name.to_lowercase(), self.place(*i).is_empty())));
        hits.truncate(limit);
        hits
    }
}

fn take<'a>(from: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (head, tail) = from.split_at_checked(count)?;
    *from = tail;
    Some(head)
}

fn take_text(from: &mut &[u8]) -> Option<String> {
    let length = u16::from_le_bytes(take(from, 2)?.try_into().ok()?);
    String::from_utf8(take(from, length as usize)?.to_vec()).ok()
}

fn score(query: &str, app: &App) -> Option<i32> {
    if query.is_empty() {
        return None;
    }
    let name = app.name.to_lowercase();
    let words = || name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    let initials: String = words().filter_map(|w| w.chars().next()).collect();
    let quality = if name == query {
        1000
    } else if name.starts_with(query) {
        800
    } else if words().any(|w| w.starts_with(query)) || name.contains(&format!(" {query}")) {
        600
    } else if query.len() > 1 && initials.starts_with(query) {
        500
    } else if query.len() > 2 && (name.contains(query) || program(&app.path).starts_with(query)) {
        300
    } else {
        return None;
    };
    // Turning the PC off by accident is worse than typing two more letters.
    if app.path.starts_with("power:") {
        return (query.len() >= 4 || name == query).then_some(quality - 150);
    }
    let habit = (app.runs.min(200) as f32).sqrt() as i32 * 12;
    let page = match () {
        _ if app.path.starts_with(ROW) => 160,
        _ if ["ms-settings:", ITEM, PAGE].iter().any(|kind| app.path.starts_with(kind)) => 120,
        _ => 0,
    };
    Some(quality + habit - page - name.len() as i32)
}

/// Every word begins one of those that people also use for it.
fn by_other_words(query: &str, extra: &Extra) -> Option<i32> {
    let begins = |part: &str| extra.words.split(' ').any(|word| word.starts_with(part));
    (query.chars().count() > 2 && query.split_whitespace().all(begins)).then_some(200)
}

/// The name of a program's file, which some people know better than the name it goes by.
fn program(path: &str) -> String {
    let file = path.rsplit_once('\\').map_or("", |(_, file)| file);
    file.to_lowercase().strip_suffix(".exe").unwrap_or_default().into()
}

/// What the shell needs to show or open an entry.
pub fn shell_path(path: &str) -> String {
    let direct = ["ms-", ITEM, ROW, PAGE, "shell:"].iter().any(|kind| path.starts_with(kind)) || path.get(1..3) == Some(":\\") || path.starts_with("\\\\");
    if direct { path.into() } else { format!("shell:AppsFolder\\{path}") }
}

/// How the ids of Windows' own Settings app start.
const WINDOWS_SETTINGS: &str = "windows.immersivecontrolpanel";
const WINDOWS_SECURITY: &str = "Microsoft.SecHealthUI_";
const SETTINGS: &str = "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";
const CONTROL: &str = "kcontrol.exe";
const CONTROL_PANEL: &str = "Microsoft.Windows.ControlPanel";
const WINDOWS_TOOLS: &str = "Microsoft.Windows.AdministrativeTools";
/// Stands before the name of an item of the Control Panel.
const ITEM: &str = "item:";
/// Stands before the name of a single setting.
const ROW: &str = "row:";
/// Stands before a page that only the suite has.
const PAGE: &str = "page:";
const EXPLORER: &str = "Microsoft.Windows.Explorer";
pub const TASK_MANAGER: &str = "{F38BF404-1D43-42F2-9305-67DE0B28FC23}\\Taskmgr.exe";

const TERMINAL: &str = "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
const CALCULATOR: &str = "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App";
pub const STICKY: &str = "kstick.exe";
const STICKY_NOTES: &str = "Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App";

pub const CAMERA: &str = "kcam.exe";
const WINDOWS_CAMERA: &str = "Microsoft.WindowsCamera_8wekyb3d8bbwe!App";

pub const SCAN: &str = "kpage.exe";
const FAX_AND_SCAN: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WFS.exe";

pub const WRITE: &str = "kwrite.exe";
const WORDPAD: &str = "{6D809377-6AF0-444B-8957-A3773F02200E}\\Windows NT\\Accessories\\wordpad.exe";

pub const READER: &str = "kread.exe";

/// Microsoft's own needs their servers and an account, but reaches PCs that ours cannot. So it stays where it is.
pub const HELP: &str = "khelp.exe";

pub const REMOTE: &str = "kremote.exe";
const REMOTE_DESKTOP: &str = "Microsoft.Windows.RemoteDesktop";

pub const RECORDER: &str = "krec.exe";
const SOUND_RECORDER: &str = "Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe!App";

const ALARMS: &str = "Microsoft.WindowsAlarms_8wekyb3d8bbwe!App";
pub const NOTEPAD: &str = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";

pub const PHOTOS: &str = "Microsoft.Windows.Photos_8wekyb3d8bbwe!App";
pub const PHOTO_VIEWER: &str = "kview.exe";

pub const MEDIA_PLAYER: &str = "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic";
pub const PLAYER: &str = "kplay.exe";

pub const SNIPPING: &str = "ksnip.exe";
const SNIPPING_TOOL: &str = "Microsoft.ScreenSketch_8wekyb3d8bbwe!App";

/// What Start shows before anybody has pinned something.
const BASICS: [&str; 4] = ["Files", "Settings", "Kcord", "Kify"];

/// The suite's own programs: name, file, and the id of the program they replace.
/// Those keep that id, so whatever was pinned before opens the new one.
const SUITE: [(&str, &str, &str); 28] = [
    ("Files", "kfiles.exe", EXPLORER),
    ("Tangerine", "Tangerine\\Tangerine.exe", ""),
    ("Kcord", "kcord.exe", ""),
    ("Kify", "kmusic.exe", SPOTIFY),
    ("Notepad", "knote.exe", NOTEPAD),
    ("Write", WRITE, WORDPAD),
    ("Reader", READER, ""),
    ("Photos", PHOTO_VIEWER, PHOTOS),
    ("Player", PLAYER, MEDIA_PLAYER),
    ("Paint", "kpaint.exe", ""),
    ("Calculator", "kcalc.exe", CALCULATOR),
    ("Clock", crate::alarms::CLOCK, ALARMS),
    ("Sticky Notes", STICKY, STICKY_NOTES),
    ("Recorder", RECORDER, SOUND_RECORDER),
    ("Camera", CAMERA, WINDOWS_CAMERA),
    ("Scan", SCAN, FAX_AND_SCAN),
    ("Snipping Tool", SNIPPING, SNIPPING_TOOL),
    ("Get", "kget.exe", ""),
    ("Remote Desktop", REMOTE, REMOTE_DESKTOP),
    ("Quick Help", HELP, ""),
    ("Quick Send", "ksend.exe", ""),
    ("Terminal", "kterm.exe", TERMINAL),
    ("Task Manager", "ktask.exe", TASK_MANAGER),
    ("Settings", "ksettings.exe", SETTINGS),
    ("Control Panel", CONTROL, CONTROL_PANEL),
    ("Soundboard", "ksound.exe", ""),
    ("Cursor Blur", "kblur.exe", ""),
    ("Live Wallpaper", "kwall.exe", ""),
];

/// Stands for where Spotify is, which differs from one account to the next.
const SPOTIFY: &str = "Spotify";

/// Starts the snipping tool; `what` is a `Snip`.
pub fn snip(what: usize) {
    let of_the_front = [(crate::keys::Snip::FrontPicture, false), (crate::keys::Snip::FrontFilm, true)];
    if let Some((_, is_film)) = of_the_front.into_iter().find(|(snip, _)| *snip as usize == what) {
        return crate::game::take_front(is_film);
    }
    let words: &[&str] = match what {
        what if what == crate::keys::Snip::Film as usize => &["--film"],
        what if what == crate::keys::Snip::Text as usize => &["--text"],
        what if what == crate::keys::Snip::Whole as usize => &["--whole"],
        _ => &[],
    };
    let Some(program) = kit::sibling(SNIPPING) else { return };
    if let Ok(child) = std::process::Command::new(program).args(words).spawn() {
        let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    }
}

/// Has Kify bring the music to the front (`--play`), or its window for the looks (`--looks`).
pub fn open_kify(what: &str) {
    let _ = kit::sibling("kmusic.exe").map(|program| std::process::Command::new(program).arg(what).spawn());
}

/// The id behind a name in the table. Spotify only becomes Kify while it wears one of its looks.
fn replaced(id: &str) -> Option<String> {
    match id {
        "" => None,
        SPOTIFY => dressed_spotify(),
        _ => Some(id.into()),
    }
}

/// Spotify's program, if Kify has dressed it.
pub fn dressed_spotify() -> Option<String> {
    let program = PathBuf::from(std::env::var_os("APPDATA")?).join(r"Spotify\Spotify.exe");
    (file(r"music\version.txt").exists() && program.exists()).then(|| program.to_string_lossy().into_owned())
}

/// The suite's programs that are installed, each with its file.
pub fn suite(file: impl Fn(&str) -> Option<String>) -> Vec<(App, String)> {
    let installed = SUITE.iter().filter_map(|(name, own, instead_of)| {
        let file = file(own)?;
        let path = replaced(instead_of).unwrap_or_else(|| file.clone());
        Some((App { name: name.to_string(), path, runs: 0 }, file))
    });
    installed.collect()
}

/// The suite's own version of a program.
pub fn own_version(path: &str) -> Option<String> {
    let (_, own, _) = SUITE.iter().find(|(.., instead_of)| replaced(instead_of).is_some_and(|id| id.eq_ignore_ascii_case(path)))?;
    kit::sibling(own)
}

/// What a program of the suite, or one that it stands for, is called.
pub fn suite_name(path: &str) -> Option<&'static str> {
    let file = path.rsplit('\\').next()?;
    SUITE.iter().find(|(_, own, instead_of)| {
        own.rsplit('\\').next().is_some_and(|own| own.eq_ignore_ascii_case(file)) || replaced(instead_of).is_some_and(|id| id.eq_ignore_ascii_case(path))
    }).map(|(name, ..)| *name)
}

/// Who has given Start its programs: nobody yet, one of the versions that pinned each new program of the suite (up to
/// 1.14), or 1.15, which left the first `ROW_THEN` of all those.
#[derive(Clone, Copy, PartialEq)]
enum Pinned {
    Nothing,
    Everything,
    OneRow,
}

const ROW_THEN: usize = 6;

/// Gives Start the basics, once, and takes away what only an update has pinned. Everything else is found by typing.
pub fn pin_basics(suite: &[(App, String)]) {
    const DONE: &str = "basics";
    let record = file("offered.txt");
    let before = match fs::read_to_string(&record).unwrap_or_default().as_str() {
        DONE => return,
        "" => Pinned::Nothing,
        "one row" => Pinned::OneRow,
        _ => Pinned::Everything,
    };
    let lines: Vec<String> = basics(pins(), before, suite).iter().map(|(path, name)| format!("{path}\t{name}")).collect();
    let _ = fs::write(file("pins.txt"), lines.join("\n"));
    let _ = fs::write(record, DONE);
}

type Pins = Vec<(String, String)>;

fn basics(pins: Pins, before: Pinned, suite: &[(App, String)]) -> Pins {
    let is_basic = |app: &App| BASICS.contains(&app.name.as_str());
    let from_an_update = |at: usize, path: &str| {
        let could_be = match before {
            Pinned::Nothing => false,
            Pinned::Everything => true,
            Pinned::OneRow => at < ROW_THEN,
        };
        could_be && suite.iter().any(|(app, _)| app.path.eq_ignore_ascii_case(path) && !is_basic(app))
    };
    let mut pins: Pins = pins.into_iter().enumerate().filter(|(at, (path, _))| !from_an_update(*at, path)).map(|(_, pin)| pin).collect();
    // Up to 1.14 they had all been there, so whoever lacks one has unpinned it.
    let missing = BASICS.iter().filter(|_| before != Pinned::Everything).filter_map(|name| suite.iter().find(|(app, _)| app.name == *name));
    for (app, _) in missing {
        if !pins.iter().any(|(path, name)| path.eq_ignore_ascii_case(&app.path) || *name == app.name) {
            pins.push((app.path.clone(), app.name.clone()));
        }
    }
    pins
}

/// Opens an entry, or with `windows:` a page of Windows' own Settings that ours cannot stand in for. Runs in a child process, so nothing it loads stays with the shell.
pub fn open(path: &str, verb: &str) {
    count_run(path);
    if let Some(action) = path.strip_prefix("power:") {
        return crate::system::power(action);
    }
    let part = path.strip_prefix(ITEM).or((path == WINDOWS_TOOLS).then_some("paneltools"));
    if let Some((part, own)) = part.zip(kit::sibling(CONTROL)) {
        return execute_with(&own, &format!("\"{part}\""), "open");
    }
    if let Some((row, own)) = path.strip_prefix(ROW).zip(kit::sibling("ksettings.exe")) {
        return execute_with(&own, &format!("row \"{row}\""), "open");
    }
    if let Some((page, own)) = path.strip_prefix(PAGE).zip(kit::sibling("ksettings.exe")) {
        return execute_with(&own, page, "open");
    }
    let address = if path.starts_with(WINDOWS_SETTINGS) { "ms-settings:" } else { path };
    if page(address).is_some() {
        return follow(address);
    }
    if let Some(theirs) = path.strip_prefix("windows:") {
        let address = format!("ms-settings:{theirs}");
        crate::usurp::lead_in(&address);
        return execute(&address, verb);
    }
    execute(&own_version(path).unwrap_or_else(|| shell_path(path)), verb);
}

/// The suite's page for an address. The window of Windows Security only opens with Explorer.
pub fn page(address: &str) -> Option<&'static str> {
    let is_security = || address.starts_with("windowsdefender:") || address.starts_with(WINDOWS_SECURITY);
    kit::pages::own(address).or_else(|| (is_security() && crate::host::is_on()).then_some("protection"))
}

/// Where a notification leads to.
pub fn follow(address: &str) {
    match (page(address), kit::sibling("ksettings.exe")) {
        (Some(page), Some(own)) => execute_with(&own, page, "open"),
        _ => execute(address, "open"),
    }
}

pub fn execute(target: &str, verb: &str) {
    execute_with(target, "", verb);
}

pub fn execute_with(target: &str, arguments: &str, verb: &str) {
    if let Some(app) = kit::app::packaged(target).filter(|_| kit::sight::is_desktop_ours()) {
        return kit::app::open(app, arguments);
    }
    let folder = std::path::Path::new(target).parent().filter(|p| p.is_dir()).map(|p| HSTRING::from(p.as_os_str()));
    unsafe {
        let folder = folder.unwrap_or_default();
        ShellExecuteW(None, &HSTRING::from(verb), &HSTRING::from(target), &HSTRING::from(arguments), &folder, SW_SHOWNORMAL);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library(names: &[(&str, &str, u32)]) -> Library {
        let apps = names.iter().map(|(n, p, r)| App { name: n.to_string(), path: p.to_string(), runs: *r }).collect();
        Library { apps, extras: Vec::new(), icons: None }
    }

    fn best(library: &Library, query: &str) -> Option<String> {
        library.search(query, 5).first().map(|(_, i)| library.apps[*i].name.clone())
    }

    #[test]
    fn the_suite_knows_its_own_names() {
        assert_eq!(suite_name("C:\\x\\KSOUND.exe"), Some("Soundboard"));
        assert!(suite_name("C:\\x\\Tangerine.exe") == Some("Tangerine") && suite_name("C:\\x\\game.exe").is_none() && suite_name("").is_none());
    }

    #[test]
    fn start_has_the_basics_and_what_people_pin() {
        let here = suite(|file| Some(format!(r"C:\k\{file}")));
        assert_eq!(here.len(), SUITE.len());
        let pin = |name: &str| here.iter().find(|(app, _)| app.name == name).map_or((format!("x.{name}"), name.into()), |(app, _)| (app.path.clone(), name.into()));
        let after = |names: &[&str], before| {
            let pins = basics(names.iter().map(|name| pin(name)).collect(), before, &here);
            pins.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
        };
        assert_eq!(after(&[], Pinned::Nothing), BASICS);
        assert_eq!(after(&["Steam", "Kify", "Terminal"], Pinned::Nothing), ["Steam", "Kify", "Terminal", "Files", "Settings", "Kcord"]);
        let many = ["Files", "Discord", "Settings", "Terminal", "Soundboard", "Task Manager", "Tangerine", "Kcord", "Get"];
        assert_eq!(after(&many, Pinned::Everything), ["Files", "Discord", "Settings", "Kcord"], "unpinned is unpinned");
        assert_eq!(after(&many[..6], Pinned::OneRow), ["Files", "Discord", "Settings", "Kcord", "Kify"]);
        assert_eq!(after(&many[..7], Pinned::OneRow), ["Files", "Discord", "Settings", "Tangerine", "Kcord", "Kify"], "the seventh was pinned by hand");
    }

    #[test]
    fn single_settings_are_found() {
        let library = Library::load();
        let best = |query| library.search(query, 3).into_iter().map(|(_, i)| (library.apps[i].name.as_str(), library.place(i))).collect::<Vec<_>>();
        assert_eq!(best("night light"), [("Night light", "Settings")], "the page is there only once");
        assert_eq!(best("room for the bin"), [("Room for the bin", "Storage settings")]);
        assert!(best("dns").iter().any(|(_, place)| *place == "Network & internet"), "{:?}", best("dns"));
        assert_eq!(best("refresh rate")[0].0, "Refresh rate");
    }

    #[test]
    fn finds_what_people_type() {
        let l = library(&[
            ("Discord Canary", "a", 3),
            ("Discord", "b", 18),
            ("Visual Studio Code", "c", 0),
            ("Visual Studio Installer", "d", 0),
            ("Task Manager", "e", 27),
            ("Task Scheduler", "f", 0),
            ("Restart", "power:restart", 0),
            ("Resource Monitor", "g", 0),
        ]);
        assert_eq!(best(&l, "dis").unwrap(), "Discord");
        assert_eq!(best(&l, "vsc").unwrap(), "Visual Studio Code");
        assert_eq!(best(&l, "studio c").unwrap(), "Visual Studio Code");
        assert_eq!(best(&l, "task").unwrap(), "Task Manager");
        assert_eq!(best(&l, "res").unwrap(), "Resource Monitor");
        assert_eq!(best(&l, "restart").unwrap(), "Restart");
        assert_eq!(best(&l, "zzz"), None);
        assert_eq!(best(&l, " "), None);
    }

    #[test]
    fn items_of_the_control_panel_are_found_with_their_sign() {
        let library = Library::load();
        let at = library.apps.iter().position(|app| app.name == "Device Manager" && app.path.starts_with(ITEM)).unwrap();
        assert_eq!(library.sign(at), kit::panel::items().find(|item| item.name == "Device Manager").map(|item| item.glyph));
        assert!((library.installed()..library.apps.len()).all(|app| library.art(app).is_some() && library.sign(app).is_some()));
        assert!(library.art(library.apps.len()).is_none() && library.sign(library.apps.len()).is_none());
        assert!(!items().any(|item| ["Fonts", "Task Manager"].contains(&item.name)));
    }

    #[test]
    fn paths_go_to_the_right_place() {
        assert_eq!(shell_path("ms-settings:display"), "ms-settings:display");
        assert_eq!(shell_path(r"C:\x\a.exe"), r"C:\x\a.exe");
        assert_eq!(shell_path("Valve.Steam.Client"), r"shell:AppsFolder\Valve.Steam.Client");
        assert_eq!(shell_path("steam://rungameid/1"), r"shell:AppsFolder\steam://rungameid/1");
    }
}
