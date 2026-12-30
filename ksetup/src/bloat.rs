//! Takes away the apps that come with Windows without anyone asking for them: advertising, games, Xbox, Edge
//! and OneDrive. What the user has used stays, and so does what other programs, safety or help depend on.

use crate::change::{self, text, Change};
use crate::{edge, packages};
use kit::registry::{self, subkeys, MACHINE, USER};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// Advertising, web pages in the shape of an app, and what Microsoft itself has given up. None of these keeps
/// anything of the user's.
const USELESS: [&str; 37] = [
    "Microsoft.3DBuilder",
    "Microsoft.549981C3F5F10",
    "Microsoft.Ai.Copilot.Provider",
    "Microsoft.BingFinance",
    "Microsoft.BingFoodAndDrink",
    "Microsoft.BingHealthAndFitness",
    "Microsoft.BingNews",
    "Microsoft.BingSearch",
    "Microsoft.BingSports",
    "Microsoft.BingTranslator",
    "Microsoft.BingTravel",
    "Microsoft.BingWeather",
    "Microsoft.Copilot",
    "Microsoft.Edge.GameAssist",
    "Microsoft.GetHelp",
    "Microsoft.Getstarted",
    "Microsoft.M365Companions",
    "Microsoft.Messaging",
    "Microsoft.Microsoft3DViewer",
    "Microsoft.MicrosoftOfficeHub",
    "Microsoft.MicrosoftPCManager",
    "Microsoft.MicrosoftPowerBIForWindows",
    "Microsoft.MixedReality.Portal",
    "Microsoft.NetworkSpeedTest",
    "Microsoft.News",
    "Microsoft.OneConnect",
    "Microsoft.People",
    "Microsoft.PowerAutomateDesktop",
    "Microsoft.Print3D",
    "Microsoft.StartExperiencesApp",
    "Microsoft.WidgetsPlatformRuntime",
    "Microsoft.Windows.AIHub",
    "Microsoft.Windows.DevHome",
    "Microsoft.WindowsFeedbackHub",
    "Microsoft.WindowsMaps",
    "Microsoft.ZuneVideo",
    "MicrosoftWindows.Client.WebExperience",
];

/// These can hold notes, sign-ins or a score, so they go only where nothing was ever saved. Those of other
/// makers are named without them, as they have changed hands.
const UNUSED: [&str; 57] = [
    "Clipchamp.Clipchamp",
    "Microsoft.MicrosoftJournal",
    "Microsoft.MicrosoftSolitaireCollection",
    "Microsoft.MicrosoftStickyNotes",
    "Microsoft.MSPaint",
    "Microsoft.Office.OneNote",
    "Microsoft.Office.Sway",
    "Microsoft.OutlookForWindows",
    "Microsoft.SkypeApp",
    "Microsoft.Todos",
    "Microsoft.Whiteboard",
    "Microsoft.WindowsAlarms",
    "Microsoft.windowscommunicationsapps",
    "Microsoft.WindowsSoundRecorder",
    "Microsoft.YourPhone",
    "MicrosoftTeams",
    "MicrosoftWindows.CrossDevice",
    "MSTeams",
    "ACGMediaPlayer",
    "AdobeCreativeCloudExpress",
    "AdobePhotoshopExpress",
    "Amazon",
    "Asphalt8Airborne",
    "AutodeskSketchBook",
    "BubbleWitch3Saga",
    "CaesarsSlotsFreeCasino",
    "CandyCrushFriends",
    "CandyCrushSaga",
    "CandyCrushSodaSaga",
    "COOKINGFEVER",
    "37853FC22B2CE",
    "DisneyMagicKingdoms",
    "DrawboardPDF",
    "Duolingo-LearnLanguagesforFree",
    "Facebook",
    "FarmHeroesSaga",
    "FarmVille2CountryEscape",
    "Flipboard",
    "HiddenCity",
    "HuluPlus",
    "iHeartRadio",
    "Instagram",
    "InstagramBeta",
    "LinkedInforWindows",
    "MarchofEmpires",
    "Netflix",
    "NYTCrossword",
    "PandoraMediaInc",
    "PhototasticCollage",
    "PicsArt-PhotoStudio",
    "PrimeVideo",
    "RoyalRevolt2",
    "SlingTV",
    "SpotifyMusic",
    "TikTok",
    "TuneInRadio",
    "WhatsAppDesktop",
];

