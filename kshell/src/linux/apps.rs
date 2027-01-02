//! The programs that the desktop knows, searching them and opening what was chosen.

use crate::finder::Kind;
pub use crate::roll::{count_run, file, own_runs, pins, save_pins, score, App, ICON, PAGE, ROW};
use kit::apps::{self as known, App as Known};
use kit::icon::normalise;
use kit::pages::{PAGES, ROWS};
use kit::{icon, Sprite, Win};

/// Name, action, and its sign.
pub const POWER: [(&str, &str, &str); 5] = [
    ("Shut down", "power:off", "\u{E7E8}"),
    ("Restart", "power:restart", "\u{E777}"),
    ("Sleep", "power:sleep", "\u{E708}"),
    ("Lock", "power:lock", "\u{E72E}"),
    ("Sign out", "power:signout", "\u{F3B1}"),
];

/// The suite's own programs, for when nobody has put them into the menu of the desktop: name and file.
const SUITE: [(&str, &str); 9] = [
    ("Files", "kfiles"),
    ("Notepad", "knote"),
    ("Photos", "kview"),
    ("Paint", "kpaint"),
    ("Calculator", "kcalc"),
    ("Clock", "kclock"),
    ("Terminal", "kterm"),
    ("Task Manager", "ktask"),
    ("Settings", "ksettings"),
];

/// How the suite's own entries in the menu of the desktop start.
const OWN: &str = "ksuite-";
/// What Start shows before anybody has pinned something: the first of each that is there.
const BASICS: [&[&str]; 4] = [
    &["ksuite-kfiles", "org.kde.dolphin", "nemo", "org.gnome.Nautilus", "thunar", "caja"],
    &["ksuite-ksettings", "systemsettings", "cinnamon-settings", "org.gnome.Settings", "xfce-settings-manager", "matecc"],
    &["ksuite-kcord", "com.discordapp.Discord", "discord"],
    &["ksuite-kmusic", "com.spotify.Client", "spotify"],
];
const TASK_MANAGERS: [&str; 6] = ["ksuite-ktask", "org.kde.plasma-systemmonitor", "gnome-system-monitor", "org.gnome.SystemMonitor", "xfce4-taskmanager", "btop"];

struct More {
    /// What people may also call it, in small letters.
    words: String,
    /// What a setting has in place of a picture, and the page that it is on.
    sign: Option<&'static str>,
    place: &'static str,
}

#[derive(Default)]
pub struct Library {
    pub apps: Vec<App>,
    more: Vec<More>,
}

impl Library {
    pub fn load() -> Self {
        let (runs, all) = (own_runs(), known::all());
        let mut library = Self::default();
        let mut insert = |name: &str, path: String, words: String, sign, place| {
            let runs = runs.get(&path).copied().unwrap_or(0);
            library.apps.push(App { name: name.into(), path, runs });
            library.more.push(More { words: words.to_lowercase(), sign, place });
        };
        let mut add = |name: &str, path: String, words: String| insert(name, path, words, None, "");
        let is_own = |app: &&Known| app.id.starts_with(OWN);
        let shown = || all.iter().filter(|app| app.is_shown);
        for app in shown().filter(is_own).chain(shown().filter(|app| !is_own(app))) {
            add(&app.name, app.id.clone(), format!("{} {} {}", app.about, app.words, app.program().rsplit('/').next().unwrap_or_default()));
        }
        for (name, program) in SUITE {
            let is_known = all.iter().any(|app| app.id == format!("{OWN}{program}"));
            if let Some(path) = kit::sibling(program).filter(|_| !is_known) {
                add(name, path, String::new());
            }
        }
        POWER.iter().for_each(|(name, path, sign)| insert(name, path.to_string(), String::new(), Some(sign), ""));
        if kit::sibling("ksettings").is_some() {
            for (own, name, sign) in PAGES {
                insert(name, format!("{PAGE}{own}"), String::new(), Some(sign), "Settings");
            }
            for (title, words, page) in ROWS {
                let Some((_, place, sign)) = PAGES.iter().find(|(own, ..)| own == page) else { continue };
                if title != place {
                    insert(title, format!("{ROW}{title}"), words.to_string(), Some(sign), place);
                }
            }
        }
        library
    }

