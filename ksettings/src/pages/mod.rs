//! The pages, in the order of the sidebar.

mod about;
mod accent;
mod access;
pub mod account;
mod apps;
mod devices;
pub mod display;
pub mod file;
mod gaming;
mod hello;
mod hotspot;
mod look;
mod mouse;
mod nearby;
pub mod network;
pub mod panel;
pub mod notifications;
mod pointers;
mod power;
pub mod printers;
pub mod scanners;
mod privacy;
pub mod saver;
mod snips;
mod sound;
mod storage;
mod suite;
pub mod time;
pub mod tools;
pub mod updates;
mod wallpaper;

use crate::rows::Group;
use crate::Program;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Page {
    Display,
    Sound,
    Notifications,
    Network,
    Devices,
    Look,
    Wallpaper,
    Apps,
    Storage,
    Gaming,
    Power,
    Mouse,
    Time,
    Access,
    Account,
    Privacy,
    Updates,
    Tools,
    About,
    /// What there is to say about files, in a window of their own.
    File,
    Drivers,
    Disks,
    Adapters,
    Sounds,
    System,
    Services,
    Tasks,
    Events,
    Features,
    Variables,
    People,
    Pointers,
    Controllers,
    Plan,
    Effects,
    Secrets,
    Certificates,
    Encryption,
    Shares,
    Plugged,
    Folders,
    Indexing,
    Repairs,
    Backups,
    Pools,
    Protection,
    Registry,
    Rules,
    Policies,
    Lean,
    Leftovers,
    Care,
    Internet,
    Remote,
    Sync,
    Phone,
    Checks,
    Parts,
    Sources,
    Distant,
    Firewall,
    Calibrate,
    Mobile,
    Drawn,
    Themes,
    Speech,
    Touch,
    Speed,
    Delay,
    Panel,
    PanelSafety,
    PanelNetwork,
    PanelHardware,
    PanelPrograms,
    PanelPeople,
    PanelLook,
    PanelClock,
    PanelEase,
    PanelTools,
    PanelOthers,
    PanelAll,
}

/// The program that the pages stand in.
static PROGRAM: AtomicU8 = AtomicU8::new(Program::Settings as u8);

pub fn belong_to(program: Program) {
    PROGRAM.store(program as u8, Relaxed);
}

pub fn is_panel() -> bool {
    PROGRAM.load(Relaxed) == Program::Panel as u8
}

/// Whether the window is about files and has nothing beside its page.
pub fn is_file() -> bool {
    PROGRAM.load(Relaxed) == Program::File as u8
}

/// What the sidebar has: the page, its name and its sign.
pub fn sidebar() -> &'static [(Page, &'static str, &'static str)] {
    match () {
        _ if is_file() => &[],
        _ if is_panel() => &panel::PAGES,
        _ => &PAGES,
    }
}

pub const PAGES: [(Page, &str, &str); 19] = [
    (Page::Display, "Display", "\u{E7F4}"),
    (Page::Sound, "Sound", "\u{E767}"),
    (Page::Notifications, "Notifications", "\u{EA8F}"),
    (Page::Network, "Network", "\u{E774}"),
    (Page::Devices, "Devices", "\u{E702}"),
    (Page::Look, "Look", "\u{E771}"),
    (Page::Wallpaper, "Wallpaper", "\u{E91B}"),
    (Page::Apps, "Apps", "\u{E71D}"),
    (Page::Storage, "Storage", "\u{EDA2}"),
    (Page::Gaming, "Gaming", "\u{E7FC}"),
    (Page::Power, "Power", "\u{E945}"),
    (Page::Mouse, "Mouse & keys", "\u{E962}"),
    (Page::Time, "Time & language", "\u{E823}"),
    (Page::Access, "Accessibility", "\u{E776}"),
    (Page::Account, "Account", "\u{E77B}"),
    (Page::Privacy, "Privacy", "\u{E72E}"),
    (Page::Updates, "Updates", "\u{E895}"),
    (Page::Tools, "Tools", "\u{E90F}"),
    (Page::About, "This PC", "\u{E977}"),
];