const XBOX: &str = "Microsoft.GamingApp";
const GAME_BAR: &str = "Microsoft.XboxGamingOverlay";
/// These let people sign in to their games with an Xbox account.
const MINECRAFT: [&str; 3] = ["Microsoft.4297127D64EC6", "Microsoft.MinecraftUWP", "Microsoft.MinecraftJavaEdition"];

const CLASSES: &str = r"Software\Classes";
const ONE_DRIVE: &str = "OneDrive";
/// Beside the suite: the families of the apps that are gone, and the values that were changed for it.
const APPS: &str = "removed apps.txt";
const VALUES: &str = "removed.txt";

/// What keeps parts of Xbox on a PC.
#[derive(Clone, Copy, Default)]
struct Games {
    /// Games of the Xbox app are on a disk.
    from_xbox: bool,
    /// A game needs an Xbox account.
    signs_in: bool,
    /// Only half of the processor has the large cache, and the Game Bar tells Windows when a game wants it.
    halves: bool,
}

impl Games {
    fn of(user: &str) -> Self {
        const FIXED: u32 = 3;
        let drives = unsafe { GetLogicalDrives() };
        let disks = (0..26u8).filter(|at| drives >> at & 1 == 1).map(|at| format!("{}:\\", (b'A' + at) as char));
        let from_xbox = disks.filter(|disk| unsafe { GetDriveTypeW(&windows::core::HSTRING::from(disk)) } == FIXED).any(|disk| has_games_of_xbox(Path::new(&disk)));
        let processor = registry::string(MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default();
        let others = [&MINECRAFT[..], &["Microsoft.GamingServices"]].concat();
        Self { from_xbox, signs_in: from_xbox || !packages::full_names(&others, user).is_empty(), halves: has_halves(&processor) }
    }
}

/// A file at the top of a disk names the folder of its games. Minecraft lies there too, and has a launcher of its
/// own.
fn has_games_of_xbox(disk: &Path) -> bool {
    let Ok(note) = std::fs::read(disk.join(".GamingRoot")) else { return false };
    let units: Vec<u16> = note.get(8..).unwrap_or_default().chunks_exact(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).take_while(|unit| *unit != 0).collect();
    let folder = disk.join(String::from_utf16_lossy(&units).trim_start_matches('\\'));
    let is_game = |name: String| name != "GameSave" && !name.starts_with("Minecraft");
    // Whoever has a note that cannot be read keeps the app.
    units.is_empty() || std::fs::read_dir(folder).map_or(true, |games| games.flatten().any(|game| is_game(game.file_name().to_string_lossy().into_owned())))
}

fn has_halves(processor: &str) -> bool {
    processor.contains("Ryzen 9") && processor.contains("X3D")
}

fn goes(name: &str, is_used: impl FnOnce() -> bool, games: Games) -> bool {
    let own = name.rsplit_once('.').map_or(name, |(_, own)| own);
    let is_among = |list: &[&str]| list.iter().any(|listed| listed.eq_ignore_ascii_case(name) || listed.eq_ignore_ascii_case(own));
    match name {
        XBOX | "Microsoft.XboxApp" => !games.from_xbox,
        GAME_BAR | "Microsoft.XboxGameOverlay" | "Microsoft.XboxSpeechToTextOverlay" => !games.halves,
        "Microsoft.XboxIdentityProvider" | "Microsoft.Xbox.TCUI" => !games.signs_in,
        _ => is_among(&USELESS) || is_among(&UNUSED) && !is_used(),
    }
}

/// Whether an app has saved something. Windows makes its folders right away, but leaves them empty.
fn has_files(data: &Path) -> bool {
    fn any(folder: &Path) -> bool {
        std::fs::read_dir(folder).is_ok_and(|all| all.flatten().any(|entry| entry.file_type().is_ok_and(|kind| if kind.is_dir() { any(&entry.path()) } else { true })))
    }
    ["LocalState", "LocalCache", "RoamingState"].iter().any(|name| any(&data.join(name)))
}

/// What needs an administrator. Edge and Copilot come first because they are brought back last, when nothing forbids
/// it anymore.
pub fn machine(user: &str) -> Vec<Change> {
    let games = Games::of(user);
    let mut changes = vec![Change::Edge, Change::Copilot];
    changes.extend(packages::for_new_accounts().into_iter().filter(|app| goes(&app.name, || false, games)).map(|app| Change::NewAccounts(app.family)));
    changes.extend(edge::stay_away());
    changes
}

/// Uninstalls what nobody needs, for this user. What has gone once and is back was wanted, so it stays.
/// Returns those that are still in use.
pub fn remove(home: &Path, tell: &dyn Fn(f32)) -> Vec<String> {
    let record = home.join(APPS);
    let before = std::fs::read_to_string(&record).unwrap_or_default();
    let has_gone = |family: &str| before.lines().any(|line| line == family);
    let (games, data) = (Games::of(""), data());
    let unwanted = |app: &packages::App| !has_gone(&app.family) && goes(&app.name, || has_files(&data.join("Packages").join(&app.family)), games);
    let apps: Vec<_> = packages::all().into_iter().filter(unwanted).collect();
    let mut kept = Vec::new();
    for (i, app) in apps.iter().enumerate() {
        tell(i as f32 / apps.len() as f32);
        kept.extend(packages::remove(&[&app.name], &record).unwrap_or_default());
    }
    remove_one_drive(home);
    let _ = change::make(&stand_ins(home), &home.join(VALUES));
    kept
}

/// Puts back what Windows still has, and leaves the rest to the Store.
pub fn bring_back(home: &Path) {
    change::undo(&home.join(VALUES));
    let missing = packages::bring_back(&home.join(APPS)).unwrap_or_default();
    if missing.iter().any(|family| family == ONE_DRIVE) {
        let _ = Command::new(windows_folder().join(r"System32\OneDriveSetup.exe")).arg("/silent").creation_flags(CREATE_NO_WINDOW.0).spawn();
    }
}

/// Edge keeps its favourites in the same kind of file as Tangerine, so they come along.
pub fn save_favourites() {
    let (from, to) = (data().join(r"Microsoft\Edge\User Data\Default\Bookmarks"), data().join(r"Tangerine\User Data\Default\Bookmarks"));
    if from.exists() && !to.exists() {
        let _ = to.parent().map(std::fs::create_dir_all);
        let _ = std::fs::copy(from, to);
    }
}

/// Windows and games keep calling for the Game Bar and for Edge, and without them it would ask for a new app
/// every time.
fn stand_ins(home: &Path) -> Vec<Change> {
    let answer = |link: &str, with: String| {
        let key = format!(r"{CLASSES}\{link}");
        [text(false, &key, "", &format!("URL:{link}")), text(false, &key, "URL Protocol", ""), text(false, &format!(r"{key}\shell\open\command"), "", &with)]
    };
    let mut changes = Vec::new();
    if packages::full_names(&[GAME_BAR], "").is_empty() {
        // Ends right away.
        let nothing = windows_folder().join(r"System32\systray.exe").display().to_string();
        changes.extend(["ms-gamebar", "ms-gamebarservices", "ms-gamingoverlay"].into_iter().flat_map(|link| answer(link, nothing.clone())));
    }
    let browser = home.join(r"Tangerine\Tangerine.exe");
    if !edge::EDGE.is_here() && browser.exists() {
        changes.extend(answer("microsoft-edge", format!("\"{}\" --single-argument %1", browser.display())));
    }
    changes
}

/// Only where nobody has signed in, as it may hold the only copy of somebody's files. It asks for an administrator
/// itself, unless one starts this.
pub fn remove_one_drive(home: &Path) {
    let record = home.join(APPS);
    let gone = std::fs::read_to_string(&record).unwrap_or_default();
    if !gone.lines().any(|line| line == ONE_DRIVE) && uninstall_one_drive() {
        let _ = std::fs::write(&record, format!("{gone}{ONE_DRIVE}\n"));
    }
}

fn uninstall_one_drive() -> bool {
    const ACCOUNTS: &str = r"Software\Microsoft\OneDrive\Accounts";
    const ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\OneDriveSetup.exe";
    let is_used = |account: String| {
        let about = |name| registry::string(USER, &format!(r"{ACCOUNTS}\{account}"), name);
        about("UserEmail").is_some() || about("UserFolder").is_some_and(|folder| holds_files(Path::new(&folder)))
    };
    if subkeys(USER, ACCOUNTS).into_iter().any(is_used) {
        return false;
    }
    let Some(command) = registry::string(USER, ENTRY, "UninstallString") else { return false };
    let (program, options) = split(&command);
    Command::new(program).raw_arg(options).creation_flags(CREATE_NO_WINDOW.0).status().is_ok() && registry::string(USER, ENTRY, "UninstallString").is_none()
}

/// OneDrive makes its folder before anybody signs in, with nothing but the file that gives it its symbol.
fn holds_files(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(files) => files.into_iter().any(|file| file.map_or(true, |file| !file.file_name().eq_ignore_ascii_case("desktop.ini"))),
        Err(why) => why.kind() != std::io::ErrorKind::NotFound,
    }
}