    pub fn pinned(&self) -> Vec<usize> {
        let at = |path: &str| self.apps.iter().position(|app| app.path == path);
        if !file("pins.txt").exists() {
            let own = |ids: &&[&str]| kit::sibling(ids[0].trim_start_matches(OWN)).and_then(|path| at(&path));
            return BASICS.iter().filter_map(|ids| own(ids).or_else(|| ids.iter().find_map(|id| at(id)))).collect();
        }
        pins().iter().filter_map(|(path, name)| at(path).or_else(|| self.apps.iter().position(|app| app.name == *name))).collect()
    }

    /// Stands for what has no picture.
    pub fn sign(&self, app: usize) -> Option<&'static str> {
        self.more[app].sign
    }

    /// The desktop's picture of what is no program.
    pub fn art(&self, app: usize) -> Option<Sprite> {
        let name = match self.apps[app].path.strip_prefix("power:")? {
            "off" => "system-shutdown",
            "restart" => "system-reboot",
            "sleep" => "system-suspend",
            "lock" => "system-lock-screen",
            _ => "system-log-out",
        };
        // Some themes only have thin lines for these, which nobody can see over a picture.
        named(&[name]).filter(|picture| picture.px.iter().filter(|p| *p >> 24 > 200).count() > ICON * ICON / 3)
    }

    /// Where something belongs that is not a program.
    pub fn place(&self, app: usize) -> &'static str {
        self.more[app].place
    }

    pub fn icon(&self, app: usize) -> Option<Sprite> {
        picture_of(&self.apps[app].path)
    }

    /// The best first, each with how well it fits.
    pub fn search(&self, query: &str, limit: usize) -> Vec<(i32, usize)> {
        let query = query.trim().to_lowercase();
        let fits = |(i, app): (usize, &App)| Some((score(&query, app).or_else(|| by_other_words(&query, &self.more[i]))?, i));
        let mut hits: Vec<(i32, usize)> = self.apps.iter().enumerate().filter_map(fits).collect();
        hits.sort_by_key(|(score, i)| (-score, *i));
        hits.truncate(limit);
        hits
    }
}

/// Every word begins one of those that people also use for it.
fn by_other_words(query: &str, more: &More) -> Option<i32> {
    let begins = |part: &str| more.words.split([' ', ';', ',', '-']).any(|word| word.starts_with(part));
    (query.chars().count() > 2 && query.split_whitespace().all(begins)).then_some(if more.place.is_empty() { 200 } else { 150 })
}

fn named(names: &[&str]) -> Option<Sprite> {
    let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
    icon::named(&names, ICON as i32).map(|picture| normalise(&picture, ICON))
}

fn picture_of(path: &str) -> Option<Sprite> {
    let found = if path.starts_with('/') { icon::of_program(path, ICON as i32) } else { known::by_id(path).and_then(|app| icon::of_app(&app, ICON as i32)) };
    found.or_else(|| icon::named(&["application-x-executable".into()], ICON as i32)).map(|picture| normalise(&picture, ICON).with_shadow())
}

/// The desktop's picture for a kind of thing.
pub fn picture(kind: Kind) -> Option<Sprite> {
    named(match kind {
        Kind::Folder => &["folder", "inode-directory"],
        Kind::Program => &["application-x-executable"],
        Kind::Picture => &["image-x-generic"],
        Kind::Music => &["audio-x-generic"],
        Kind::Film => &["video-x-generic"],
        Kind::Archive => &["package-x-generic", "application-x-archive", "application-zip"],
        Kind::Document => &["x-office-document", "application-pdf"],
        Kind::Text | Kind::Paper => &["text-x-generic", "text-plain"],
        Kind::Sum => &["accessories-calculator", "ksuite-kcalc"],
        Kind::Web => &["internet-web-browser", "web-browser", "applications-internet"],
    })
}

