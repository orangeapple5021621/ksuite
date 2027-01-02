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
pub mod guard;
mod hello;
mod hotspot;
pub mod licence;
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

use crate::rows::{Group, Row};
use crate::Program;
pub use kit::art;
use kit::pages::ROWS;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::LazyLock;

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
    Guard,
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
    Found,
    Wall,
    Starters,
    Kept,
    Inside,
    Choices,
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

pub use tools::complain;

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

/// The items of the Control Panel that a search fits.
pub fn items(fits: impl Fn(&str) -> bool) -> Vec<Row> {
    if is_panel() { panel::found(fits) } else { Vec::new() }
}

/// The title of a row by its place in the list that both programs have.
pub fn row_sent(at: usize) -> Option<&'static str> {
    if is_panel() { panel::row_of(at) } else { ROWS.get(at).map(|(row, ..)| *row) }
}

/// What the sidebar shows for a page instead of its sign.
pub fn picture(page: Page, side: f32) -> Option<String> {
    is_panel().then(|| art::name(panel::art(page), side))
}

/// The page that a picture is to be made of: one by its name, or one about a file.
pub fn to_show(what: &str) -> Page {
    if is_file() {
        file::choose(&[what]);
        return Page::File;
    }
    Page::named(what).unwrap_or(Page::Display)
}

pub const PAGES: [(Page, &str, &str); 20] = [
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
    (Page::Guard, "Guard", "\u{EA18}"),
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

/// The pages behind "Guard".
pub const GUARDS: [(Page, &str, &str, &str); 6] = [
    (Page::Found, "What it has seen", "\u{E7BA}", "Dangerous files and scripts, new starters, finished scans"),
    (Page::Wall, "Who may go online", "\u{E774}", "A firewall for programs, who is online right now, and whom it turned away"),
    (Page::Starters, "What starts by itself", "\u{E768}", "Programs, services, drivers and tasks, and who signed them"),
    (Page::Kept, "Put away", "\u{E8B7}", "Dangerous files that cannot start any more"),
    (Page::Inside, "Look inside a file", "\u{E8E5}", "What it can do, who made it and whom it talks to"),
    (Page::Choices, "Options", "\u{E713}", "What happens with a find, daily scans, exceptions and your own rules"),
];

/// The single settings that can be searched for, each with its page.
pub static INDEX: LazyLock<Vec<(&str, &str, Page)>> = LazyLock::new(|| ROWS.iter().filter_map(|(title, others, page)| Some((*title, *others, Page::named(page)?))).collect());

impl Page {
    /// A page by its name or by the address of Windows' own, as on the command line.
    pub fn named(name: &str) -> Option<Self> {
        let name = kit::pages::own(name).or_else(|| Some(name.strip_prefix("ksuite:")?.trim_end_matches('/'))).unwrap_or(name);
        Self::all().find(|page| page.is(name))
    }

    pub fn is(self, name: &str) -> bool {
        format!("{self:?}").eq_ignore_ascii_case(name)
    }

    /// Every page that this program can show.
    pub fn all() -> impl Iterator<Item = Self> {
        let own = is_panel().then_some(&panel::PAGES).into_iter().flatten().map(|(page, ..)| *page);
        own.chain(PAGES.iter().map(|(page, ..)| *page)).chain(TOOLS.iter().map(|(page, ..)| *page)).chain(GUARDS.iter().map(|(page, ..)| *page))
    }

    /// The page that this one is behind.
    pub fn above(self) -> Option<Self> {
        if is_panel() {
            return panel::above(self).or(Some(Self::Panel)).filter(|_| !panel::PAGES.iter().any(|(page, ..)| *page == self));
        }
        let is_guard = || GUARDS.iter().any(|(page, ..)| *page == self).then_some(Self::Guard);
        TOOLS.iter().any(|(page, ..)| *page == self).then_some(Self::Tools).or_else(is_guard)
    }

    /// Thousandths of a second until its values are old. None where they stay as they are.
    pub fn rests(self) -> Option<u32> {
        match self {
            Self::Controllers => Some(50),
            Self::Encryption | Self::Indexing => Some(1500),
            Self::Pools => Some(3000),
            // Paint may have saved a drawing meanwhile.
            Self::Drawn => Some(2000),
            Self::Guard => guard::is_looking().then_some(700),
            Self::Speed | Self::Delay => tools::is_measuring().then_some(400),
            Self::File => file::is_busy().then_some(400),
            _ => None,
        }
    }

    /// What it is called, and its sign.
    pub fn looks(self) -> (&'static str, &'static str) {
        let own = PAGES.iter().map(|(page, name, glyph)| (*page, *name, *glyph));
        let tools = TOOLS.iter().map(|(page, name, glyph, ..)| (*page, *name, *glyph));
        let guards = GUARDS.iter().map(|(page, name, glyph, _)| (*page, *name, *glyph));
        own.chain(tools).chain(guards).chain(panel::PAGES).chain([(Self::File, "Properties", "\u{E946}")]).find(|(page, ..)| *page == self).map_or(("", ""), |(_, name, glyph)| (name, glyph))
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
            Page::Guard => guard::read(),
            Page::Updates => updates::read(),
            Page::Tools => tools::read(),
            Page::About => about::read(),
            panel if panel::PAGES.iter().any(|(page, ..)| *page == panel) => panel::read(panel),
            page if GUARDS.iter().any(|(guard, ..)| *guard == page) => guard::read_one(page),
            tool => tools::read_one(tool),
        };
        groups.retain(|group| !group.rows.is_empty());
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_knows_every_page() {
        let guards = GUARDS.iter().map(|(page, name, ..)| (*page, *name));
        let here: Vec<_> = [(Page::Guard, Page::Guard.looks().0)].into_iter().chain(guards).chain(TOOLS.iter().map(|(page, name, ..)| (*page, *name))).collect();
        let there: Vec<_> = kit::pages::OURS.iter().map(|(own, name, _)| (Page::named(own).expect(own), *name)).collect();
        assert!(here == there && kit::pages::GUARD == GUARDS.len() + 1);
        assert_eq!(INDEX.len(), ROWS.len(), "every setting stands on a page that is there");
    }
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