/// The pages behind "Tools": what they are called and for, and with which others they stand.
pub const TOOLS: [(Page, &str, &str, &str, &str); 49] = [
    (Page::Drivers, "Devices and drivers", "\u{E950}", "Every part of this PC, and what makes it work", "The PC"),
    (Page::Disks, "Disks", "\u{EDA2}", "Drives, their letters and sizes, checking and formatting", "The PC"),
    (Page::Pools, "Storage pools", "\u{EDA2}", "Several drives as one, or everything kept twice", "The PC"),
    (Page::Distant, "Drives in the network", "\u{E839}", "Drives of another machine that count as drives of this PC", "The PC"),
    (Page::Adapters, "Network adapters and VPN", "\u{E839}", "Cables, Wi-Fi, fixed addresses and VPN connections", "The PC"),
    (Page::Speed, "Network speed", "\u{E774}", "Measure the way to a game, and what slows it down", "The PC"),
    (Page::Mobile, "On the go", "\u{E7F8}", "Brightness, sound and battery close at hand, and a quiet PC for a talk", "The PC"),
    (Page::Calibrate, "Colours of the screen", "\u{E790}", "Set them right by eye", "The PC"),
    (Page::Delay, "Input delay", "\u{E962}", "What lies between your hand and the picture", "The PC"),
    (Page::Sounds, "Sound devices", "\u{E7F5}", "Quality, effects and names of speakers and microphones", "The PC"),
    (Page::Controllers, "Game controllers", "\u{E7FC}", "What sticks and buttons say, and whether they shake", "The PC"),
    (Page::Pointers, "Mouse pointers", "\u{E8B0}", "Sets of pointers, single ones, and their size", "The PC"),
    (Page::Plan, "Power plan in detail", "\u{E945}", "Every setting of the plan, also those that Windows hides", "The PC"),
    (Page::Plugged, "When something is plugged in", "\u{E88E}", "What happens with sticks, cards, discs and phones", "The PC"),
    (Page::Shares, "Shared folders", "\u{E8F7}", "What other PCs in the network can open", "The PC"),
    (Page::Remote, "Other PCs and their programs", "\u{E8AF}", "Work on another PC from here, or run what is on it", "The PC"),
    (Page::Sync, "Files from the network", "\u{E895}", "Folders of other PCs that you also have without them", "The PC"),
    (Page::Phone, "Phone and modem", "\u{E717}", "Where you dial from, and what dials", "The PC"),
    (Page::Touch, "Pen and touch", "\u{EDC6}", "For screens that can be touched", "The PC"),
    (Page::People, "People", "\u{E716}", "Who may use this PC, and what they may do", "The PC"),
    (Page::Care, "Security and maintenance", "\u{EA18}", "Whether everything is all right with this PC", "Safety"),
    (Page::Internet, "Internet options", "\u{E909}", "Encryption, zones and saved files of older programs", "Safety"),
    (Page::Protection, "Virus protection", "\u{EA18}", "What Windows watches, has found, and where to look again", "Safety"),
    (Page::Firewall, "Firewall", "\u{EA18}", "What may come in from the network, and what may go out", "Safety"),
    (Page::Backups, "Backups", "\u{E777}", "Copies of your files on another drive, again and again", "Safety"),
    (Page::Encryption, "Encryption", "\u{E72E}", "Whether a stolen drive can be read", "Safety"),
    (Page::Rules, "Rules", "\u{E72E}", "For passwords and signing in, and what somebody set for the whole PC", "Safety"),
    (Page::Policies, "All rules", "\u{E9F9}", "Everything that Windows and its programs can be told or forbidden", "Safety"),
    (Page::Secrets, "Saved passwords", "\u{E8D7}", "What Windows and programs sign in with by themselves", "Safety"),
    (Page::Certificates, "Certificates", "\u{EB95}", "Whom this PC believes, and what was added to that", "Safety"),
    (Page::Lean, "Keep Windows lean", "\u{EC4A}", "Reports, ads, AI and background extras that nobody asked for", "Windows"),
    (Page::Leftovers, "Leftovers", "\u{E74D}", "What programs have left behind that are not there anymore", "Windows"),
    (Page::Repairs, "Repairs", "\u{E90F}", "No internet, no sound, failing updates or a damaged Windows", "Windows"),
    (Page::System, "System", "\u{E770}", "Page file, crashes, permission, remote desktop and points to go back to", "Windows"),
    (Page::Speech, "Speech", "\u{E720}", "Talk to the PC, and let it read to you", "Windows"),
    (Page::Services, "Services", "\u{E912}", "Programs that Windows runs in the background", "Windows"),
    (Page::Checks, "Driver check", "\u{E9D9}", "Whether drivers are genuine, and which one makes the PC crash", "Windows"),
    (Page::Parts, "Program components", "\u{E7B8}", "Parts of programs that other programs use", "Windows"),
    (Page::Sources, "Data sources", "\u{E968}", "Databases that programs reach by a name", "Windows"),
    (Page::Tasks, "Scheduled tasks", "\u{E823}", "What starts by itself, and when", "Windows"),
    (Page::Features, "Windows features", "\u{E9F5}", "Parts of Windows to switch on and off", "Windows"),
    (Page::Folders, "Files and folders", "\u{E8B7}", "Hidden files, endings of names, and what is remembered", "Windows"),
    (Page::Themes, "Themes", "\u{E793}", "Background, colours, pointers and sounds all at once", "Windows"),
    (Page::Drawn, "Characters of your own", "\u{E70F}", "Draw a letter or a sign that every program can show", "Windows"),
    (Page::Indexing, "Search index", "\u{E721}", "What Windows reads beforehand to find it faster", "Windows"),
    (Page::Registry, "Registry", "\u{E8F1}", "Every setting of Windows and its programs as it is kept", "Windows"),
    (Page::Variables, "Variables", "\u{E943}", "Names and folders that every program can read", "Windows"),
    (Page::Effects, "Visual effects", "\u{E771}", "Shadows and movements of Windows and older programs", "Windows"),
    (Page::Events, "Events", "\u{E7BA}", "Errors and warnings that were written down", "Windows"),
];