/// Opens an entry. `win` is the one that somebody chose it in.
pub fn open(win: Win, path: &str) {
    count_run(path);
    if let Some(action) = path.strip_prefix("power:") {
        return crate::leave::carry_out(action);
    }
    if let Some(words) = path.strip_prefix(PAGE).map(|page| vec![page]).or_else(|| path.strip_prefix(ROW).map(|title| vec!["row", title])) {
        let Some(settings) = kit::sibling("ksettings") else { return };
        let words: Vec<String> = [&*settings].into_iter().chain(words).map(String::from).collect();
        let _ = known::launch(&words, None, kit::window::pass(win, "ksuite-ksettings").as_deref());
        return;
    }
    if path.starts_with('/') {
        let pass = kit::window::pass(win, path.rsplit('/').next().unwrap_or_default());
        let _ = known::launch(&[path.to_string()], None, pass.as_deref());
    } else if let Some(app) = known::by_id(path) {
        let _ = app.start(&[], kit::window::pass(win, &app.id).as_deref());
    }
}

/// Opens the first of these that there is.
fn open_one(win: Win, ids: &[&str]) {
    let own = kit::sibling(ids[0].trim_start_matches(OWN));
    if let Some(path) = own.or_else(|| ids.iter().find(|id| known::by_id(id).is_some()).map(|id| id.to_string())) {
        open(win, &path);
    }
}

pub fn open_task_manager(win: Win) {
    open_one(win, &TASK_MANAGERS);
}

pub fn open_settings(win: Win) {
    open_one(win, BASICS[1]);
}

pub fn open_page(win: Win, page: &str) {
    open(win, &format!("{PAGE}{page}"));
}

/// The program that opens websites.
pub fn browser() -> Option<Known> {
    ["x-scheme-handler/https", "text/html"].iter().find_map(|kind| kit::defaults::of(kind).into_iter().next())
}

/// Kify dresses Spotify only on Windows.
pub fn dressed_spotify() -> Option<String> {
    None
}

pub fn open_kify(_: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_found_by_what_they_are_for() {
        let app = |name: &str, path: &str| App { name: name.into(), path: path.into(), runs: 0 };
        let library = Library { apps: vec![app("Dolphin", "org.kde.dolphin"), app("Lock", "power:lock")], more: vec![More { words: "file manager folders;browse".into(), sign: None, place: "" }, More { words: String::new(), sign: Some(POWER[3].2), place: "" }] };
        let found = |query: &str| library.search(query, 5).into_iter().map(|(_, i)| i).collect::<Vec<_>>();
        assert_eq!([found("dol"), found("file man"), found("lock"), found("zzz"), found("fi")], [vec![0], vec![0], vec![1], vec![], vec![]]);
        assert_eq!((library.sign(0), library.sign(1)), (None, Some("\u{E72E}")));
    }

    #[test]
    fn the_desktop_has_programs() {
        let library = Library::load();
        let pinned = library.pinned();
        println!("{} programs, pinned: {:?}", library.apps.len(), pinned.iter().map(|i| &library.apps[*i].name).collect::<Vec<_>>());
        assert!(library.apps.len() > POWER.len() && library.apps.len() == library.more.len());
        assert!(pinned.iter().all(|i| library.icon(*i).is_some()));
    }

    #[test]
    fn every_kind_has_a_picture() {
        use Kind::*;
        let without: Vec<Kind> = [Folder, Program, Picture, Music, Film, Archive, Document, Text, Paper, Sum, Web].into_iter().filter(|kind| picture(*kind).is_none()).collect();
        assert!(without.is_empty(), "{without:?}");
    }
}
