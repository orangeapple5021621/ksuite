//! What Windows starts for this user's folders, text files, and windows for saving and opening.
//! What was there before is written down, so everything can be given back.

use crate::apps;
use kit::program::is_taken;
use kit::registry::{self, MACHINE, USER};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use windows::core::HSTRING;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{IEnumAssocHandlers, SHAssocEnumHandlersForProtocolByApplication, SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};

const CLASSES: &str = r"Software\Classes";
/// Folders and drives, which get a verb of their own, so programs that add theirs do not take over.
const FOLDERS: [&str; 2] = ["Directory", "Drive"];
const BIN: &str = r"CLSID\{645FF040-5081-101B-9F08-00AA002F954E}";
/// What Windows starts for this user after signing in, instead of Explorer.
const SIGN_IN: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const SHELL: &str = "Shell";
/// What Windows runs for Win+E.
const HOME: &str = r"CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
/// The classes that programs and the desktop ask for every folder window, and ours that Windows takes
/// instead. Only `TreatAs` works: users may not replace the program behind a class of the whole machine.
const FOLDER_WINDOWS: [&str; 2] = ["{75DFF2B7-6936-4C06-A8BB-676A7B00B24B}", "{682159D9-C321-47CA-B3F1-30E36B2EC8B9}"];
const OURS: &str = "{9F471958-D157-400F-A918-A6459F31605D}";
/// The windows in which programs save and open.
const DIALOGS: [&str; 2] = ["{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}", "{DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7}"];

/// Addresses that other programs open, and what they get for them.
struct Links {
    program: &'static str,
    name: &'static str,
    /// What the addresses begin with.
    of: &'static [&'static str],
    words: &'static str,
    when: When,
}

#[derive(Clone, Copy, PartialEq)]
enum When {
    Always,
    /// No other program offers itself for them. Windows would only know to look in the Store.
    Alone,
    /// The suite's desktop is on. The app for them needs Explorer.
    OwnDesktop,
}

const LINKS: [Links; 12] = [
    Links { program: apps::SNIPPING, name: "Snipping Tool", of: &["ms-screenclip", "ms-screensketch"], words: " \"%1\"", when: When::Always },
    Links { program: "kcalc.exe", name: "Calculator", of: &["calculator", "ms-calculator"], words: "", when: When::Always },
    Links { program: apps::STICKY, name: "Sticky Notes", of: &["ms-stickynotes"], words: "", when: When::Always },
    Links { program: apps::CAMERA, name: "Camera", of: &["microsoft.windows.camera"], words: "", when: When::Always },
    Links { program: apps::RECORDER, name: "Recorder", of: &["ms-callrecording"], words: "", when: When::Always },
    Links { program: crate::alarms::CLOCK, name: "Clock", of: &["ms-clock"], words: " \"%1\"", when: When::Always },
    Links { program: apps::PHOTO_VIEWER, name: "Photos", of: &["ms-photos"], words: " \"%1\"", when: When::Always },
    Links { program: apps::HELP, name: "Quick Help", of: &["ms-quick-assist"], words: " \"%1\"", when: When::Always },
    Links { program: "ksettings.exe", name: "K Suite's Settings", of: &["ksuite"], words: " \"%1\"", when: When::Always },
    Links { program: apps::PLAYER, name: "Player", of: &["ms-media-player", "mswindowsmusic", "mswindowsvideo"], words: " \"%1\"", when: When::Always },
    Links { program: "kfiles.exe", name: "Address", of: &["mailto", "tel", "callto", "sms", "webcal", "webcals"], words: " --link \"%1\"", when: When::Alone },
    Links { program: "kget.exe", name: "Get", of: &[STORE_LINK], words: " \"%1\"", when: When::OwnDesktop },
];
const STORE_LINK: &str = "ms-windows-store";
const STORE: &str = "Microsoft.WindowsStore_8wekyb3d8bbwe!App";
/// Where Windows keeps what the user chose for each kind of address.
const LINK_CHOICES: &str = r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations";

/// Kinds of pictures that Windows would print with a window of its own.
const PRINTED: [&str; 12] = ["image", ".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".tif", ".tiff", ".heic", ".avif"];

/// An app of Windows whose files are opened by a program of the suite.
struct Opener {
    app: &'static str,
    program: &'static str,
    /// What the app offers for a file, and what the program is told for it.
    verbs: &'static [(&'static str, &'static str)],
    /// It is offered for every file, as each can be looked at as text, and what it opens can be printed.
    is_for_text: bool,
    /// The one Windows shows for the app's files.
    icon: &'static str,
    kinds: &'static [Kinds],
}

/// Files that are alike. If the app is gone, they still ask for it, and then get the program.
struct Kinds {
    /// The class for those that nothing on this PC opens, and what they are called.
    class: &'static str,
    name: &'static str,
    icon: &'static str,
    of: &'static [&'static str],
}

impl Opener {
    fn all(&self) -> impl Iterator<Item = &'static str> {
        self.kinds.iter().flat_map(|kinds| kinds.of.iter().copied())
    }
}