/// Single settings for the search: the row's title, other words for it, and its page.
pub const INDEX: &[(&str, &str, Page)] = &[
    ("Resolution", "screen size pixels", Page::Display),
    ("Refresh rate", "hertz hz fps monitor", Page::Display),
    ("Size of text and apps", "scale zoom dpi", Page::Display),
    ("Brightness", "screen dim light", Page::Display),
    ("HDR", "high dynamic range colour", Page::Display),
    ("Night light", "blue light warm evening", Page::Display),
    ("Stands", "arrange screens monitors position second", Page::Display),
    ("Speakers", "output headphones device", Page::Sound),
    ("Volume", "loud output", Page::Sound),
    ("Microphone", "input mic device", Page::Sound),
    ("Microphone volume", "input mic gain", Page::Sound),
    ("During a call, other sounds are", "ducking communications quieter", Page::Sound),
    ("Notifications", "messages toasts banners apps", Page::Notifications),
    ("Do not disturb", "quiet focus assist silence notifications", Page::Notifications),
    ("They stay for", "notification time seconds", Page::Notifications),
    ("Sound with a notification", "ding silent", Page::Notifications),
    ("Mullvad VPN", "tunnel private lock", Page::Network),
    ("Ethernet", "cable internet ip address dns", Page::Network),
    ("Wi-Fi", "wireless internet wlan", Page::Network),
    ("Send everything through a proxy", "proxy server", Page::Network),
    ("Name servers", "dns cloudflare quad9", Page::Network),
    ("Other devices can find this PC", "private public network sharing", Page::Network),
    ("Bluetooth", "wireless headset controller", Page::Devices),
    ("Something new", "add a device pair bluetooth", Page::Devices),
    ("Add a printer", "printers", Page::Devices),
    ("Add a scanner", "scanners scan paper", Page::Devices),
    ("Light or dark mode", "theme black white colours", Page::Look),
    ("Apps", "dark light mode theme", Page::Look),
    ("Windows", "dark light mode theme taskbar", Page::Look),
    ("See-through surfaces", "transparency blur", Page::Look),
    ("Animations", "motion effects", Page::Look),
    ("Highlight colour", "accent color", Page::Look),
    ("Clock", "24 12 hour time", Page::Look),
    ("Alt+Tab", "switcher windows", Page::Look),
    ("Win+Tab", "overview all windows task view", Page::Look),
    ("Hide Windows' taskbar", "bar", Page::Look),
    ("Turn Explorer windows into Files", "folders explorer", Page::Look),
    ("Open these Settings instead of Windows'", "ms-settings original", Page::Look),
    ("Lock screen like your wallpaper", "sign in login password picture background", Page::Look),
    ("Remove Windows' own Settings", "control panel original consoles restore", Page::Look),
    ("Leave out Explorer", "own desktop shell file explorer taskbar tray icons sign-in remove", Page::Look),
    ("Retire Windows' own versions", "remove notepad start task manager search original", Page::Look),
    ("Background", "wallpaper desktop picture", Page::Wallpaper),
    ("Changes by itself", "slideshow slide show background wallpaper shuffle rotate", Page::Wallpaper),
    ("One colour instead", "plain solid background color desktop black", Page::Wallpaper),
    ("Screen saver", "screensaver scr idle lock password", Page::Look),
    ("Background fills the screen by", "wallpaper fit stretch position", Page::Wallpaper),
    ("Your wallpapers", "pictures folder bar gallery", Page::Wallpaper),
    ("Moving wallpaper", "live animated wallpaper engine", Page::Wallpaper),
    ("Add a font", "fonts install", Page::Look),
    ("Your fonts", "fonts installed", Page::Look),
    ("Find more", "store install programs download winget get apps", Page::Apps),
    ("Newer versions", "update programs upgrade winget apps", Page::Apps),
    ("Startup apps", "autostart boot", Page::Apps),
    ("Websites", "default apps browser open with", Page::Apps),
    ("PDF files", "default apps reader open with", Page::Apps),
    ("Pictures", "default apps photos viewer open with", Page::Apps),
    ("Videos", "default apps player open with", Page::Apps),
    ("Temporary files", "free up space clean storage", Page::Storage),
    ("Recycle Bin", "free up space empty trash", Page::Storage),
    ("Deleted files go to the bin first", "recycle nuke on delete at once", Page::Storage),
    ("Room for the bin", "recycle size capacity maximum", Page::Storage),
    ("Leftovers of Windows updates", "free up space clean storage component", Page::Storage),
    ("Clean up when space runs low", "storage sense automatic", Page::Storage),
    ("Game Mode", "fps performance", Page::Gaming),
    ("Record games in the background", "dvr capture clips xbox", Page::Gaming),
    ("Graphics card plans its own work", "hags hardware accelerated gpu scheduling", Page::Gaming),
    ("Changing refresh rate in a window", "vrr g-sync freesync", Page::Gaming),
    ("Add a program", "graphics card per app gpu preference", Page::Gaming),
    ("Power plan", "performance balanced saver", Page::Power),
    ("Turn off the screen", "sleep display timeout", Page::Power),
    ("Go to sleep", "standby timeout", Page::Power),
    ("The power button", "shut down sleep", Page::Power),
    ("Start faster after shutting down", "fast startup boot hybrid", Page::Power),
    ("K Suite's pointers", "cursor mouse arrow theme scheme look", Page::Mouse),
    ("Pointer speed", "mouse sensitivity cursor dpi", Page::Mouse),
    ("Pointer acceleration", "enhance pointer precision mouse", Page::Mouse),
    ("Lines per scroll", "wheel mouse", Page::Mouse),
    ("Main button", "swap left right handed mouse", Page::Mouse),
    ("Repeat delay", "keyboard", Page::Mouse),
    ("Repeat speed", "keyboard rate", Page::Mouse),
    ("Sticky Keys shortcut", "shift five times accessibility", Page::Mouse),
    ("Remember what you copied", "clipboard history win+v", Page::Mouse),
    ("Suggest words while you type", "typing prediction autocomplete", Page::Mouse),
    ("Correct words by itself", "typing autocorrect spelling", Page::Mouse),
    ("Time zone", "clock region", Page::Time),
    ("Set the clock by the internet", "time synchronise ntp", Page::Time),
    ("Date", "format day month", Page::Time),
    ("First day of the week", "calendar monday sunday", Page::Time),
    ("Country", "region location", Page::Time),
    ("Add a keyboard", "language layout input", Page::Time),
    ("Size of text", "larger font accessibility", Page::Access),
    ("Size of the pointer", "cursor larger mouse", Page::Access),
    ("Colours", "colour blind filter greyscale invert", Page::Access),
    ("Strong contrast", "high contrast theme", Page::Access),
    ("Magnifier", "zoom", Page::Access),
    ("Narrator", "screen reader", Page::Access),
    ("Live captions", "subtitles hearing", Page::Access),
    ("Same sound on both ears", "mono audio", Page::Access),
    ("Sticky Keys", "shift ctrl alt", Page::Access),
    ("Keyboard on the screen", "on-screen touch keyboard", Page::Access),
    ("Picture", "account photo avatar", Page::Account),
    ("Change the password", "sign in login", Page::Account),
    ("PIN, fingerprint and face", "windows hello sign in options", Page::Account),
    ("Other people on this PC", "users family accounts", Page::Account),
    ("Camera", "webcam permission", Page::Privacy),
    ("Microphone access", "mic permission", Page::Privacy),
    ("Location", "gps permission", Page::Privacy),
    ("Advertising ID", "ads tracking", Page::Privacy),
    ("Tips and suggestions", "ads recommendations", Page::Privacy),
    ("Remove Windows' extra apps", "debloat bloatware edge xbox onedrive preinstalled uninstall", Page::Apps),
    ("Keep Windows lean", "optimise debloat telemetry tune faster ads clean", Page::Lean),
    ("Reports to Microsoft", "telemetry diagnostic data tracking spying", Page::Lean),
    ("Ads and suggestions", "advertising tips spotlight recommendations", Page::Lean),
    ("Copilot, Recall and other AI", "click to do paint notepad artificial intelligence", Page::Lean),
    ("Work in the background", "services tasks processes", Page::Lean),
    ("Links to phones and other PCs", "phone link cross device resume shared experiences", Page::Lean),
    ("Reports to other makers", "nvidia intel office visual studio telemetry", Page::Lean),
    ("Old parts of Windows", "capabilities optional steps recorder wordpad vbscript media player ise wmic", Page::Lean),
    ("What crashed in the last seven days", "security maintenance action center reliability problems", Page::Care),
    ("Windows looks after itself", "automatic maintenance upkeep schedule", Page::Care),
    ("TLS 1.3", "internet options encryption ssl tls secure protocols", Page::Internet),
    ("TLS 1.2", "internet options encryption ssl tls secure protocols", Page::Internet),
    ("Trusted sites", "internet options zones intranet blocked", Page::Internet),
    ("Saved files, cookies and visited pages", "internet options cache temporary history", Page::Internet),
    ("Work on another PC", "rdp mstsc remote desktop connection remoteapp", Page::Remote),
    ("Add those of a company or school", "remoteapp workspace feed", Page::Remote),
    ("Have files of other PCs also without them", "sync center offline files network", Page::Sync),
    ("You are in", "phone modem dialing area code country", Page::Phone),
    ("Voice", "text to speech read aloud tts", Page::Speech),
    ("Use the PC with your voice", "speech recognition voice access dictation", Page::Speech),
    ("Holding is a right click", "touch pen tablet stylus", Page::Touch),
    ("Leftovers", "leftovers registry cleaner orphaned broken entries startup uninstall", Page::Leftovers),
    ("K Suite", "version new update suite", Page::Updates),
    ("Keep K Suite up to date", "automatic updates suite version", Page::Updates),
    ("Remove K Suite", "uninstall delete suite back to windows", Page::Updates),
    ("Windows Update", "updates patches", Page::Updates),
    ("Pause updates", "stop windows update", Page::Updates),
    ("Drivers too", "windows update drivers", Page::Updates),
    ("Look for new devices", "device manager drivers hardware devmgmt", Page::Drivers),
    ("Take drivers from a folder", "install driver inf device manager", Page::Drivers),
    ("Services", "services.msc background", Page::Services),
    ("Look for drivers that nobody has signed", "sigverif signature verification unsigned driver", Page::Checks),
    ("Test drivers that are not from Microsoft", "verifier driver blue screen bsod crash", Page::Checks),
    ("Packages", "component services com+ dcom dcomcnfg comexp", Page::Parts),
    ("Kind of database", "odbc odbcad32 data source dsn sql access", Page::Sources),
    ("Use drives of other machines", "iscsi initiator iscsicpl san nas target", Page::Distant),
    ("A stick for the day when nothing starts", "recovery drive usb repair stick recoverydrive rescue boot", Page::Repairs),
    ("Programs cannot read what is in this PC", "wmi winmgmt repository wmimgmt", Page::Repairs),
    ("Letters on a flat screen", "cleartype cttune font smoothing blurry text", Page::Effects),
    ("Keep the PC awake for a talk", "presentation settings mode caffeine awake sleep mobility center mblctr", Page::Mobile),
    ("Middle tones", "calibrate display colour color calibration gamma dccw", Page::Calibrate),
    ("Keep a program away from the network", "firewall block program app internet outbound rule wf.msc", Page::Firewall),
    ("Let others reach a program", "firewall allow app through host server inbound", Page::Firewall),
    ("Open a port", "firewall port forward server minecraft tcp udp inbound", Page::Firewall),
    ("Rules", "firewall advanced security inbound outbound rules wf.msc", Page::Firewall),
    ("Encrypt a folder", "efs encrypting file system cipher secret hide files", Page::Encryption),
    ("Keep a copy of the key", "efs rekeywiz certificate encrypted files backup", Page::Encryption),
    ("Keep what you have now", "save theme look personalization", Page::Themes),
    ("Open a theme", "deskthemepack themepack .theme file personalization", Page::Themes),
    ("Draw one", "private character editor eudcedit own letter symbol font signature", Page::Drawn),
    ("Make one from a picture", "private character editor eudcedit logo signature font", Page::Drawn),
    ("Scheduled tasks", "task scheduler taskschd", Page::Tasks),
    ("Disks", "disk management diskmgmt format partition letter size volume drive usb stick", Page::Disks),
    ("Network adapters and VPN", "ncpa.cpl network connections adapter ethernet fixed ip address", Page::Adapters),
    ("A new VPN connection", "vpn l2tp ikev2 sstp company tunnel", Page::Adapters),
    ("Sound devices", "mmsys.cpl playback recording quality format enhancements exclusive boost balance listen microphone", Page::Sounds),
    ("Your screens show", "duplicate extend second screen only projector win+p displayswitch", Page::Display),
    ("Turned", "rotate orientation portrait landscape", Page::Display),
    ("Colour profile", "icc icm color management colorcpl", Page::Display),
    ("Edges of letters", "cleartype font smoothing text tuner", Page::Display),
    ("The processor works for", "performance options foreground background priority system properties sysdm", Page::System),
    ("Memory on the drive", "page file virtual memory swap paging", Page::System),
    ("Start again by itself", "crash blue screen bsod restart", Page::System),
    ("Keep for finding out why", "crash dump minidump", Page::System),
    ("Ask before Windows is changed", "uac user account control permission administrator", Page::System),
    ("Use this PC from another one", "remote desktop rdp", Page::System),
    ("Let somebody help you", "remote assistance quick assist support", Page::System),
    ("Allow Windows' own Remote Assistance", "msra invitation", Page::System),
    ("Help somebody on their PC", "remote assistance quick assist support", Page::Remote),
    ("Send files to a phone", "share nearby airdrop phone link qr photos transfer", Page::Devices),
    ("Write with your voice", "dictation voice typing speech recognition microphone", Page::Speech),
    ("Keep them", "system restore point protection rstrui", Page::System),
    ("Start safely", "safe mode msconfig boot", Page::System),
    ("Sounds", "sound scheme windows beep start", Page::Sounds),
    ("Events", "event viewer eventvwr errors warnings log crash", Page::Events),
    ("Windows features", "optional features turn on off hyper-v telnet net framework", Page::Features),
    ("Variables", "environment variables path system properties", Page::Variables),
    ("Game controllers", "joy.cpl joystick gamepad xbox wheel test rumble", Page::Controllers),
    ("Mouse pointers", "cursor main.cpl scheme trail size", Page::Pointers),
    ("Network speed", "tcp optimizer ping lag latency bufferbloat jitter internet faster", Page::Speed),
    ("Measure the way to the internet", "speed test ping bufferbloat packet loss jitter", Page::Speed),
    ("Send small packets at once", "nagle tcpnodelay tcpackfrequency delayed ack", Page::Speed),
    ("Hand on packets one by one", "rsc receive segment coalescing", Page::Speed),
    ("No brake while sound plays", "networkthrottlingindex mmcss", Page::Speed),
    ("Downloads speed up", "autotuning receive window tcp", Page::Speed),
    ("Do not look for other networks during a game", "wifi background scan streaming mode roaming ping spikes", Page::Speed),
    ("Wi-Fi at full power", "wireless power saving", Page::Speed),
    ("Input delay", "input lag latency mouse response reflex", Page::Delay),
    ("How often the mouse reports", "polling rate hz 1000 8000", Page::Delay),
    ("Fewer mouse reports for programs behind the game", "raw mouse throttle polling", Page::Delay),
    ("USB never sleeps", "selective suspend", Page::Delay),
    ("Graphics card and drives never sleep", "pci express aspm link state", Page::Delay),
    ("Every core stays awake", "core parking processor", Page::Delay),
    ("One exact timer for every program", "timer resolution globaltimerresolutionrequests", Page::Delay),
    ("Look for hiccups", "latencymon dpc isr latency stutter", Page::Delay),
    ("Power plan in detail", "powercfg.cpl advanced processor usb pci sleep core parking", Page::Plan),
    ("Saved passwords", "credential manager credentials network server sign in", Page::Secrets),
    ("Certificates", "certmgr.msc root trusted authority pfx cer", Page::Certificates),
    ("Encryption", "bitlocker device encryption encrypt drive recovery key password lock tpm.msc", Page::Encryption),
    ("A chip that keeps keys", "tpm trusted platform module security processor", Page::Encryption),
    ("Starts only what is signed", "secure boot uefi bios", Page::Encryption),
    ("Shared folders", "fsmgmt.msc share network smb file sharing nas lan", Page::Shares),
    ("When something is plugged in", "autoplay usb stick sd card cd dvd phone camera", Page::Plugged),
    ("Files and folders", "folder options explorer options hidden files file extensions", Page::Folders),
    ("Show hidden files", "invisible hidden appdata dot", Page::Folders),
    ("Show the endings of names", "file extensions ending type exe txt", Page::Folders),
    ("Search index", "indexing options windows search wsearch", Page::Indexing),
    ("Repairs", "troubleshoot troubleshooter fix problem broken msdt", Page::Repairs),
    ("The internet does not work", "no internet network reset dns ip renew offline wifi", Page::Repairs),
    ("There is no sound", "audio broken silent speakers fix", Page::Repairs),
    ("Updates fail again and again", "windows update error stuck download", Page::Repairs),
    ("Windows itself is damaged", "sfc scannow dism restorehealth corrupt system files", Page::Repairs),
    ("The PC crashes for no reason", "memory diagnostic mdsched ram test blue screen bsod", Page::Repairs),
    ("Virus protection", "windows defender security antivirus malware scan firewall threats quarantine", Page::Protection),
    ("Storage pools", "storage spaces raid mirror parity several drives one", Page::Pools),
    ("Registry", "regedit registry editor hkey hklm hkcu reg file", Page::Registry),
    ("Rules", "secpol local security policy managed by your organization", Page::Rules),
    ("All rules", "group policy gpedit local policies administrative templates admx rsop", Page::Policies),
    ("A password needs at least", "password length complexity age lockout policy", Page::Rules),
    ("Backups", "file history backup copies restore versions old", Page::Backups),
    ("Visual effects", "performance options animations shadows smooth fonts", Page::Effects),
    ("More clocks", "time zone world additional other", Page::Time),
    ("People", "netplwiz users accounts lusrmgr administrator family add remove", Page::People),
    ("Name", "computer rename", Page::About),
    ("Version", "windows build 11", Page::About),
    ("Graphics", "gpu card", Page::About),
    ("Memory", "ram", Page::About),
    ("Restart into the repair tools", "recovery safe mode bios uefi advanced startup", Page::About),
    ("Install Windows anew", "reset recovery factory", Page::About),
    ("Developer mode", "programmers sideload", Page::About),
];