/// The program of a command line, which is not always in quotation marks, and what it is told.
pub fn split(command: &str) -> (&str, &str) {
    let command = command.trim();
    if let Some((program, options)) = command.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        return (program, options.trim());
    }
    let end = command.to_ascii_lowercase().find(".exe").map_or(command.len(), |at| at + 4);
    (&command[..end], command[end..].trim())
}

fn data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").unwrap_or_default().into()
}

pub fn windows_folder() -> PathBuf {
    std::env::var_os("SystemRoot").unwrap_or(r"C:\Windows".into()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_GAMES: Games = Games { from_xbox: false, signs_in: false, halves: false };

    #[test]
    fn an_empty_onedrive_is_not_in_use() {
        let folder = std::env::temp_dir().join(format!("ksetup onedrive {}", std::process::id()));
        assert!(!holds_files(&folder));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("desktop.ini"), "").unwrap();
        assert!(!holds_files(&folder));
        std::fs::create_dir(folder.join("Documents")).unwrap();
        assert!(holds_files(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn what_was_used_stays() {
        let used = |name: &str| goes(name, || true, NO_GAMES);
        let unused = |name: &str| goes(name, || false, NO_GAMES);
        for name in ["Microsoft.MicrosoftStickyNotes", "MSTeams", "SpotifyAB.SpotifyMusic", "7EE7776C.LinkedInforWindows", "king.com.CandyCrushSaga"] {
            assert!(!used(name), "{name} may hold something");
        }
        for name in ["Microsoft.MicrosoftStickyNotes", "MSTeams", "SpotifyAB.SpotifyMusic", "7EE7776C.LinkedInforWindows", "FACEBOOK.FACEBOOK", "Disney.37853FC22B2CE"] {
            assert!(unused(name), "{name} was never opened");
        }
        assert!(used("Microsoft.BingWeather") && used("Microsoft.Copilot"));
    }

    #[test]
    fn what_others_need_stays() {
        for name in [
            "Microsoft.WindowsStore", "Microsoft.StorePurchaseApp", "Microsoft.DesktopAppInstaller", "Microsoft.SecHealthUI", "Microsoft.Windows.Photos",
            "Microsoft.WindowsCalculator", "Microsoft.WindowsCamera", "Microsoft.ZuneMusic", "Microsoft.ScreenSketch", "MicrosoftCorporationII.QuickAssist",
            "MicrosoftCorporationII.MicrosoftFamily", "Microsoft.HEIFImageExtension", "Microsoft.VCLibs.140.00", "Microsoft.AAD.BrokerPlugin", "Microsoft.GamingServices",
            "NVIDIACorp.NVIDIAControlPanel", "RealtekSemiconductorCorp.RealtekAudioControl", "Microsoft.4297127D64EC6", "Claude", "Microsoft.WindowsNotepad",
        ] {
            assert!(!goes(name, || false, NO_GAMES), "{name}");
        }
    }

    #[test]
    fn games_keep_the_parts_of_xbox_they_need() {
        let parts = [XBOX, GAME_BAR, "Microsoft.XboxIdentityProvider"];
        let left = |games: Games| parts.map(|name| !goes(name, || true, games));
        assert_eq!(left(NO_GAMES), [false; 3]);
        assert_eq!(left(Games { signs_in: true, ..NO_GAMES }), [false, false, true], "Minecraft");
        assert_eq!(left(Games { from_xbox: true, signs_in: true, ..NO_GAMES }), [true, false, true], "Game Pass");
        assert_eq!(left(Games { halves: true, ..NO_GAMES }), [false, true, false]);
        assert!(has_halves("AMD Ryzen 9 7950X3D 16-Core Processor") && !has_halves("AMD Ryzen 7 7800X3D 8-Core Processor") && !has_halves("12th Gen Intel(R) Core(TM) i5-12600KF"));
    }

    #[test]
    fn minecraft_needs_no_xbox_app() {
        let disk = std::env::temp_dir().join(format!("ksetup games {}", std::process::id()));
        std::fs::create_dir_all(disk.join(r"My Games\GameSave")).unwrap();
        assert!(!has_games_of_xbox(&disk));
        let name = "My Games\0".encode_utf16().flat_map(u16::to_le_bytes);
        std::fs::write(disk.join(".GamingRoot"), [&b"RGBX\x01\0\0\0"[..], &name.collect::<Vec<_>>()].concat()).unwrap();
        std::fs::create_dir(disk.join(r"My Games\Minecraft- Java Edition")).unwrap();
        assert!(!has_games_of_xbox(&disk));
        std::fs::create_dir(disk.join(r"My Games\Forza Horizon 5")).unwrap();
        assert!(has_games_of_xbox(&disk));
        std::fs::write(disk.join(".GamingRoot"), "?").unwrap();
        assert!(has_games_of_xbox(&disk));
        std::fs::remove_dir_all(disk).unwrap();
    }

    #[test]
    fn empty_folders_are_no_use() {
        let app = std::env::temp_dir().join(format!("ksetup bloat {}", std::process::id()));
        std::fs::create_dir_all(app.join(r"LocalState\deep\er")).unwrap();
        std::fs::create_dir_all(app.join("Settings")).unwrap();
        std::fs::write(app.join(r"Settings\settings.dat"), "Windows writes this itself").unwrap();
        assert!(!has_files(&app) && !has_files(Path::new(r"C:\no such folder")));
        std::fs::write(app.join(r"LocalState\deep\er\note"), "").unwrap();
        assert!(has_files(&app));
        std::fs::remove_dir_all(app).unwrap();
    }

    #[test]
    fn commands_are_taken_apart() {
        assert_eq!(split(r#""C:\Program Files (x86)\Edge\setup.exe" --uninstall --msedge"#), (r"C:\Program Files (x86)\Edge\setup.exe", "--uninstall --msedge"));
        assert_eq!(split(r"C:\Users\Jo Doe\OneDrive\24.1\OneDriveSetup.exe  /uninstall "), (r"C:\Users\Jo Doe\OneDrive\24.1\OneDriveSetup.exe", "/uninstall"));
    }

    #[test]
    #[ignore = "only looks: what would go from this PC"]
    fn what_would_go() {
        let games = Games::of("");
        println!("games of Xbox {}, account needed {}, halves {}", games.from_xbox, games.signs_in, games.halves);
        for app in packages::all() {
            let used = has_files(&data().join("Packages").join(&app.family));
            println!("{} {}{}", if goes(&app.name, || used, games) { "goes " } else { "stays" }, app.family, if used { ", used" } else { "" });
        }
        machine(&kit::program::own_user().unwrap()).iter().chain(&stand_ins(&kit::settings::folder())).for_each(|change| println!("{change:?}"));
    }
}