const OPENERS: [Opener; 9] = [
    Opener {
        app: apps::NOTEPAD,
        program: "knote.exe",
        verbs: &[("open", ""), ("Edit", "")],
        is_for_text: true,
        icon: r"C:\Windows\System32\imageres.dll,-102",
        kinds: &[Kinds {
            class: "ksuite.text",
            name: "Text",
            icon: r"C:\Windows\System32\imageres.dll,-102",
            of: &[
                ".txt", ".log", ".ini", ".inf", ".scp", ".wtx", ".ps1", ".psd1", ".psm1", ".cfg", ".conf", ".config", ".properties", ".env", ".toml", ".yml", ".yaml", ".json", ".jsonc", ".json5", ".xml",
                ".md", ".markdown", ".csv", ".tsv", ".srt", ".vtt", ".ass", ".ssa", ".lrc", ".cue", ".diz", ".tex", ".patch", ".diff", ".gitignore", ".gitattributes", ".gitconfig", ".editorconfig", ".sh",
                ".py", ".rs", ".lua", ".luau", ".c", ".h", ".cpp", ".hpp", ".cs", ".java", ".kt", ".go", ".rb", ".php", ".sql", ".css", ".jsx", ".tsx", ".vue", ".gradle", ".cmake", ".glsl", ".hlsl",
            ],
        }],
    },
    Opener {
        app: "",
        program: apps::WRITE,
        verbs: &[("open", "")],
        is_for_text: false,
        icon: DOCUMENT_ICON,
        kinds: &[Kinds { class: DOCUMENT, name: "Document", icon: DOCUMENT_ICON, of: &[".docx", ".docm", ".dotx", ".doc", ".rtf", ".odt"] }],
    },
    Opener {
        app: "",
        program: apps::READER,
        verbs: &[("open", "")],
        is_for_text: false,
        icon: DOCUMENT_ICON,
        kinds: &[
            Kinds { class: "ksuite.help", name: "Help", icon: r"C:\Windows\System32\imageres.dll,-99", of: &[".chm"] },
            Kinds { class: "ksuite.mail", name: "Mail", icon: r"C:\Windows\System32\imageres.dll,-20", of: &[".eml", ".msg"] },
            Kinds { class: "ksuite.contact", name: "Contact", icon: r"C:\Program Files\Common Files\System\wab32res.dll,-1915", of: &[".vcf", ".contact"] },
            Kinds { class: "ksuite.dates", name: "Dates", icon: r"C:\Windows\System32\timedate.cpl,-50", of: &[".ics"] },
            Kinds { class: "ksuite.sheets", name: "Printed sheets", icon: DOCUMENT_ICON, of: &[".xps", ".oxps"] },
        ],
    },
    Opener {
        app: apps::PHOTOS,
        program: apps::PHOTO_VIEWER,
        verbs: &[("open", "")],
        is_for_text: false,
        icon: r"C:\Windows\System32\imageres.dll,-72",
        kinds: &[Kinds {
            class: "ksuite.photo",
            name: "Picture",
            icon: r"C:\Windows\System32\imageres.dll,-72",
            of: &[
                ".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".dib", ".gif", ".tif", ".tiff", ".ico", ".tga", ".qoi", ".heic", ".heif", ".avif", ".jxl", ".jxr", ".dds", ".dng", ".cr2",
                ".nef", ".arw",
            ],
        }],
    },
    Opener {
        app: apps::MEDIA_PLAYER,
        program: apps::PLAYER,
        verbs: &[("open", ""), ("Play", ""), (ENQUEUE, " --add")],
        is_for_text: false,
        icon: r"C:\Windows\System32\imageres.dll,-134",
        kinds: &[
            Kinds {
                class: "ksuite.film",
                name: "Film",
                icon: r"C:\Windows\System32\imageres.dll,-133",
                of: &[
                    ".mp4", ".m4v", ".mp4v", ".mov", ".mkv", ".mk3d", ".webm", ".avi", ".divx", ".xvid", ".wmv", ".wm", ".asf", ".mpg", ".mpeg", ".mpe", ".m1v", ".m2v", ".m2t", ".m2ts", ".mts", ".vob",
                    ".3gp", ".3gpp", ".3g2", ".3gp2", ".ogv", ".ogm",
                ],
            },
            Kinds {
                class: "ksuite.song",
                name: "Music",
                icon: r"C:\Windows\System32\imageres.dll,-131",
                of: &[
                    ".mp3", ".mp2", ".mpa", ".m4a", ".m4b", ".m4r", ".aac", ".adt", ".adts", ".flac", ".wav", ".ogg", ".oga", ".opus", ".wma", ".aif", ".aiff", ".aifc", ".mka", ".amr", ".ac3", ".ec3",
                    ".m3u", ".m3u8", ".pls", ".wpl", ".zpl", ".asx", ".wax", ".wvx", ".wmx", ".mid", ".midi", ".rmi", ".kar", ".cda", ".au", ".snd",
                ],
            },
        ],
    },
    Opener {
        app: "",
        program: "kfiles.exe",
        verbs: &[("open", "")],
        is_for_text: false,
        icon: ARCHIVE_ICON,
        kinds: &[Kinds {
            class: "ksuite.archive",
            name: "Archive",
            icon: ARCHIVE_ICON,
            of: &[".zip", ".7z", ".rar", ".tar", ".tgz", ".tbz2", ".txz", ".gz", ".bz2", ".xz", ".zst", ".lzma", ".cab"],
        }],
    },
    Opener {
        app: "",
        program: apps::REMOTE,
        verbs: &[("open", "")],
        is_for_text: false,
        icon: REMOTE_ICON,
        kinds: &[Kinds { class: "ksuite.remote", name: "Way to another PC", icon: REMOTE_ICON, of: &[".rdp"] }],
    },
    Opener {
        app: "Microsoft.DesktopAppInstaller_8wekyb3d8bbwe!App",
        program: "kapp.exe",
        verbs: &[("open", "")],
        is_for_text: false,
        icon: APP_ICON,
        kinds: &[Kinds { class: "ksuite.app", name: "App", icon: APP_ICON, of: &[".msix", ".appx", ".msixbundle", ".appxbundle", ".appinstaller"] }],
    },
    Opener {
        app: "",
        program: VIEWER,
        verbs: &[("open", "")],
        is_for_text: false,
        icon: FONT_ICON,
        kinds: &[Kinds { class: "ksuite.font", name: "Font", icon: FONT_ICON, of: &[".ttf", ".otf", ".ttc", ".fon", ".fnt"] }],
    },
];
/// Kinds that Windows itself has classes for: whose they are, what the program is told, and what is done with them.
const HANDED: [(&str, &str, &[&str], &[&str]); 11] = [
    ("knote.exe", "", &["Windows.XamlDocument"], &["open"]),
    (apps::READER, "", &["chm.file", "Microsoft Email Message"], &["open"]),
    (apps::WRITE, "", &WORDPADS, &["open"]),
    (apps::WRITE, " /p", &WORDPADS, &["print"]),
    (apps::REMOTE, "", &["RDP.File"], &["connect", "open", "edit"]),
    ("kfiles.exe", "", &ARCHIVES, &["open"]),
    ("kfiles.exe", " --attach", &["Windows.IsoFile", "Windows.VhdFile"], &["mount"]),
    (VIEWER, "", &["ttffile", "otffile", "ttcfile", "fonfile", "fntfile"], &["open", "preview"]),
    ("ksettings.exe", " saver", &["scrfile"], &["install"]),
    ("ksettings.exe", " themes", &["themefile", "themepackfile", "desktopthemepackfile"], &["open"]),
    ("ksettings.exe", " certificates", &["CERFile", "PFXFile", "SPCFile", "CertificateStoreFile"], &["open", "add"]),
];
const VIEWER: &str = "kfont.exe";
/// Our class for documents, which Files looks for as well.
const DOCUMENT: &str = "ksuite.document";
const DOCUMENT_ICON: &str = r"C:\Windows\System32\imageres.dll,-90";
const WORDPADS: [&str; 3] = ["rtffile", "docxfile", "odtfile"];
const ARCHIVE_ICON: &str = r"C:\Windows\System32\imageres.dll,-174";
/// What Windows calls its own folders for what is in an archive.
const REMOTE_ICON: &str = r"C:\Windows\System32\mstscax.dll,-13400";
const APP_ICON: &str = r"C:\Windows\System32\msiexec.exe,0";
const FONT_ICON: &str = r"C:\Windows\System32\fontext.dll,-419";
const ARCHIVES: [&str; 3] = ["CompressedFolder", "ArchiveFolder", "CABFolder"];
/// The old player that Windows still brings along holds its kinds with classes of this name.
const OLD_PLAYER: &str = "WMP11.";
/// Where Windows keeps what the user chose for each kind of file.
const CHOICES: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";
/// The word for playing something once everything before it is over.
const ENQUEUE: &str = "Enqueue";
/// In the record: which program a class was given to, or for which addresses.
const GIVEN: &str = "*";
const GIVEN_LINK: &str = "link ";