impl Page {
    /// A page by its name or by the address of Windows' own, as on the command line.
    pub fn named(name: &str) -> Option<Self> {
        let name = kit::pages::own(name).unwrap_or(name);
        Self::all().find(|page| page.is(name))
    }

    pub fn is(self, name: &str) -> bool {
        format!("{self:?}").eq_ignore_ascii_case(name)
    }

    /// Every page that this program can show.
    pub fn all() -> impl Iterator<Item = Self> {
        let own = is_panel().then_some(&panel::PAGES).into_iter().flatten().map(|(page, ..)| *page);
        own.chain(PAGES.iter().map(|(page, ..)| *page)).chain(TOOLS.iter().map(|(page, ..)| *page))
    }

    /// The page that this one is behind.
    pub fn above(self) -> Option<Self> {
        if is_panel() {
            return panel::above(self).or(Some(Self::Panel)).filter(|_| !panel::PAGES.iter().any(|(page, ..)| *page == self));
        }
        TOOLS.iter().any(|(page, ..)| *page == self).then_some(Self::Tools)
    }

    /// Thousandths of a second until its values are old. None where they stay as they are.
    pub fn rests(self) -> Option<u32> {
        match self {
            Self::Controllers => Some(50),
            Self::Encryption | Self::Indexing => Some(1500),
            Self::Pools => Some(3000),
            // Paint may have saved a drawing meanwhile.
            Self::Drawn => Some(2000),
            Self::Speed | Self::Delay => tools::is_measuring().then_some(400),
            Self::File => file::is_busy().then_some(400),
            _ => None,
        }
    }

