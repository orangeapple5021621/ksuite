//! The items of the Control Panel, by what they are for. Start finds them, too.

use crate::art::Art;

/// Where an item leads.
#[derive(Clone, Copy)]
pub enum To {
    /// A page of Settings, and the row on it that lights up.
    Page(&'static str, &'static str),
    /// A program of the suite or of Windows, and what it is told.
    Program(&'static str, &'static str),
}

pub struct Item {
    pub name: &'static str,
    /// Its sign in Windows' icon font, for a Windows without the picture.
    pub glyph: &'static str,
    pub art: Art,
    pub about: &'static str,
    /// Other words that people look for.
    pub words: &'static str,
    pub to: To,
}

pub struct Kind {
    pub page: &'static str,
    pub art: Art,
    pub items: &'static [Item],
}

const fn item(name: &'static str, glyph: &'static str, art: Art, about: &'static str, words: &'static str, page: &'static str, row: &'static str) -> Item {
    Item { name, glyph, art, about, words, to: To::Page(page, row) }
}

const fn program(name: &'static str, glyph: &'static str, art: Art, about: &'static str, words: &'static str, file: &'static str, told: &'static str) -> Item {
    Item { name, glyph, art, about, words, to: To::Program(file, told) }
}

/// The first few of each kind are what people come for most.
pub const KINDS: [Kind; 9] = [
    Kind { page: "panelsafety", art: ("imageres.dll", 106), items: &[
        item("Security and Maintenance", "\u{EA18}", ("ActionCenterCPL.dll", 1), "Whether everything is all right with this PC", "action center problems reliability health", "care", ""),
        item("System", "\u{E770}", ("imageres.dll", 149), "Name, processor, memory and version", "about computer name ram cpu specs", "about", ""),
        item("Windows Update", "\u{E895}", ("shell32.dll", 16739), "Updates of Windows and of K Suite", "patches", "updates", ""),
        item("Windows Defender Firewall", "\u{EA18}", ("FirewallControlPanel.dll", 1), "What may come in from the network", "firewall.cpl wf.msc advanced security block port rules", "firewall", ""),
        item("Virus protection", "\u{EA18}", ("imageres.dll", 78), "What Windows watches and has found", "defender antivirus malware scan", "protection", ""),
        item("Power Options", "\u{E945}", ("powercpl.dll", 1), "Plans, sleep and what the power button does", "powercfg.cpl battery energy", "power", "Power plan"),
        item("File History", "\u{E81C}", ("shell32.dll", 16741), "Copies of your files, again and again", "backup versions", "backups", ""),
        item("Backup and Restore", "\u{E777}", ("sdcpl.dll", 1), "Bring back files from their copies", "sdclt windows 7", "backups", "Bring a file back"),
        item("BitLocker Drive Encryption", "\u{E72E}", ("fvecpl.dll", 1), "Whether a stolen drive can be read", "encrypt recovery key tpm", "encryption", ""),
        item("Storage Spaces", "\u{EDA2}", ("SpaceControl.dll", 1), "Several drives as one", "pool raid mirror parity", "pools", ""),
        item("Recovery", "\u{E777}", ("imageres.dll", 1022), "Repair tools, or Windows anew", "reset factory boot", "about", "Restart into the repair tools"),
        item("Troubleshooting", "\u{E90F}", ("DiagCpl.dll", 1), "No internet, no sound, failing updates", "fix repair msdt problems", "repairs", ""),
        item("System Protection", "\u{E81C}", ("imageres.dll", 147), "Points to go back to", "restore point rstrui", "system", "Keep them"),
        item("User Account Control", "\u{E7EF}", ("imageres.dll", 1028), "When Windows asks for permission", "uac administrator", "system", "Ask before Windows is changed"),
    ] },
    Kind { page: "panelnetwork", art: ("imageres.dll", 25), items: &[
        item("Network and Sharing Center", "\u{E774}", ("netcenter.dll", 1), "Wi-Fi, cable, name servers and proxy", "internet lan wlan dns ethernet", "network", ""),
        item("Internet Options", "\u{E909}", ("shell32.dll", 14), "Encryption, zones and saved files", "inetcpl.cpl tls ssl cookies cache trusted sites internet explorer", "internet", ""),
        item("Network Connections", "\u{E839}", ("shell32.dll", 19), "Every adapter, fixed addresses and VPN", "ncpa.cpl adapter ip address", "adapters", ""),
        item("Network Speed", "\u{E774}", ("wdc.dll", 108), "Measure the way to a game, and what slows it down", "tcp optimizer ping lag latency bufferbloat nagle wifi", "speed", ""),
        item("Shared Folders", "\u{E8F7}", ("imageres.dll", 178), "What other PCs can open", "fsmgmt smb homegroup file sharing", "shares", ""),
        item("iSCSI Initiator", "\u{E839}", ("iscsicpl.dll", 1), "Drives of another machine", "iscsicpl san nas target", "distant", ""),
        item("RemoteApp and Desktop Connections", "\u{E8AF}", ("tsworkspace.dll", 300), "Other PCs, and programs that run on them", "rdp mstsc remote desktop workspace", "remote", ""),
        item("Sync Center", "\u{E895}", ("SyncCenter.dll", 1000), "Files from the network that you also have without it", "offline files csc", "sync", ""),
        item("Remote Desktop", "\u{E8AF}", ("mstscax.dll", 13400), "Use this PC from another one", "rdp remote assistance", "system", "Use this PC from another one"),
    ] },
    Kind { page: "panelhardware", art: ("imageres.dll", 76), items: &[
        item("Devices and Printers", "\u{E749}", ("DeviceCenter.dll", 1), "Bluetooth, printers and what is plugged in", "scanner bluetooth headset", "devices", ""),
        item("Sound", "\u{E767}", ("mmres.dll", 3004), "Speakers, microphones and Windows' sounds", "mmsys.cpl audio playback recording", "sounds", ""),
        item("Device Manager", "\u{E950}", ("devmgr.dll", 201), "Every part of this PC and its driver", "devmgmt.msc drivers hardware", "drivers", ""),
        item("Mouse", "\u{E962}", ("ddores.dll", 2212), "Speed, wheel and buttons", "main.cpl touchpad sensitivity", "mouse", "Pointer speed"),
        item("Keyboard", "\u{E765}", ("ddores.dll", 2210), "How fast a held key repeats", "main.cpl repeat rate typing", "mouse", "Repeat delay"),
        item("Input Delay", "\u{E962}", ("ddores.dll", 2201), "What lies between your hand and the picture", "input lag latency polling rate timer resolution", "delay", ""),
        item("Display", "\u{E7F4}", ("Display.dll", 1), "Resolution, refresh rate and size", "desk.cpl screen monitor hertz hz scale", "display", ""),
        item("Color Management", "\u{E790}", ("DiagCpl.dll", 508), "Colour profiles of your screens", "colorcpl icc icm calibrate", "display", "Colour profile"),
        item("Display Color Calibration", "\u{E790}", ("dccw.exe", 100), "Set the colours of a screen right by eye", "dccw gamma calibrate", "calibrate", ""),
        item("Mobility Center", "\u{E7F8}", ("ddores.dll", 2068), "Brightness, sound and battery close at hand", "mblctr laptop battery", "mobile", ""),
        item("Presentation Settings", "\u{E786}", ("ddores.dll", 2107), "Stays awake and quiet during a talk", "presentation mode awake", "mobile", "Keep the PC awake for a talk"),
        item("AutoPlay", "\u{E88E}", ("autoplay.dll", 1), "What happens when something is plugged in", "usb stick sd card dvd", "plugged", ""),
        item("Game Controllers", "\u{E7FC}", ("ddores.dll", 2207), "Test sticks, buttons and shaking", "joy.cpl gamepad xbox joystick wheel", "controllers", ""),
        item("Mouse Pointers", "\u{E8B0}", ("main.cpl", 104), "How the pointer looks", "cursor scheme", "pointers", ""),
        item("Volume Mixer", "\u{E9E9}", ("mmres.dll", 3010), "How loud each program is", "sndvol", "sound", ""),
        item("Phone and Modem", "\u{E717}", ("shell32.dll", 1011), "Where you dial from, and modems", "telephon.cpl area code dialing fax", "phone", ""),
        item("Pen and Touch", "\u{EDC6}", ("ddores.dll", 2202), "For screens that can be touched", "tablet pc settings stylus handedness", "touch", ""),
    ] },
    Kind { page: "panelprograms", art: ("imageres.dll", 87), items: &[
        item("Programs and Features", "\u{E74C}", ("imageres.dll", 87), "Everything installed, and removing it", "appwiz.cpl uninstall apps add remove", "apps", ""),
        item("Default Programs", "\u{E8FB}", ("imageres.dll", 24), "What opens sites, pictures and videos", "open with browser file types association", "apps", "Websites"),
        item("Windows Features", "\u{E9F5}", ("shell32.dll", 278), "Parts of Windows to switch on and off", "optionalfeatures hyper-v net framework", "features", ""),
        program("Startup Programs", "\u{E768}", ("imageres.dll", 5362), "What starts together with Windows", "autostart boot msconfig", "ktask.exe", "startup"),
    ] },
    Kind { page: "panelpeople", art: ("imageres.dll", 79), items: &[
        item("User Accounts", "\u{E77B}", ("usercpl.dll", 1), "Your name, picture and password", "nusrmgr.cpl sign in pin hello", "account", ""),
        item("Other People", "\u{E716}", ("imageres.dll", 79), "Who may use this PC, and what they may do", "netplwiz lusrmgr family administrator add account", "people", ""),
        item("Credential Manager", "\u{E8D7}", ("Vault.dll", 1), "Passwords that Windows keeps", "saved passwords vault network", "secrets", ""),
        item("Encrypted Files", "\u{E72E}", ("imageres.dll", 59), "Folders that only you can open, and their key", "rekeywiz efs encrypting file system cipher", "encryption", "Encrypt a folder"),
        item("Certificates", "\u{EB95}", ("certmgr.dll", 218), "Whom this PC believes", "certmgr.msc root authority", "certificates", ""),
    ] },
    Kind { page: "panellook", art: ("imageres.dll", 197), items: &[
        item("Personalization", "\u{E771}", ("imageres.dll", 197), "Light, dark and the highlight colour", "theme colours dark mode accent", "look", ""),
        item("Desktop Background", "\u{E91B}", ("imageres.dll", 1003), "Your wallpaper, also a moving one", "wallpaper picture", "wallpaper", ""),
        item("Taskbar and Navigation", "\u{E90E}", ("imageres.dll", 80), "The bar, Alt+Tab and the overview", "start menu tray", "look", "Everything about the bar"),
        item("File Explorer Options", "\u{E8B7}", ("imageres.dll", 166), "Hidden files and endings of names", "folder options extensions", "folders", ""),
        item("Fonts", "\u{E8D2}", ("imageres.dll", 77), "Add one, and see all of them", "typeface letters", "look", "Your fonts"),
        item("Private Character Editor", "\u{E70F}", ("imageres.dll", 5306), "Draw a letter of your own", "eudcedit symbol signature font", "drawn", ""),
        item("Visual Effects", "\u{E768}", ("imageres.dll", 1021), "Shadows and movements", "performance options animations", "effects", ""),
        item("ClearType Text", "\u{E8D2}", ("imageres.dll", 124), "How sharp letters are", "cttune font smoothing blurry", "effects", "Letters on a flat screen"),
    ] },
    Kind { page: "panelclock", art: ("imageres.dll", 144), items: &[
        item("Date and Time", "\u{E823}", ("timedate.cpl", 50), "Set the clock and the time zone", "timedate.cpl", "time", "Time zone"),
        item("Region", "\u{E909}", ("imageres.dll", 144), "How dates and numbers are written", "intl.cpl format country location", "time", "Country"),
        item("Language and Keyboards", "\u{F2B7}", ("input.dll", 200), "Which layouts you type with", "input layout", "time", "Add a keyboard"),
    ] },
    Kind { page: "panelease", art: ("imageres.dll", 86), items: &[
        item("Ease of Access Center", "\u{E776}", ("imageres.dll", 86), "Larger, clearer or without a mouse", "accessibility contrast magnifier narrator", "access", ""),
        item("Speech Recognition", "\u{E720}", ("ddores.dll", 2014), "Talk to the PC, and let it read to you", "voice dictation text to speech tts", "speech", ""),
        item("Sticky Keys", "\u{E752}", ("imageres.dll", 182), "Press keys one after the other", "filter toggle shift", "access", "Sticky Keys"),
    ] },
    Kind { page: "paneltools", art: ("imageres.dll", 114), items: &[
        item("Services", "\u{E912}", ("filemgmt.dll", 236), "What runs in the background", "services.msc", "services", ""),
        item("Task Scheduler", "\u{E823}", ("miguiresource.dll", 600), "What starts by itself, and when", "taskschd.msc", "tasks", ""),
        item("Event Viewer", "\u{E7BA}", ("miguiresource.dll", 500), "Errors and warnings", "eventvwr log crash", "events", ""),
        item("Component Services", "\u{E7B8}", ("comres.dll", 1), "Parts of programs that other programs use", "dcomcnfg comexp com+ dcom", "parts", ""),
        item("ODBC Data Sources", "\u{E968}", ("odbcint.dll", 1439), "Databases that programs reach by a name", "odbcad32 dsn sql", "sources", ""),
        item("Driver Verifier", "\u{E9D9}", ("setupapi.dll", 1), "Whether drivers are genuine, and which one crashes", "verifier sigverif signature blue screen", "checks", ""),
        item("Recovery Drive", "\u{E88E}", ("ddores.dll", 2389), "A stick for the day when nothing starts", "recoverydrive usb rescue boot repair", "repairs", "A stick for the day when nothing starts"),
        item("Disk Management", "\u{EDA2}", ("dmdskres.dll", 344), "Drives, letters, checking and formatting", "diskmgmt.msc partition defragment optimize dfrgui chkdsk", "disks", ""),
        item("Disk Cleanup", "\u{E74D}", ("imageres.dll", 54), "Free up space", "cleanmgr temporary files storage", "storage", ""),
        item("Registry Editor", "\u{E8F1}", ("regedit.exe", 100), "Every setting as it is kept", "regedit", "registry", ""),
        item("Local Group Policy", "\u{E9F9}", ("gpedit.dll", 1), "Everything Windows can be told", "gpedit.msc policies", "policies", ""),
        item("Local Security Policy", "\u{E72E}", ("wsecedit.dll", 199), "Rules for passwords and signing in", "secpol.msc lockout", "rules", ""),
        item("System Configuration", "\u{E713}", ("shell32.dll", 16826), "Start safely, crashes and page file", "msconfig safe boot virtual memory", "system", ""),
        program("Task Manager", "\u{E9D9}", ("imageres.dll", 150), "What runs, and how much it takes", "performance monitor resource resmon perfmon cpu", "ktask.exe", ""),
        item("Environment Variables", "\u{E943}", ("imageres.dll", 67), "Names every program can read", "path variable", "variables", ""),
        item("Power Plan in Detail", "\u{E945}", ("powercpl.dll", 507), "Every setting of a plan", "powercfg advanced", "plan", ""),
        item("Indexing Options", "\u{E721}", ("srchadmin.dll", 201), "What the search reads beforehand", "windows search index", "indexing", ""),
        item("Memory Diagnostic", "\u{E964}", ("imageres.dll", 34), "Test the memory at the next start", "mdsched ram", "repairs", "The PC crashes for no reason"),
        item("Leftovers", "\u{E74D}", ("shell32.dll", 16777), "What removed programs left behind", "registry cleaner orphan", "leftovers", ""),
        item("Keep Windows Lean", "\u{EC4A}", ("imageres.dll", 175), "Reports, ads and background extras", "debloat telemetry privacy", "lean", ""),
        program("Character Map", "\u{E8C1}", ("fontext.dll", 411), "Letters and signs to copy", "charmap symbols", "kshell.exe", "--insert symbols"),
        program("Terminal", "\u{E756}", ("imageres.dll", 5323), "A line for commands", "cmd powershell prompt", "kterm.exe", ""),
    ] },
];

pub fn items() -> impl Iterator<Item = &'static Item> {
    KINDS.iter().flat_map(|kind| kind.items)
}