/// Which of all that the suite writes is meant.
#[derive(Clone, Copy, PartialEq)]
enum Scope {
    /// What should be there now.
    Now,
    /// What may have been written at any time.
    Ever,
}

#[derive(Clone, PartialEq, Debug)]
struct Value {
    key: String,
    name: String,
    text: String,
}

fn value(key: String, name: &str, text: impl Into<String>) -> Value {
    Value { key, name: name.into(), text: text.into() }
}

/// A command that Windows runs itself. Without the empty value it hands the job to someone else after all.
fn command(key: String, line: String) -> [Value; 2] {
    let key = format!("{key}\\command");
    [value(key.clone(), "", line), value(key, "DelegateExecute", "")]
}

/// A program of the suite in `folder`, unless it is gone.
fn program(folder: &Path, name: &str, scope: Scope) -> Option<String> {
    let path = folder.join(name);
    (scope == Scope::Ever || !is_taken(&path)).then(|| path.to_string_lossy().into_owned())
}

/// Everything for folders, files and windows.
fn wanted(folder: &Path, classes: &[(String, &Opener)], scope: Scope) -> Vec<Value> {
    let program = |name: &str| program(folder, name, scope);
    let mut all = Vec::new();
    if let Some(files) = program("kfiles.exe") {
        for class in FOLDERS {
            for verb in ["kfiles", "open", "explore"] {
                all.extend(command(format!(r"{class}\shell\{verb}"), format!("\"{files}\" \"%1\"")));
            }
            all.push(value(format!(r"{class}\shell"), "", "kfiles"));
            all.push(value(format!(r"{class}\shell\kfiles"), "", "Open in Files"));
        }
        for verb in ["open", "explore"] {
            all.extend(command(format!(r"{BIN}\shell\{verb}"), format!("\"{files}\" shell:RecycleBinFolder")));
        }
        all.extend(command(format!(r"{HOME}\shell\opennewwindow"), format!("\"{files}\"")));
        all.push(value(format!(r"CLSID\{OURS}\LocalServer32"), "", format!("\"{files}\" --host")));
        // Files that no program is known for.
        all.extend(command(r"Unknown\shell\openas".into(), format!("\"{files}\" --with \"%1\"")));
        all.extend(FOLDER_WINDOWS.map(|class| value(format!(r"CLSID\{class}\TreatAs"), "", OURS)));
    }
    for (library, node) in [("kpick.dll", ""), ("kpick32.dll", r"Wow6432Node\")] {
        for (dialog, library) in DIALOGS.iter().filter_map(|dialog| Some((dialog, program(library)?))) {
            let key = format!(r"{node}CLSID\{dialog}\InprocServer32");
            all.push(value(key.clone(), "", library));
            all.push(value(key, "ThreadingModel", "Apartment"));
        }
    }
    if let Some(settings) = program("ksettings.exe") {
        for (verb, page) in [("Display", "display"), ("Personalize", "look")] {
            all.extend(command(format!(r"DesktopBackground\Shell\{verb}"), format!("\"{settings}\" {page}")));
        }
    }
    for (path, words, classes, verbs) in HANDED.into_iter().filter_map(|(file, words, classes, verbs)| Some((program(file)?, words, classes, verbs))) {
        for (class, verb) in classes.iter().flat_map(|class| verbs.iter().map(move |verb| (class, verb))) {
            all.extend(command(format!(r"{class}\shell\{verb}"), format!("\"{path}\"{words} \"%1\"")));
        }
    }
    let print = program("kprint.exe");
    if let Some(print) = &print {
        for kind in PRINTED.iter().map(|kind| format!(r"SystemFileAssociations\{kind}\shell\print")) {
            // Windows' own window for photos comes first unless its name is empty.
            all.push(value(format!(r"{kind}\DropTarget"), "CLSID", ""));
            all.extend(command(kind, format!("\"{print}\" \"%1\"")));
        }
    }
    for (class, opener) in classes {
        let Some(path) = program(opener.program) else { continue };
        for (verb, words) in opener.verbs {
            all.extend(command(format!(r"{class}\Shell\{verb}"), format!("\"{path}\"{words} \"%1\"")));
            all.extend((*verb == ENQUEUE).then(|| value(format!(r"{class}\Shell\{verb}"), "MUIVerb", "Play after the others")));
        }
        if let Some(print) = print.as_ref().filter(|_| opener.is_for_text) {
            all.extend(command(format!(r"{class}\Shell\Print"), format!("\"{print}\" \"%1\"")));
        }
        all.push(value(format!(r"{class}\DefaultIcon"), "", opener.icon));
    }
    for (opener, path) in OPENERS.iter().filter_map(|opener| Some((opener, program(opener.program)?))) {
        let own = format!(r"Applications\{}", opener.program);
        all.extend(apps::suite_name(opener.program).map(|name| value(own.clone(), "FriendlyAppName", name)));
        all.extend(command(format!(r"{own}\shell\open"), format!("\"{path}\" \"%1\"")));
        for kinds in opener.kinds {
            let class = kinds.class;
            all.push(value(class.into(), "", kinds.name));
            all.push(value(format!(r"{class}\DefaultIcon"), "", kinds.icon));
            all.extend(command(format!(r"{class}\shell\open"), format!("\"{path}\" \"%1\"")));
            let printing = match &print {
                Some(_) if class == DOCUMENT => Some(format!("\"{path}\" /p \"%1\"")),
                Some(print) if opener.is_for_text => Some(format!("\"{print}\" \"%1\"")),
                _ => None,
            };
            all.extend(printing.into_iter().flat_map(|line| command(format!(r"{class}\shell\print"), line)));
            if !opener.is_for_text {
                all.extend(kinds.of.iter().map(|kind| value(format!(r"{own}\SupportedTypes"), kind, "")));
            }
        }
    }
    if let Some(player) = program(apps::PLAYER) {
        all.extend(command(r"AudioCD\shell\play".into(), format!("\"{player}\" \"%1\"")));
    }
    if let Some(paint) = program("kpaint.exe") {
        all.extend(pictures(&paint));
    }
    all
}

/// Pictures are edited in Paint. What opens them stays the user's choice, except for the kinds with layers,
/// which nothing else in Windows knows.
fn pictures(paint: &str) -> Vec<Value> {
    const KINDS: [&str; 16] = [".png", ".jpg", ".jpeg", ".jfif", ".webp", ".bmp", ".gif", ".tif", ".tiff", ".ico", ".tga", ".qoi", ".heic", ".avif", ".psd", ".dds"];
    const LAYERED: [&str; 2] = [".ora", ".pdn"];
    const CLASS: &str = "ksuite.picture";
    let own = r"Applications\kpaint.exe";
    let open = |key: String| command(key, format!("\"{paint}\" \"%1\""));
    let mut all = vec![value(own.into(), "FriendlyAppName", "Paint"), value(CLASS.into(), "", "Picture with layers"), value(format!(r"{CLASS}\DefaultIcon"), "", format!("{paint},0"))];
    // Windows does not count all of these as pictures, so each kind is named.
    let edited = KINDS.iter().chain(&["image"]).map(|kind| format!(r"SystemFileAssociations\{kind}\shell\edit"));
    all.extend(edited.chain([format!(r"{own}\shell\open"), format!(r"{CLASS}\shell\open")]).flat_map(open));
    all.extend(KINDS.iter().chain(&LAYERED).map(|kind| value(format!(r"{own}\SupportedTypes"), kind, "")));
    all.extend(LAYERED.map(|kind| value(kind.into(), "", CLASS)));
    all
}

/// Where all this is written, where the user's choices are, where the suite is, and what there is besides it.
struct Place {
    classes: String,
    choices: String,
    link_choices: String,
    folder: PathBuf,
    /// Whether another program opens such addresses.
    is_offered: fn(&str) -> bool,
    has_shell: fn() -> bool,
}

/// A line of the record: a key, a name, and the old text, which is missing if there was no such value.
type Line = (String, String, Option<String>);

impl Place {
    fn usual() -> Self {
        Self { classes: CLASSES.into(), choices: CHOICES.into(), link_choices: LINK_CHOICES.into(), folder: apps::file(""), is_offered, has_shell }
    }

    /// The classes of the apps that are stood in for. A packaged app gets one for each group of file types and
    /// each kind of link, with a name that nobody can guess. When it is removed they go with it, though the
    /// files still ask for them.
    fn classes_of_apps(&self, known: &[Line]) -> Vec<(String, &'static Opener)> {
        let theirs = registry::subkeys(USER, &self.classes).into_iter().filter(|class| class.starts_with("AppX")).filter_map(|class| {
            let app = self.owner(&class)?;
            let opener = OPENERS.iter().find(|opener| opener.app == app)?;
            Some((class, opener))
        });
        let given = known.iter().filter(|(_, name, _)| name == GIVEN).filter_map(|(key, _, program)| {
            let opener = OPENERS.iter().find(|opener| Some(opener.program) == program.as_deref())?;
            Some((self.class(key)?, opener))
        });
        let left = OPENERS.iter().flat_map(|opener| opener.all().map(move |kind| (kind, opener))).filter_map(|(kind, opener)| {
            let chosen = self.chosen(kind)?;
            (chosen.starts_with("AppX") && self.owner(&chosen).is_none()).then_some((chosen, opener))
        });
        // Before there was more than one, everything in the record went to Notepad.
        let is_given = |class: &String| known.iter().any(|(key, name, _)| name == GIVEN && self.class(key).as_ref() == Some(class));
        let old = known.iter().filter_map(|(key, ..)| Some((self.class(key).filter(|class| !is_given(class))?, &OPENERS[0])));
        let mut all: Vec<(String, &Opener)> = Vec::new();
        for (class, opener) in theirs.chain(given).chain(left).chain(old) {
            if !all.iter().any(|(there, _)| *there == class) {
                all.push((class, opener));
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// The packaged app that a class belongs to.
    fn owner(&self, class: &str) -> Option<String> {
        ["Application", r"Shell\open", r"Shell\Edit"].into_iter().find_map(|part| registry::text(USER, &format!(r"{}\{class}\{part}", self.classes), "AppUserModelID"))
    }

    /// The classes that Windows starts for addresses though their apps are gone, and that of the Store.
    fn classes_of_links(&self, known: &[Line], scope: Scope) -> Vec<(String, &'static str)> {
        let all = || LINKS.iter().flat_map(|links| links.of.iter().copied());
        let given = known.iter().filter(|(_, name, _)| name == GIVEN).filter_map(|(key, _, link)| {
            let link = link.as_deref()?.strip_prefix(GIVEN_LINK)?;
            Some((self.class(key)?, all().find(|known| *known == link)?))
        });
        let is_gone = |class: &String| class.starts_with("AppX") && !self.is_there(class);
        let left = all().filter_map(|link| Some((registry::text(USER, &format!(r"{}\{link}\UserChoice", self.link_choices), "ProgId").filter(is_gone)?, link)));
        let of_store = registry::subkeys(USER, &self.classes).into_iter().filter(|class| class.starts_with("AppX") && self.owner(class).as_deref() == Some(STORE)).map(|class| (class, STORE_LINK));
        let mut all: Vec<(String, &str)> = Vec::new();
        for (class, link) in given.chain(left).chain(of_store) {
            // The app for it may have come back. Then only what is ours in it is still of interest.
            let is_ours = scope == Scope::Ever || self.owner(&class).is_none_or(|owner| owner == STORE);
            if is_ours && !all.iter().any(|(there, _)| *there == class) {
                all.push((class, link));
            }
        }
        all
    }

    fn wanted_links(&self, known: &[Line], scope: Scope) -> Vec<Value> {
        let (mut all, classes) = (Vec::new(), self.classes_of_links(known, scope));
        for links in &LINKS {
            let Some(path) = program(&self.folder, links.program, scope) else { continue };
            let is_wanted = |link: &str| match links.when {
                _ if scope == Scope::Ever => true,
                When::Always => true,
                When::Alone => !(self.is_offered)(link),
                When::OwnDesktop => (self.has_shell)(),
            };
            for link in links.of.iter().copied().filter(|link| is_wanted(link)) {
                let line = format!("\"{path}\"{}", links.words);
                all.push(value(link.into(), "", format!("URL:{}", links.name)));
                all.push(value(link.into(), "URL Protocol", ""));
                let classes = classes.iter().filter(|(_, of)| *of == link).map(|(class, _)| class.as_str());
                all.extend(classes.chain([link]).flat_map(|class| command(format!(r"{class}\shell\open"), line.clone())));
            }
        }
        all
    }

    /// The class of an app that a key belongs to.
    fn class(&self, key: &str) -> Option<String> {
        let class = key.strip_prefix(&self.classes)?.trim_start_matches('\\').split('\\').next()?;
        class.starts_with("AppX").then(|| class.to_string())
    }

    fn wanted(&self, known: &[Line], scope: Scope) -> Vec<Value> {
        let mut classes = self.classes_of_apps(known);
        classes.extend(self.classes_of_player());
        let mut all = wanted(&self.folder, &classes, scope);
        all.extend(self.wanted_links(known, scope));
        for kinds in OPENERS.iter().filter(|opener| program(&self.folder, opener.program, scope).is_some()).flat_map(|opener| opener.kinds) {
            let now = |kind: &str| registry::text(USER, &format!(r"{}\{kind}", self.classes), "").filter(|class| !class.is_empty());
            let is_free = |kind: &&&str| self.is_free(kind) && of_machine(kind).is_none() && now(kind).is_none_or(|class| class == kinds.class);
            all.extend(kinds.of.iter().filter(is_free).map(|kind| value(kind.to_string(), "", kinds.class)));
        }
        all
    }

    /// The classes of the old player for kinds that nothing else opens. They lead to ours themselves, because Windows asks
    /// which one to take when there is a class of ours next to them. Where the user chose the old player, it stays.
    fn classes_of_player(&self) -> Vec<(String, &'static Opener)> {
        let kinds = || OPENERS.iter().flat_map(|opener| opener.all().map(move |kind| (kind, opener)));
        let chosen: Vec<String> = kinds().filter_map(|(kind, _)| self.chosen(kind)).collect();
        let theirs = |(kind, opener)| of_machine(kind).filter(|class| class.starts_with(OLD_PLAYER) && !chosen.contains(class)).map(|class| (class, opener));
        let mut all: Vec<(String, &Opener)> = kinds().filter(|(kind, _)| self.is_free(kind)).filter_map(theirs).collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all.dedup_by(|a, b| a.0 == b.0);
        all
    }

    fn chosen(&self, kind: &str) -> Option<String> {
        registry::text(USER, &format!(r"{}\{kind}\UserChoice", self.choices), "ProgId")
    }

    /// Whether neither the user nor an app from the Store has settled what opens this kind. A choice that is gone does not count.
    fn is_free(&self, kind: &str) -> bool {
        !self.chosen(kind).is_some_and(|class| class.starts_with("AppX") || self.is_there(&class)) && !self.has_app(kind)
    }

    fn is_there(&self, class: &str) -> bool {
        registry::has(USER, &format!(r"{}\{class}", self.classes)) || registry::has(MACHINE, &format!(r"{CLASSES}\{class}"))
    }

    /// Whether an app from the Store opens this kind. With a class of ours next to its own, Windows would ask which one.
    fn has_app(&self, kind: &str) -> bool {
        let offered = registry::values(USER, &format!(r"{}\{kind}\OpenWithProgids", self.classes));
        offered.iter().any(|class| class.starts_with("AppX") && registry::has(USER, &format!(r"{}\{class}", self.classes)))
    }

    fn record(&self) -> PathBuf {
        self.folder.join("claims.txt")
    }

    /// Points Windows to the suite. An update of one of Windows' programs may undo a part of that, so the bar
    /// asks for this again whenever it starts; `new` is for the first time. Returns the files of the suite that are gone.
    fn make(&self, new: bool) -> BTreeSet<String> {
        let Ok(old) = std::fs::read_to_string(self.record()).or_else(|error| if new { Ok(String::new()) } else { Err(error) }) else { return BTreeSet::new() };
        let (mut before, mut changed) = (read(&old), false);
        let of_apps = self.classes_of_apps(&before).into_iter().map(|(class, opener)| (class, opener.program.to_string()));
        let of_links = self.classes_of_links(&before, Scope::Now).into_iter().map(|(class, link)| (class, format!("{GIVEN_LINK}{link}")));
        for (class, to) in of_apps.chain(of_links).collect::<Vec<_>>() {
            let line = (format!(r"{}\{class}", self.classes), GIVEN.to_string(), Some(to));
            if !before.contains(&line) {
                before.push(line);
                changed = true;
            }
        }
        let wanted = self.wanted(&before, Scope::Now);
        changed |= self.give_way(&mut before, &wanted);
        let (has_let_go, gone) = self.let_go(&mut before, &wanted);
        changed |= has_let_go;
        for Value { key, name, text } in wanted {
            let key = format!("{}\\{key}", self.classes);
            let now = registry::string(USER, &key, &name);
            if now.as_ref() == Some(&text) {
                continue;
            }
            before.retain(|(k, n, _)| (k, n) != (&key, &name));
            before.push((key.clone(), name.clone(), now));
            registry::set_text(&key, &name, &text);
            changed = true;
        }
        if changed || new {
            let line = |(key, name, old): &Line| match old {
                Some(old) => format!("{key}\t{name}\t{old}\n"),
                None => format!("{key}\t{name}\n"),
            };
            let _ = std::fs::write(self.record(), before.iter().map(line).collect::<String>());
            tell_windows();
        }
        gone
    }

    /// Gives back addresses that are not wanted any more, and what leads to files of the suite that are gone, and names
    /// those. Windows would not go back to its own: without our library, no program could open or save a file any more.
    fn let_go(&self, before: &mut Vec<Line>, wanted: &[Value]) -> (bool, BTreeSet<String>) {
        let (count, mut gone) = (before.len(), BTreeSet::new());
        for Value { key, name, text } in self.wanted(before, Scope::Ever) {
            if wanted.iter().any(|value| value.key == key && value.name == name) {
                continue;
            }
            let key = format!("{}\\{key}", self.classes);
            let Some(at) = before.iter().position(|(k, n, _)| (k, n) == (&key, &name)) else { continue };
            let (.., old) = before.swap_remove(at);
            if registry::string(USER, &key, &name).as_ref() == Some(&text) {
                give_back(&key, &name, old.as_deref());
            }
            let file = Path::new(text.trim_start_matches('"').split('"').next().unwrap_or_default());
            gone.extend(file.strip_prefix(&self.folder).ok().filter(|_| is_taken(file)).map(|file| file.display().to_string()));
        }
        (before.len() != count, gone)
    }

    /// Gives back the kinds that another program opens by now, or that the user has chosen one for.
    fn give_way(&self, before: &mut Vec<Line>, wanted: &[Value]) -> bool {
        let ours = |class: &str| OPENERS.iter().flat_map(|opener| opener.kinds).any(|kinds| kinds.class == class);
        let count = before.len();
        before.retain(|(key, name, old)| {
            let kind = key.strip_prefix(&self.classes).map_or("", |kind| kind.trim_start_matches('\\'));
            let is_old = kind.starts_with(OLD_PLAYER);
            let can_change = is_old || kind.starts_with('.') && name.is_empty();
            let is_wanted = !can_change || wanted.iter().any(|value| value.key == kind && value.name == *name);
            if !is_wanted && (is_old || registry::string(USER, key, "").is_some_and(|class| ours(&class))) {
                give_back(key, name, old.as_deref());
            }
            is_wanted
        });
        before.len() != count
    }

    /// Gives everything back that is still the way `make` left it, also if the program for it is gone.
    fn withdraw(&self) {
        let before = read(&std::fs::read_to_string(self.record()).unwrap_or_default());
        for Value { key, name, text } in self.wanted(&before, Scope::Ever) {
            let key = format!("{}\\{key}", self.classes);
            let known = before.iter().find(|(k, n, _)| (k, n) == (&key, &name));
            // Windows had the same there already if nothing is written down about it.
            let is_ours = known.is_some() || text.contains(&*self.folder.to_string_lossy());
            if is_ours && registry::string(USER, &key, &name) == Some(text) {
                give_back(&key, &name, known.and_then(|(.., old)| old.as_deref()));
            }
        }
        let _ = std::fs::remove_file(self.record());
        tell_windows();
    }
}

/// What opens a kind for everybody on this PC.
fn of_machine(kind: &str) -> Option<String> {
    registry::text(MACHINE, &format!(r"{CLASSES}\{kind}"), "").filter(|class| !class.is_empty())
}

/// Whether a program that is not ours says that it opens addresses which begin like this.
fn is_offered(link: &str) -> bool {
    if registry::text(MACHINE, &format!(r"{CLASSES}\{link}\shell\open\command"), "").is_some() {
        return true;
    }
    let (mut next, mut count) = ([None], 0);
    unsafe {
        let Ok(all) = SHAssocEnumHandlersForProtocolByApplication::<_, IEnumAssocHandlers>(&HSTRING::from(link)) else { return false };
        while all.Next(&mut next, Some(&mut count)).is_ok() {
            let Some(name) = next[0].take().and_then(|program| program.GetName().ok()) else { return false };
            let is_ours = name.to_string().is_ok_and(|name| name.to_lowercase().ends_with(r"\kfiles.exe"));
            CoTaskMemFree(Some(name.0.cast()));
            if !is_ours {
                return true;
            }
        }
    }
    false
}

fn give_back(key: &str, name: &str, old: Option<&str>) {
    match old {
        Some(old) => registry::set_text(key, name, old),
        None => registry::forget(key, name),
    }
}

/// `--desktop on`: the suite's own desktop, now and after every sign-in.
pub fn take_shell() {
    let Ok(program) = std::env::current_exe() else { return };
    registry::set_text(SIGN_IN, SHELL, &format!("\"{}\" --shell", program.display()));
    show_tray();
    if !crate::host::is_on() {
        crate::autostart::settle();
        if let Some(files) = kit::sibling("kfiles.exe") {
            let _ = std::process::Command::new(files).arg("--learn-desktop").status();
        }
    }
    make(false);
    crate::spawn(&["--shell"]);
    link(true);
}

/// Whether programs that open a page of Windows' own Settings, which need Explorer, get the suite's.
pub fn link(on: bool) {
    if let Some(setup) = kit::sibling("ksetup.exe") {
        let _ = std::process::Command::new(setup).args(["--links", if on { "on" } else { "off" }]).status();
    }
}

/// Whether the user wants the suite's desktop instead of Explorer's.
pub fn has_shell() -> bool {
    registry::string(USER, SIGN_IN, SHELL).is_some_and(|shell| shell.to_lowercase().contains("kshell.exe"))
}

/// Explorer is what starts at the next sign-in. Leaves alone what somebody else put there.
pub fn leave_shell() {
    if has_shell() {
        registry::forget(SIGN_IN, SHELL);
    }
}

/// Settings from before there were icons of programs in the bar get a place for them.
fn show_tray() {
    let settings = kit::settings::Settings::load();
    if ["left", "center", "right"].iter().all(|side| !settings.words(side).contains(&"tray".into())) {
        kit::settings::change("right", &format!("tray {}", settings.text("right")));
    }
}

pub fn make(new: bool) {
    let gone: Vec<String> = Place::usual().make(new).into_iter().collect();
    if !gone.is_empty() {
        let words = format!("{} is gone. Most likely your virus protection took it. Windows' own windows are back in its place.", gone.join(", "));
        let _ = crate::arrivals::tell("lost", "A part of K Suite is missing", &words, "ksuite:about", "K Suite");
    }
}

pub fn withdraw() {
    Place::usual().withdraw();
}

fn read(text: &str) -> Vec<Line> {
    let line = |line: &str| {
        let mut parts = line.split('\t').map(String::from);
        Some((parts.next()?, parts.next()?, parts.next()))
    };
    text.lines().filter_map(line).collect()
}

fn tell_windows() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_is_given_back() {
        let folder = std::env::temp_dir().join(format!("claims {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        ["kfiles.exe", "knote.exe", "kwrite.exe", "kread.exe", "kprint.exe", "kview.exe", "kplay.exe", "kfont.exe", "kpick.dll", "kpick32.dll", "ksettings.exe", "ksnip.exe", "kget.exe"].iter().for_each(|name| std::fs::write(folder.join(name), "").unwrap());
        let root = r"Software\ksuite test".to_string();
        let place = Place { classes: format!(r"{root}\Classes"), choices: format!(r"{root}\Choices"), link_choices: format!(r"{root}\Links"), folder: folder.clone(), is_offered: |link| link == "sms", has_shell: || false };
        let key = |key: &str| format!(r"{}\{key}", place.classes);
        let read = |at: &str, name: &str| registry::string(USER, &key(at), name);
        let theirs = r"AppXtext\Shell\open";
        registry::set_text(&key(theirs), "AppUserModelID", apps::NOTEPAD);
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad.exe");
        registry::set_text(&key(&format!(r"{theirs}\command")), "DelegateExecute", "{1}");
        registry::set_text(&key(r"AppXother\Shell\open"), "AppUserModelID", "Paint");
        registry::set_text(&key(r"Drive\shell\theirs"), "", "Scan");
        registry::set_text(&key(r"AppXphotos\Application"), "AppUserModelID", apps::PHOTOS);
        registry::set_text(&key(r".flac\OpenWithProgids"), "AppXother", "");
        registry::set_text(&key(r".wav\OpenWithProgids"), "AppXremoved", "");
        // An app that is gone, and one that is there but none of Windows'.
        registry::set_text(&format!(r"{}\.gif\UserChoice", place.choices), "ProgId", "AppXgone");
        registry::set_text(&format!(r"{}\.png\UserChoice", place.choices), "ProgId", "AppXother");
        registry::set_text(&format!(r"{}\.mkv\UserChoice", place.choices), "ProgId", "AppXplayer");
        // Links whose app is gone, and the Store, which is there.
        registry::set_text(&format!(r"{}\mailto\UserChoice", place.link_choices), "ProgId", "AppXmail");
        registry::set_text(&format!(r"{}\ms-screenclip\UserChoice", place.link_choices), "ProgId", "AppXsnip");
        registry::set_text(&key(r"AppXstore\Application"), "AppUserModelID", STORE);
        registry::set_text(&key(r"AppXstore\Shell\open\command"), "DelegateExecute", "{2}");

        place.make(false);
        assert_eq!(read(r"Drive\shell", ""), None, "only an installation starts this");
        place.make(true);
        let note = folder.join("knote.exe");
        assert_eq!(read(r"AppXtext\Shell\open\command", ""), Some(format!("\"{}\" \"%1\"", note.display())));
        assert_eq!(read(r"AppXtext\Shell\open\command", "DelegateExecute"), Some(String::new()));
        assert_eq!(read(r"AppXother\Shell\open\command", ""), None);
        let opens = |class: &str, program: &str| read(&format!(r"{class}\Shell\open\command"), "").is_some_and(|line| line.contains(program));
        let shows = |class: &str| opens(class, "kview.exe");
        assert!(shows("AppXphotos") && shows("AppXgone") && shows("ksuite.photo"));
        assert!(opens("AppXplayer", "kplay.exe") && opens("ksuite.film", "kplay.exe") && opens("ksuite.song", "kplay.exe"));
        assert!(read(r"AppXplayer\Shell\Enqueue\command", "").is_some_and(|line| line.contains("--add")));
        assert_eq!((read(".qoi", "").as_deref(), read(".jpg", "")), (Some("ksuite.photo"), None), "only kinds that nothing else opens");
        // Windows' old player may have these already.
        let plays = |kind: &str| of_machine(kind).filter(|class| class.starts_with(OLD_PLAYER)).map_or(read(kind, "").as_deref() == Some("ksuite.song"), |class| opens(&class, "kplay.exe") && read(kind, "").is_none());
        assert_eq!((read(".mkv", ""), read(".flac", "")), (None, None), "somebody chose the first one, and an app opens the other");
        assert!(plays(".wav") && plays(".aiff") && plays(".mid") && plays(".kar"));
        assert!(read(r"ksuite.document\shell\print\command", "").is_some_and(|line| line.ends_with("kwrite.exe\" /p \"%1\"")));
        assert!(opens("chm.file", "kread.exe") && opens("ksuite.mail", "kread.exe") && read(".msg", "").as_deref() == Some("ksuite.mail"));
        assert!(opens("ksuite.document", "kwrite.exe") && opens("rtffile", "kwrite.exe") && read(".docx", "").as_deref() == Some("ksuite.document"));
        assert!(opens("ttffile", "kfont.exe") && opens("CompressedFolder", "kfiles.exe") && read(".ttf", "").is_none());
        assert!(read(r"PFXFile\shell\add\command", "").is_some_and(|line| line.ends_with("ksettings.exe\" certificates \"%1\"")));
        assert_eq!(read(r"Drive\shell", "").as_deref(), Some("kfiles"));
        assert!(read(&format!(r"Wow6432Node\CLSID\{}\InprocServer32", DIALOGS[0]), "").unwrap().ends_with("kpick32.dll"));

        let links = |class: &str| read(&format!(r"{class}\shell\open\command"), "").is_some_and(|line| line.ends_with("kfiles.exe\" --link \"%1\""));
        assert!(links("AppXmail") && links("mailto") && links("tel") && !links("sms"), "another program has the last one");
        assert!(opens("AppXsnip", "ksnip.exe") && opens("ms-screenclip", "ksnip.exe"));
        let store = || read(r"AppXstore\Shell\open\command", "DelegateExecute");
        assert_eq!((store().as_deref(), read("ms-windows-store", "")), (Some("{2}"), None), "Explorer is the desktop");
        let in_other_times = |is_offered, has_shell| Place { classes: place.classes.clone(), choices: place.choices.clone(), link_choices: place.link_choices.clone(), folder: folder.clone(), is_offered, has_shell };
        assert!(in_other_times(|link| link == "mailto", || true).make(false).is_empty());
        assert!(!links("AppXmail") && !links("mailto") && links("sms") && opens("AppXsnip", "ksnip.exe"), "a program for mail has come");
        assert!(opens("AppXstore", "kget.exe") && opens("ms-windows-store", "kget.exe") && store().as_deref() == Some(""));
        place.make(false);
        assert!(links("AppXmail") && !links("sms") && store().as_deref() == Some("{2}") && read(r"AppXstore\Shell\open\command", "").is_none());
        assert!(!read(r"AppXmail\Shell\open\command", "").is_some_and(|line| line.contains("knote.exe")), "the record knows what it is for");
        registry::set_text(&key(r"AppXmail\Application"), "AppUserModelID", "Mail");
        place.make(false);
        assert!(!links("AppXmail") && links("mailto"), "the app has come back");

        // Somebody chooses a program for a kind that had none.
        assert_eq!(read(".md", "").as_deref(), Some("ksuite.text"));
        registry::set_text(&format!(r"{}\.md\UserChoice", place.choices), "ProgId", "Editor.md");
        place.make(false);
        assert_eq!(read(".md", "").as_deref(), Some("ksuite.text"), "that program is not there");
        registry::set_text(&key("Editor.md"), "", "Text");
        place.make(false);
        assert_eq!((read(".md", ""), read(".toml", "").as_deref()), (None, Some("ksuite.text")));
        registry::forget(&key("Editor.md"), "");
        if let Some(class) = of_machine(".mid").filter(|class| class.starts_with(OLD_PLAYER)) {
            registry::set_text(&format!(r"{}\.midi\UserChoice", place.choices), "ProgId", &class);
            place.make(false);
            assert!(!opens(&class, "kplay.exe") && read(".midi", "").is_none(), "that is the old player's");
        }

        // An update of Notepad puts its own command back, in a new version.
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad 2.exe");
        place.make(false);
        assert!(read(r"AppXtext\Shell\open\command", "").unwrap().contains("knote.exe"));

        // Removing Notepad takes its classes along, and the files must not go to some other program then.
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(USER, &windows::core::HSTRING::from(key("AppXtext"))) };
        place.make(false);
        assert!(read(r"AppXtext\Shell\open\command", "").unwrap().contains("knote.exe"));
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(USER, &windows::core::HSTRING::from(key("AppXphotos"))) };
        place.make(false);
        assert!(shows("AppXphotos"), "the record knows whose it was");
        // It writes them anew when it is installed again.
        registry::set_text(&key(theirs), "AppUserModelID", apps::NOTEPAD);
        registry::set_text(&key(&format!(r"{theirs}\command")), "", "Notepad 3.exe");
        registry::set_text(&key(&format!(r"{theirs}\command")), "DelegateExecute", "{1}");

        // Virus protection takes a file, and puts it back.
        let dialog = format!(r"CLSID\{}\InprocServer32", DIALOGS[1]);
        let library = folder.join("kpick.dll");
        std::fs::remove_file(&library).unwrap();
        assert_eq!(place.make(false), BTreeSet::from(["kpick.dll".to_string()]));
        assert_eq!((read(&dialog, ""), read(&dialog, "ThreadingModel")), (None, None));
        assert!(read(&format!(r"Wow6432Node\{dialog}"), "").is_some() && place.make(false).is_empty());
        std::fs::write(&library, "").unwrap();
        assert!(place.make(false).is_empty() && read(&dialog, "").is_some());
        ["kpick.dll", "kfiles.exe", "knote.exe"].iter().for_each(|name| std::fs::remove_file(folder.join(name)).unwrap());

        place.withdraw();
        assert_eq!(read(r"AppXtext\Shell\open\command", "").as_deref(), Some("Notepad 3.exe"));
        assert_eq!(read(r"AppXtext\Shell\open\command", "DelegateExecute").as_deref(), Some("{1}"));
        let mut left = registry::subkeys(USER, &place.classes);
        left.sort();
        assert_eq!(left, [".flac", ".wav", "AppXmail", "AppXother", "AppXstore", "AppXtext", "Drive"]);
        assert_eq!(registry::subkeys(USER, &key(r"Drive\shell")), ["theirs"]);
        let _ = unsafe { windows::Win32::System::Registry::RegDeleteTreeW(USER, &windows::core::HSTRING::from(root)) };
        std::fs::remove_dir_all(folder).unwrap();
    }
}