    /// What it is called, and its sign.
    pub fn looks(self) -> (&'static str, &'static str) {
        let own = PAGES.iter().map(|(page, name, glyph)| (*page, *name, *glyph));
        let tools = TOOLS.iter().map(|(page, name, glyph, ..)| (*page, *name, *glyph));
        own.chain(tools).chain(panel::PAGES).chain([(Self::File, "Properties", "\u{E946}")]).find(|(page, ..)| *page == self).map_or(("", ""), |(_, name, glyph)| (name, glyph))
    }

    /// Asks Windows how everything on the page is set. Can take a while.
    pub fn read(self) -> Vec<Group> {
        let mut groups = match self {
            Page::Display => display::read(),
            Page::File => file::read(),
            Page::Sound => sound::read(),
            Page::Notifications => notifications::read(),
            Page::Network => network::read(),
            Page::Devices => devices::read(),
            Page::Look => look::read(),
            Page::Wallpaper => wallpaper::read(),
            Page::Apps => apps::read(),
            Page::Storage => storage::read(),
            Page::Gaming => gaming::read(),
            Page::Power => power::read(),
            Page::Mouse => mouse::read(),
            Page::Time => time::read(),
            Page::Access => access::read(),
            Page::Account => account::read(),
            Page::Privacy => privacy::read(),
            Page::Updates => updates::read(),
            Page::Tools => tools::read(),
            Page::About => about::read(),
            panel if panel::PAGES.iter().any(|(page, ..)| *page == panel) => panel::read(panel),
            tool => tools::read_one(tool),
        };
        groups.retain(|group| !group.rows.is_empty());
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rows::Control;

    #[test]
    fn every_linked_page_exists() {
        for page in &kit::pages::PAGES {
            assert!(page.own.is_empty() || Page::named(page.own).is_some(), "{} leads to nothing", page.name);
        }
        for (own, _) in kit::pages::OTHERS {
            assert!(Page::named(own).is_some(), "{own}");
        }
        assert_eq!(Page::named("ms-settings:signinoptions"), Some(Page::Account));
        assert_eq!(Page::named("about"), Some(Page::About));
        assert_eq!(Page::named("nothing"), None);
    }

    /// `cargo test -p ksettings what_the_pages_say -- --ignored --nocapture`: only reads.
    #[test]
    #[ignore]
    fn what_the_pages_say() {
        crate::worker::prepare();
        for page in Page::all() {
            let (title, _) = page.looks();
            let start = std::time::Instant::now();
            let groups = page.read();
            println!("\n== {title}, {:.0} ms", start.elapsed().as_secs_f64() * 1000.0);
            for group in &groups {
                println!("- {}", group.title);
                for row in group.rows.iter().take(9) {
                    let control = match &row.control {
                        Control::Value(value) | Control::Meter(_, value) => value.clone(),
                        Control::Switch(on) => format!("on: {on}"),
                        Control::Level(at, shown) => shown(*at),
                        Control::Pick { options, chosen } => format!("{} of {options:?}", options[*chosen]),
                        Control::Colours { chosen, .. } => format!("colour {chosen}"),
                        Control::Button(label) | Control::Careful(label) => format!("[{label}]"),
                        Control::Field { text, hint, .. } => format!("({text}) {hint}"),
                        Control::Ways(ways) => ways.join(", "),
                        Control::Link | Control::Fold(_) => ">".into(),
                        Control::Chart(chart) => format!("{chart:?}"),
                    };
                    println!("    {} | {} | {control}", row.title, row.note);
                }
            }
            for (name, ..) in INDEX.iter().filter(|entry| entry.2 == page) {
                if !groups.iter().flat_map(|group| &group.rows).any(|row| row.title == *name) {
                    println!("    (not on this PC: {name})");
                }
            }
        }
    }
}
