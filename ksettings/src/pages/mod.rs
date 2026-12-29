//! The pages, in the order of the sidebar.

mod about;
mod access;
pub mod account;
mod apps;
mod devices;
pub mod display;
mod gaming;
mod look;
mod mouse;
pub mod network;
pub mod notifications;
mod power;
mod privacy;
mod sound;
mod storage;
mod suite;
pub mod time;
pub mod tools;
pub mod updates;
mod wallpaper;

use crate::rows::Group;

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
    Drivers,
    Services,
    Tasks,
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
pub const TOOLS: [(Page, &str, &str, &str, &str); 3] = [
    (Page::Drivers, "Devices and drivers", "\u{E950}", "Every part of this PC, and what makes it work", "The PC"),
    (Page::Services, "Services", "\u{E912}", "Programs that Windows runs in the background", "What runs"),
    (Page::Tasks, "Scheduled tasks", "\u{E823}", "What starts by itself, and when", "What runs"),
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
    ("Add a printer", "printers scanner", Page::Devices),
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
    ("Retire Windows' own versions", "remove notepad start task manager search original", Page::Look),
    ("Background", "wallpaper desktop picture", Page::Wallpaper),
    ("Background fills the screen by", "wallpaper fit stretch position", Page::Wallpaper),
    ("Your wallpapers", "pictures folder bar gallery", Page::Wallpaper),
    ("Moving wallpaper", "live animated wallpaper engine", Page::Wallpaper),
    ("Add a font", "fonts install", Page::Look),
    ("Your fonts", "fonts installed", Page::Look),
    ("Startup apps", "autostart boot", Page::Apps),
    ("Websites", "default apps browser open with", Page::Apps),
    ("PDF files", "default apps reader open with", Page::Apps),
    ("Pictures", "default apps photos viewer open with", Page::Apps),
    ("Videos", "default apps player open with", Page::Apps),
    ("Temporary files", "free up space clean storage", Page::Storage),
    ("Recycle Bin", "free up space empty trash", Page::Storage),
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
    ("Keep Windows lean", "optimise debloat telemetry registry tune faster ads", Page::Privacy),
    ("K Suite", "version new update suite", Page::Updates),
    ("Keep K Suite up to date", "automatic updates suite version", Page::Updates),
    ("Windows Update", "updates patches", Page::Updates),
    ("Pause updates", "stop windows update", Page::Updates),
    ("Drivers too", "windows update drivers", Page::Updates),
    ("Look for new devices", "device manager drivers hardware devmgmt", Page::Drivers),
    ("Take drivers from a folder", "install driver inf device manager", Page::Drivers),
    ("Services", "services.msc background", Page::Services),
    ("Scheduled tasks", "task scheduler taskschd", Page::Tasks),
    ("Name", "computer rename", Page::About),
    ("Version", "windows build 11", Page::About),
    ("Graphics", "gpu card", Page::About),
    ("Memory", "ram", Page::About),
    ("Restart into the repair tools", "recovery safe mode bios uefi advanced startup", Page::About),
    ("Install Windows anew", "reset recovery factory", Page::About),
    ("Developer mode", "programmers sideload", Page::About),
];

impl Page {
    /// A page by its name, as on the command line.
    pub fn named(name: &str) -> Option<Self> {
        Self::all().find(|page| format!("{page:?}").eq_ignore_ascii_case(name))
    }

    pub fn all() -> impl Iterator<Item = Self> {
        PAGES.iter().map(|(page, ..)| *page).chain(TOOLS.iter().map(|(page, ..)| *page))
    }

    pub fn is_tool(self) -> bool {
        TOOLS.iter().any(|(page, ..)| *page == self)
    }

    /// What it is called, and its sign.
    pub fn looks(self) -> (&'static str, &'static str) {
        let own = PAGES.iter().map(|(page, name, glyph)| (*page, *name, *glyph));
        let tools = TOOLS.iter().map(|(page, name, glyph, ..)| (*page, *name, *glyph));
        own.chain(tools).find(|(page, ..)| *page == self).map_or(("", ""), |(_, name, glyph)| (name, glyph))
    }

    /// Asks Windows how everything on the page is set. Can take a while.
    pub fn read(self) -> Vec<Group> {
        let mut groups = match self {
            Page::Display => display::read(),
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
                        Control::Link | Control::Fold(_) => ">".into(),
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
